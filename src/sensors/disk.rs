//! Temperature of the disk Windows is installed on. No admin rights needed.
//!
//! 1. NVMe: the drive's own SMART/health log (page 0x02), via a protocol-specific query.
//!    This is the main ("composite") temperature CrystalDiskInfo shows.
//! 2. Others (SATA etc.): Windows' generic temperature query (StorageDeviceTemperatureProperty).

use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

// STORAGE_PROPERTY_ID
const STORAGE_DEVICE_PROPERTY: u32 = 0;
const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;
const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;
const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;

/// SSD temperature changes slowly; frequent queries could interrupt the drive's power-saving states.
const MIN_INTERVAL: Duration = Duration::from_secs(10);

pub struct Disk {
    h: HANDLE,
    pub model: String,
    /// Solid state (NVMe or no seek penalty): the strip says "SSD", otherwise "Disk".
    pub solid_state: bool,
    /// Consecutive failures per method; a method is dropped only if it never worked.
    nvme: Method,
    generic: Method,
    last: Option<(Instant, Option<f32>)>,
}

#[derive(Default, Clone, Copy)]
struct Method {
    worked: bool,
    fails: u8,
    /// A method that has never worked is only retried now and then (unsupported drive, or one
    /// that isn't ready yet).
    retry_at: Option<Instant>,
}

const SLOW_RETRY: Duration = Duration::from_secs(60);

impl Method {
    /// Believed to work: it has worked, or hasn't failed enough yet to tell.
    fn plausible(&self) -> bool {
        self.worked || self.fails < 3
    }
    fn due(&self) -> bool {
        self.plausible() || self.retry_at.is_none_or(|t| Instant::now() >= t)
    }
    fn record(&mut self, ok: bool) {
        if ok {
            self.worked = true;
            self.fails = 0;
            self.retry_at = None;
        } else {
            self.fails = self.fails.saturating_add(1);
            if !self.plausible() {
                self.retry_at = Some(Instant::now() + SLOW_RETRY);
            }
        }
    }
}

fn open(path: &str) -> Option<HANDLE> {
    // Access 0 is enough for queries and needs no admin rights.
    unsafe {
        CreateFileW(
            &HSTRING::from(path),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            HANDLE::default(),
        )
        .ok()
    }
}

fn ioctl(h: HANDLE, code: u32, buf: &mut [u8], in_len: usize) -> Option<usize> {
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            code,
            Some(buf.as_ptr() as *const _),
            in_len as u32,
            Some(buf.as_mut_ptr() as *mut _),
            buf.len() as u32,
            Some(&mut got),
            None,
        )
        .ok()?;
    }
    Some(got as usize)
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Physical disk number of the drive Windows is installed on.
fn system_disk_number() -> u32 {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let Some(v) = open(&format!("\\\\.\\{drive}")) else { return 0 };
    // Room for several extents (spanned/mirrored volumes); the first one is the disk we report.
    let mut b = [0u8; 8 + 24 * 16];
    // VOLUME_DISK_EXTENTS: NumberOfDiskExtents(4) + padding(4) + DISK_EXTENT { DiskNumber(4), ... }
    let n = ioctl(v, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &mut b, 0).filter(|n| *n >= 12).map(|_| u32_at(&b, 8)).unwrap_or(0);
    unsafe {
        let _ = CloseHandle(v);
    }
    n
}

impl Disk {
    pub fn open() -> Option<Self> {
        let h = open(&format!("\\\\.\\PhysicalDrive{}", system_disk_number()))?;
        let mut d = Self { h, model: String::new(), solid_state: true, nvme: Method::default(), generic: Method::default(), last: None };
        d.model = d.read_model();
        d.solid_state = d.nvme_temp().is_some() || !d.seek_penalty();
        Some(d)
    }

    fn read_model(&self) -> String {
        let mut b = vec![0u8; 1024];
        b[0..4].copy_from_slice(&STORAGE_DEVICE_PROPERTY.to_le_bytes());
        let Some(n) = ioctl(self.h, IOCTL_STORAGE_QUERY_PROPERTY, &mut b, 12) else { return String::new() };
        // STORAGE_DEVICE_DESCRIPTOR.ProductIdOffset @16
        let off = u32_at(&b, 16) as usize;
        if off == 0 || off >= n {
            return String::new();
        }
        let end = b[off..n].iter().position(|c| *c == 0).map(|p| off + p).unwrap_or(n);
        String::from_utf8_lossy(&b[off..end]).trim().to_string()
    }

