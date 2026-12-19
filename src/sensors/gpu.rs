//! GPU, using only Windows' own interfaces (any vendor, no extra libraries loaded):
//! - DXGI: which card (the hardware adapter with the most dedicated memory), its name, total video memory.
//! - D3DKMT (gdi32): the card's temperature, if the driver reports it (WDDM 2.4+).
//! - Performance counters: usage (like Task Manager: the busiest engine) and used video memory.

use std::ffi::c_void;

use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, LUID};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_FMT_LARGE,
};

#[derive(Default, Clone, Copy)]
pub struct GpuReading {
    pub usage: Option<f32>,
    pub temp: Option<f32>,
    /// (used, total) bytes
    pub vram: Option<(u64, u64)>,
}

struct Adapter {
    luid: LUID,
    name: String,
    vram_total: u64,
}

/// The card actually in use: not a software adapter, the most dedicated memory.
fn pick_adapter() -> Option<Adapter> {
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<Adapter> = None;
        for i in 0.. {
            let Ok(a) = f.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let vram = d.DedicatedVideoMemory as u64;
            if best.as_ref().is_some_and(|b| b.vram_total >= vram) {
                continue;
            }
            let n = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            best = Some(Adapter {
                luid: d.AdapterLuid,
                name: String::from_utf16_lossy(&d.Description[..n]).trim().to_string(),
                vram_total: vram,
            });
        }
        best
    }
}

// ───────── D3DKMT: temperature ─────────

#[repr(C)]
struct OpenFromLuid {
    luid: LUID,
    h: u32,
}

#[repr(C)]
struct QueryInfo {
    h: u32,
    kind: u32,
    data: *mut c_void,
    size: u32,
}

#[repr(C)]
struct CloseAdapter {
    h: u32,
}

/// D3DKMT_ADAPTER_PERFDATA
#[repr(C)]
#[derive(Default)]
struct PerfData {
    physical_adapter_index: u32,
    memory_frequency: u64,
    max_memory_frequency: u64,
    max_memory_frequency_oc: u64,
    memory_bandwidth: u64,
    pcie_bandwidth: u64,
    fan_rpm: u32,
    /// per mille
    power: u32,
    /// tenths of °C
    temperature: u32,
    power_state_override: u8,
}

const KMTQAITYPE_ADAPTERPERFDATA: u32 = 62;

type KmtFn<T> = unsafe extern "system" fn(*mut T) -> i32;

/// Owns a module reference from LoadLibraryExW and releases it on drop.
struct Lib(HMODULE);

