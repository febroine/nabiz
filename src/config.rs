//! Settings: a few DWORDs under HKCU\Software\Nabiz.

use crate::i18n::Lang;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD,
};

pub const KEY: PCWSTR = w!("Software\\Nabiz");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Two rows + level bar (default)
    TwoRow = 0,
    /// Plain text
    Plain = 1,
    /// Sparklines
    Graphs = 2,
}

#[derive(Clone)]
pub struct Config {
    pub style: Style,
    pub show_cpu: bool,
    pub show_gpu: bool,
    pub show_ram: bool,
    pub show_ssd: bool,
    pub show_net: bool,
    pub interval_ms: u32,
    /// Show CPU temperature (needs PawnIO + the admin task). Default: on.
    pub cpu_temp: bool,
    /// Which exe setup (UAC) was offered for; it isn't offered automatically again for the same exe.
    pub setup_asked: u32,
    pub lang: Lang,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            style: Style::TwoRow,
            show_cpu: true,
            show_gpu: true,
            show_ram: true,
            show_ssd: true,
            show_net: true,
            interval_ms: 2000,
            cpu_temp: true,
            setup_asked: 0,
            lang: Lang::Auto,
        }
    }
}

pub fn get(name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut sz = 4u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz))
    };
    r.is_ok().then_some(v)
}

pub fn set(name: PCWSTR, v: u32) {
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some(&v as *const u32 as *const _), 4);
    }
}

impl Config {
    pub fn load() -> Self {
        let d = Self::default();
        let b = |n, def: bool| get(n).map(|v| v != 0).unwrap_or(def);
        Self {
            style: match get(w!("Style")) {
                Some(1) => Style::Plain,
                Some(2) => Style::Graphs,
                _ => Style::TwoRow,
            },
            show_cpu: b(w!("ShowCpu"), d.show_cpu),
            show_gpu: b(w!("ShowGpu"), d.show_gpu),
            show_ram: b(w!("ShowRam"), d.show_ram),
            show_ssd: b(w!("ShowSsd"), d.show_ssd),
            show_net: b(w!("ShowNet"), d.show_net),
            interval_ms: get(w!("Interval")).filter(|v| (500..=10_000).contains(v)).unwrap_or(d.interval_ms),
            cpu_temp: b(w!("CpuTemp"), d.cpu_temp),
            setup_asked: get(w!("SetupAsked")).unwrap_or(0),
            lang: Lang::from_u32(get(w!("Language")).unwrap_or(0)),
        }
    }

    pub fn save(&self) {
        set(w!("Style"), self.style as u32);
        set(w!("ShowCpu"), self.show_cpu as u32);
        set(w!("ShowGpu"), self.show_gpu as u32);
        set(w!("ShowRam"), self.show_ram as u32);
        set(w!("ShowSsd"), self.show_ssd as u32);
        set(w!("ShowNet"), self.show_net as u32);
        set(w!("Interval"), self.interval_ms);
        set(w!("CpuTemp"), self.cpu_temp as u32);
        set(w!("SetupAsked"), self.setup_asked);
        set(w!("Language"), self.lang as u32);
    }
}

/// Deletes all settings (for uninstall).
pub fn wipe() {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, KEY);
    }
}
