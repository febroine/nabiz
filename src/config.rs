//! Settings: a few DWORDs under HKCU\Software\Nabiz.

use std::cell::Cell;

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
    /// Also show the strip on the taskbars of the other displays. Default: off.
    pub all_displays: bool,
    /// Field values as last loaded or saved (see `NAMES`). `save` writes only fields that differ,
    /// so a stale in-memory copy of a field another process changed (setup writes `SetupAsked`,
    /// `CpuTemp`) doesn't overwrite it when an unrelated setting is saved. `None`: never loaded,
    /// write everything. A `Cell` because `save` takes `&self`.
    saved: Cell<Option<[u32; FIELDS]>>,
}

const FIELDS: usize = 11;

/// Registry value names, in the order of `Config::values`.
const NAMES: [PCWSTR; FIELDS] = [
    w!("Style"),
    w!("ShowCpu"),
    w!("ShowGpu"),
    w!("ShowRam"),
    w!("ShowSsd"),
    w!("ShowNet"),
    w!("Interval"),
    w!("CpuTemp"),
    w!("SetupAsked"),
    w!("Language"),
    w!("AllDisplays"),
];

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
            all_displays: false,
            saved: Cell::new(None),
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
        let c = Self {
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
            all_displays: b(w!("AllDisplays"), d.all_displays),
            saved: Cell::new(None),
        };
        c.saved.set(Some(c.values()));
        c
    }

    /// Stored form of every field, in `NAMES` order.
    fn values(&self) -> [u32; FIELDS] {
        [
            self.style as u32,
            self.show_cpu as u32,
            self.show_gpu as u32,
            self.show_ram as u32,
            self.show_ssd as u32,
            self.show_net as u32,
            self.interval_ms,
            self.cpu_temp as u32,
            self.setup_asked,
            self.lang as u32,
            self.all_displays as u32,
        ]
    }

    /// Indices of fields changed since the last load/save.
    fn changed(&self) -> impl Iterator<Item = (usize, u32)> {
        let old = self.saved.get();
        self.values().into_iter().enumerate().filter(move |&(i, v)| old.is_none_or(|o| o[i] != v))
    }

    /// Writes only the fields changed since the last load/save.
    pub fn save(&self) {
        for (i, v) in self.changed() {
            set(NAMES[i], v);
        }
        self.saved.set(Some(self.values()));
    }
}

/// Deletes all settings (for uninstall).
pub fn wipe() {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, KEY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_fields_are_written() {
        let c = Config::default();
        assert_eq!(c.changed().count(), FIELDS, "never loaded: write everything");
        c.saved.set(Some(c.values()));
        let mut c2 = c.clone();
        c2.show_gpu = false;
        assert_eq!(c2.changed().collect::<Vec<_>>(), [(2, 0)]);
        // A stale, untouched SetupAsked/CpuTemp is not among them.
        assert!(c2.changed().all(|(i, _)| i != 7 && i != 8));
    }
}