impl Drop for Lib {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

struct Kmt {
    h: u32,
    query: KmtFn<QueryInfo>,
    close: KmtFn<CloseAdapter>,
    /// Keeps gdi32 loaded while the function pointers above are in use. Declared last: fields drop
    /// after `Drop::drop` has closed the adapter, so the library is released only then.
    _lib: Lib,
}

impl Kmt {
    fn open(luid: LUID) -> Option<Self> {
        unsafe {
            // Guarded right away so every early return below frees the reference.
            let lib = Lib(LoadLibraryExW(w!("gdi32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            let open: KmtFn<OpenFromLuid> = std::mem::transmute(GetProcAddress(lib.0, PCSTR(b"D3DKMTOpenAdapterFromLuid\0".as_ptr()))?);
            let query: KmtFn<QueryInfo> = std::mem::transmute(GetProcAddress(lib.0, PCSTR(b"D3DKMTQueryAdapterInfo\0".as_ptr()))?);
            let close: KmtFn<CloseAdapter> = std::mem::transmute(GetProcAddress(lib.0, PCSTR(b"D3DKMTCloseAdapter\0".as_ptr()))?);
            let mut o = OpenFromLuid { luid, h: 0 };
            if open(&mut o) != 0 {
                return None;
            }
            // From here Kmt's Drop closes the adapter, then `_lib` frees the module.
            let k = Self { h: o.h, query, close, _lib: lib };
            // Don't keep it if the driver doesn't report a temperature.
            k.temp().map(|_| k)
        }
    }

    fn temp(&self) -> Option<f32> {
        let mut p = PerfData::default();
        let mut q = QueryInfo {
            h: self.h,
            kind: KMTQAITYPE_ADAPTERPERFDATA,
            data: &mut p as *mut _ as *mut c_void,
            size: std::mem::size_of::<PerfData>() as u32,
        };
        if unsafe { (self.query)(&mut q) } != 0 {
            return None;
        }
        let c = p.temperature as f32 / 10.0;
        (c > 0.0 && c < 130.0).then_some(c)
    }
}

impl Drop for Kmt {
    fn drop(&mut self) {
        let mut c = CloseAdapter { h: self.h };
        unsafe {
            (self.close)(&mut c);
        }
    }
}

// ───────── Performance counters: usage and video memory ─────────

const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_CSTATUS_VALID_DATA: u32 = 0;
const PDH_CSTATUS_NEW_DATA: u32 = 1;

/// One PDH query with one wildcard counter.
struct Counter {
    q: isize,
    c: isize,
    /// u64 storage: PDH_FMT_COUNTERVALUE_ITEM_W needs 8-byte alignment.
    buf: Vec<u64>,
}

impl Counter {
    fn open(path: PCWSTR) -> Option<Self> {
        unsafe {
            let mut q = 0isize;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let mut c = 0isize;
            if PdhAddEnglishCounterW(q, path, 0, &mut c) != 0 {
                PdhCloseQuery(q);
                return None;
            }
            PdhCollectQueryData(q);
            Some(Self { q, c, buf: Vec::new() })
        }
    }

    /// Collects and calls `f(instance name, value)` for every valid instance. `false` if nothing could be read.
    fn each(&mut self, fmt: PDH_FMT, mut f: impl FnMut(&[u16], f64)) -> bool {
        unsafe {
            if PdhCollectQueryData(self.q) != 0 {
                return false;
            }
            // An instance can appear between the size query and the read: retry a couple of times.
            for _ in 0..3 {
                let (mut size, mut count) = (0u32, 0u32);
                let r = PdhGetFormattedCounterArrayW(self.c, fmt, &mut size, &mut count, None);
                if r != PDH_MORE_DATA && r != 0 {
                    return false;
                }
                if size == 0 {
                    return true;
                }
                self.buf.resize((size as usize).div_ceil(8), 0);
                let p = self.buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                match PdhGetFormattedCounterArrayW(self.c, fmt, &mut size, &mut count, Some(p)) {
                    0 => {
                        for i in std::slice::from_raw_parts(p, count as usize) {
                            let st = i.FmtValue.CStatus;
                            if st != PDH_CSTATUS_VALID_DATA && st != PDH_CSTATUS_NEW_DATA {
                                continue;
                            }
                            let v = if fmt == PDH_FMT_LARGE { i.FmtValue.Anonymous.largeValue as f64 } else { i.FmtValue.Anonymous.doubleValue };
                            f(i.szName.as_wide(), v);
                        }
                        return true;
                    }
                    PDH_MORE_DATA => continue,
                    _ => return false,
                }
            }
            false
        }
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.q);
        }
    }
}

/// ASCII case-insensitive search of `needle` (already lowercase) in a UTF-16 name.
fn find_ci(hay: &[u16], needle: &[u16]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    let lower = |c: u16| if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c };
    (0..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()].iter().zip(needle).all(|(&a, &b)| lower(a) == b))
}

