use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

/// Total CPU usage: the difference between two GetSystemTimes readings.
pub struct CpuLoad {
    last: Option<(u64, u64, Instant)>, // (idle, total, when)
    value: Option<f32>,
}

/// GetSystemTimes advances in ~15.6 ms steps; a shorter gap gives a random percentage.
const MIN_GAP: Duration = Duration::from_millis(200);

fn ft(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

impl CpuLoad {
    pub fn new() -> Self {
        let mut s = Self { last: None, value: None };
        s.sample();
        s
    }

    /// Forgets the last sample (after a pause): the next call starts a fresh interval.
    pub fn reset(&mut self) {
        self.last = None;
        self.value = None;
    }

    pub fn sample(&mut self) -> Option<f32> {
        if self.last.is_some_and(|l| l.2.elapsed() < MIN_GAP) {
            return self.value;
        }
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
        // Kernel time includes idle time.
        let idle = ft(idle);
        let total = ft(kernel) + ft(user);
        let r = self.last.and_then(|(li, lt, _)| {
            let dt = total.saturating_sub(lt);
            if dt == 0 {
                return None;
            }
            let busy = dt.saturating_sub(idle.saturating_sub(li));
            Some((busy as f32 / dt as f32 * 100.0).clamp(0.0, 100.0))
        });
        self.last = Some((idle, total, Instant::now()));
        self.value = r;
        r
    }
}

/// The processor's brand string (e.g. "AMD Ryzen 7 7800X3D 8-Core Processor").
pub fn brand() -> String {
    #[cfg(target_arch = "x86_64")]
    #[allow(unused_unsafe)]
    unsafe {
        use core::arch::x86_64::__cpuid;
        if __cpuid(0x8000_0000).eax < 0x8000_0004 {
            return String::new();
        }
        let mut b = Vec::with_capacity(48);
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = __cpuid(leaf);
            for v in [r.eax, r.ebx, r.ecx, r.edx] {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
        let s = String::from_utf8_lossy(&b);
        return s.trim_matches(char::from(0)).trim().to_string();
    }
    #[allow(unreachable_code)]
    String::new()
}
