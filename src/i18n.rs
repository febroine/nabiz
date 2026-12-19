//! UI language: Turkish or English.
//! With "Automatic", Turkish if the Windows display language is Turkish, otherwise English.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

static EN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Auto = 0,
    Tr = 1,
    En = 2,
}

impl Lang {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Lang::Tr,
            2 => Lang::En,
            _ => Lang::Auto,
        }
    }
}

fn system_is_turkish() -> bool {
    // LANG_TURKISH = 0x1F (primary language, low 10 bits)
    unsafe { GetUserDefaultUILanguage() & 0x3FF == 0x1F }
}

pub fn apply(l: Lang) {
    let en = match l {
        Lang::Tr => false,
        Lang::En => true,
        Lang::Auto => !system_is_turkish(),
    };
    EN.store(en, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// Picks the Turkish or English text for the current language.
pub fn t(tr: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        tr
    }
}

/// Locale name for DirectWrite's text rules (e.g. Turkish capital İ).
pub fn locale() -> &'static str {
    t("tr-tr", "en-us")
}