/// The number after `tag` (e.g. "eng_" → 3), if present.
fn number_after(hay: &[u16], tag: &[u16]) -> Option<u32> {
    let at = find_ci(hay, tag)? + tag.len();
    let digits = hay[at..].iter().take_while(|c| (b'0' as u16..=b'9' as u16).contains(c));
    let mut n = 0u32;
    let mut any = false;
    for &d in digits {
        n = n.saturating_mul(10).saturating_add((d - b'0' as u16) as u32);
        any = true;
    }
    any.then_some(n)
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

struct Pdh {
    engine: Counter,
    /// Video memory is only shown on the hover card, so it's opened and read lazily.
    memory: Option<Counter>,
    /// When opening the memory counter failed: retried after a while.
    memory_failed: Option<std::time::Instant>,
    /// "luid_0x00000000_0x0000d1f2" (lowercase UTF-16)
    luid_tag: Vec<u16>,
    phys: Vec<u16>,
    eng: Vec<u16>,
    /// (physical adapter << 16 | engine, summed utilization), reused between ticks
    engines: Vec<(u32, f64)>,
}

impl Pdh {
    fn open(luid: LUID) -> Option<Self> {
        Some(Self {
            engine: Counter::open(w!("\\GPU Engine(*)\\Utilization Percentage"))?,
            memory: None,
            memory_failed: None,
            luid_tag: utf16(&format!("luid_0x{:08x}_0x{:08x}", luid.HighPart as u32, luid.LowPart)),
            phys: utf16("phys_"),
            eng: utf16("eng_"),
            engines: Vec::new(),
        })
    }

    /// Usage like Task Manager: per engine, the sum over processes; then the busiest engine.
    /// Instance name: "pid_1234_luid_0x..._0x..._phys_0_eng_3_engtype_3d".
    fn usage(&mut self) -> Option<f32> {
        let Self { engine, luid_tag, phys, eng, engines, .. } = self;
        engines.clear();
        let ok = engine.each(PDH_FMT_DOUBLE, |name, v| {
            let Some(at) = find_ci(name, luid_tag) else { return };
            let rest = &name[at..];
            let key = (number_after(rest, phys).unwrap_or(0) << 16) | number_after(rest, eng).unwrap_or(0);
            match engines.iter_mut().find(|e| e.0 == key) {
                Some(e) => e.1 += v,
                None => engines.push((key, v)),
            }
        });
        ok.then(|| engines.iter().map(|e| e.1).fold(0.0, f64::max).clamp(0.0, 100.0) as f32)
    }

    fn vram_used(&mut self) -> Option<u64> {
        let retry = self.memory_failed.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60));
        if self.memory.is_none() && retry {
            self.memory = Counter::open(w!("\\GPU Adapter Memory(*)\\Dedicated Usage"));
            self.memory_failed = self.memory.is_none().then(std::time::Instant::now);
        }
        let tag = &self.luid_tag;
        let mut used = None;
        self.memory.as_mut()?.each(PDH_FMT_LARGE, |name, v| {
            if find_ci(name, tag).is_some() {
                used = Some(used.unwrap_or(0u64).max(v as u64));
            }
        });
        used
    }
}

// ───────── Public ─────────

pub struct Gpu {
    kmt: Option<Kmt>,
    pdh: Option<Pdh>,
    vram_total: u64,
    pub name: String,
}

impl Gpu {
    pub fn new() -> Self {
        match pick_adapter() {
            Some(a) => Self { kmt: Kmt::open(a.luid), pdh: Pdh::open(a.luid), vram_total: a.vram_total, name: a.name },
            None => Self { kmt: None, pdh: None, vram_total: 0, name: String::new() },
        }
    }

    pub fn present(&self) -> bool {
        self.pdh.is_some() || self.kmt.is_some()
    }

    /// Does the driver report a temperature?
    pub fn has_temp(&self) -> bool {
        self.kmt.is_some()
    }

    /// Video memory only (for opening the card), without touching the usage counter's sampling.
    pub fn vram(&mut self) -> Option<(u64, u64)> {
        let total = self.vram_total;
        if total == 0 {
            return None;
        }
        self.pdh.as_mut()?.vram_used().map(|u| (u, total))
    }

    /// `vram`: also read video memory (only needed for the hover card).
    pub fn read(&mut self, vram: bool) -> GpuReading {
        let mut r = GpuReading { temp: self.kmt.as_ref().and_then(|k| k.temp()), ..Default::default() };
        if let Some(p) = &mut self.pdh {
            r.usage = p.usage();
            if vram && self.vram_total > 0 {
                r.vram = p.vram_used().map(|u| (u, self.vram_total));
            }
        }
        r
    }
}
