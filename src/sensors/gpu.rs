//! GPU, using only Windows' own interfaces (any vendor, no extra libraries loaded):
//! - DXGI: which card (the hardware adapter with the most dedicated memory), its name, total video memory.
//! - D3DKMT (gdi32): the card's temperature, if the driver reports it (WDDM 2.4+).
//! - Performance counters: usage (like Task Manager: the busiest engine) and used video memory.

use std::ffi::c_void;

use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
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

struct Kmt {
    h: u32,
    query: KmtFn<QueryInfo>,
    close: KmtFn<CloseAdapter>,
}

impl Kmt {
    fn open(luid: LUID) -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(w!("gdi32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let open: KmtFn<OpenFromLuid> = std::mem::transmute(GetProcAddress(lib, PCSTR(b"D3DKMTOpenAdapterFromLuid\0".as_ptr()))?);
            let query: KmtFn<QueryInfo> = std::mem::transmute(GetProcAddress(lib, PCSTR(b"D3DKMTQueryAdapterInfo\0".as_ptr()))?);
            let close: KmtFn<CloseAdapter> = std::mem::transmute(GetProcAddress(lib, PCSTR(b"D3DKMTCloseAdapter\0".as_ptr()))?);
            let mut o = OpenFromLuid { luid, h: 0 };
            if open(&mut o) != 0 {
                return None;
            }
            let k = Self { h: o.h, query, close };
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

struct Pdh {
    q: isize,
    engine: isize,
    memory: isize,
    /// "luid_0x00000000_0x0000d1f2" (lowercase)
    luid_tag: String,
    buf: Vec<u8>,
}

impl Pdh {
    fn open(luid: LUID) -> Option<Self> {
        unsafe {
            let mut q = 0isize;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let (mut engine, mut memory) = (0isize, 0isize);
            if PdhAddEnglishCounterW(q, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut engine) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(q, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut memory) != 0 {
                memory = 0;
            }
            PdhCollectQueryData(q);
            Some(Self {
                q,
                engine,
                memory,
                luid_tag: format!("luid_0x{:08x}_0x{:08x}", luid.HighPart as u32, luid.LowPart),
                buf: Vec::new(),
            })
        }
    }

    /// This card's instances of the counter: (instance name in lowercase, value)
    fn items(&mut self, c: isize, fmt: PDH_FMT) -> Vec<(String, f64)> {
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut count, None);
            if size == 0 {
                return Vec::new();
            }
            self.buf.resize(size as usize, 0);
            let p = self.buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, fmt, &mut size, &mut count, Some(p)) != 0 {
                return Vec::new();
            }
            std::slice::from_raw_parts(p, count as usize)
                .iter()
                .filter_map(|i| {
                    let name = i.szName.to_string().ok()?.to_ascii_lowercase();
                    if !name.contains(&self.luid_tag) {
                        return None;
                    }
                    let v = if fmt == PDH_FMT_LARGE { i.FmtValue.Anonymous.largeValue as f64 } else { i.FmtValue.Anonymous.doubleValue };
                    Some((name, v))
                })
                .collect()
        }
    }

    fn read(&mut self) -> (Option<f32>, Option<u64>) {
        if unsafe { PdhCollectQueryData(self.q) } != 0 {
            return (None, None);
        }
        // Instance name: "pid_1234_luid_0x..._0x..._phys_0_eng_3_engtype_3d". Like Task Manager:
        // sum the processes per engine, then take the busiest engine.
        let mut engines: Vec<(String, f64)> = Vec::new();
        for (name, v) in self.items(self.engine, PDH_FMT_DOUBLE) {
            let at = name.find(&self.luid_tag).unwrap_or(0);
            let key = name[at..].split("_engtype").next().unwrap_or("").to_string();
            match engines.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1 += v,
                None => engines.push((key, v)),
            }
        }
        let usage = engines.iter().map(|e| e.1).fold(0.0, f64::max).clamp(0.0, 100.0) as f32;
        let used = if self.memory != 0 {
            self.items(self.memory, PDH_FMT_LARGE).iter().map(|(_, v)| *v as u64).max()
        } else {
            None
        };
        (Some(usage), used)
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

    pub fn read(&mut self) -> GpuReading {
        let mut r = GpuReading { temp: self.kmt.as_ref().and_then(|k| k.temp()), ..Default::default() };
        if let Some(p) = &mut self.pdh {
            let (usage, used) = p.read();
            r.usage = usage;
            r.vram = used.filter(|_| self.vram_total > 0).map(|u| (u, self.vram_total));
        }
        r
    }
}