    /// Does the drive have a seek penalty (spinning disk)?
    fn seek_penalty(&self) -> bool {
        let mut b = vec![0u8; 64];
        b[0..4].copy_from_slice(&STORAGE_DEVICE_SEEK_PENALTY_PROPERTY.to_le_bytes());
        // DEVICE_SEEK_PENALTY_DESCRIPTOR: Version(4) + Size(4) + IncursSeekPenalty(1)
        match ioctl(self.h, IOCTL_STORAGE_QUERY_PROPERTY, &mut b, 12) {
            Some(n) if n >= 9 => b[8] != 0,
            _ => false,
        }
    }

    fn nvme_temp(&self) -> Option<f32> {
        const HDR: usize = 8; // STORAGE_PROPERTY_QUERY: PropertyId + QueryType
        const PSD: usize = 40; // STORAGE_PROTOCOL_SPECIFIC_DATA
        const DATA: usize = 512;
        let mut b = vec![0u8; HDR + PSD + DATA];
        b[0..4].copy_from_slice(&STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY.to_le_bytes());
        let p = HDR;
        b[p..p + 4].copy_from_slice(&PROTOCOL_TYPE_NVME.to_le_bytes());
        b[p + 4..p + 8].copy_from_slice(&NVME_DATA_TYPE_LOG_PAGE.to_le_bytes());
        b[p + 8..p + 12].copy_from_slice(&NVME_LOG_PAGE_HEALTH_INFO.to_le_bytes());
        b[p + 16..p + 20].copy_from_slice(&(PSD as u32).to_le_bytes()); // ProtocolDataOffset
        b[p + 20..p + 24].copy_from_slice(&(DATA as u32).to_le_bytes()); // ProtocolDataLength
        let len = b.len();
        let n = ioctl(self.h, IOCTL_STORAGE_QUERY_PROPERTY, &mut b, len)?;
        // Returned: STORAGE_PROTOCOL_DATA_DESCRIPTOR = Version(4) + Size(4) + STORAGE_PROTOCOL_SPECIFIC_DATA(40) + data.
        // Bytes 1-2 of the SMART log: composite temperature in Kelvin.
        let d = 8 + PSD;
        if n < d + 3 {
            return None;
        }
        let k = u16_at(&b, d + 1) as f32;
        let c = k - 273.15;
        (k > 0.0 && c > -20.0 && c < 120.0).then_some(c)
    }

    fn generic_temp(&self) -> Option<f32> {
        let mut b = vec![0u8; 512];
        b[0..4].copy_from_slice(&STORAGE_DEVICE_TEMPERATURE_PROPERTY.to_le_bytes());
        let n = ioctl(self.h, IOCTL_STORAGE_QUERY_PROPERTY, &mut b, 12)?;
        // STORAGE_TEMPERATURE_DATA_DESCRIPTOR: Version(4) Size(4) CriticalTemperature(2) WarningTemperature(2)
        // InfoCount(2) Reserved0[2](2) Reserved1[2](8), then STORAGE_TEMPERATURE_INFO @24 (Temperature @+2).
        if n < 28 || u16_at(&b, 12) == 0 {
            return None;
        }
        let c = i16::from_le_bytes([b[26], b[27]]) as f32;
        (c > -20.0 && c < 120.0).then_some(c)
    }

    pub fn read(&mut self) -> Option<f32> {
        if let Some((t, v)) = self.last {
            if t.elapsed() < MIN_INTERVAL {
                return v;
            }
        }
        let mut v = None;
        if self.nvme.due() {
            v = self.nvme_temp();
            self.nvme.record(v.is_some());
        }
        if v.is_none() && self.generic.due() {
            v = self.generic_temp();
            self.generic.record(v.is_some());
        }
        self.last = Some((Instant::now(), v));
        v
    }

    pub fn present(&self) -> bool {
        self.nvme.plausible() || self.generic.plausible()
    }

    pub fn label(&self) -> &'static str {
        if self.solid_state {
            "SSD"
        } else {
            "Disk"
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
        }
    }
}
