use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub struct Mem {
    pub pct: f32,
    pub used: u64,
    pub total: u64,
}

pub fn sample() -> Option<Mem> {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    if m.ullTotalPhys == 0 {
        return None;
    }
    let used = m.ullTotalPhys.saturating_sub(m.ullAvailPhys);
    Some(Mem { pct: used as f32 / m.ullTotalPhys as f32 * 100.0, used, total: m.ullTotalPhys })
}
