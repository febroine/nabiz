//! Finding the taskbar and working out where the strip goes.

use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;

use windows::core::{w, BSTR, VARIANT};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_AutomationIdPropertyId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, GetWindowRect, PostMessageW};

pub fn find() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok().filter(|h| !h.is_invalid()) }
}

fn reg_dword(key: windows::core::PCWSTR, name: windows::core::PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut sz = 4u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz)) }
        .is_ok()
        .then_some(v)
}

/// Is the taskbar in light theme? (The taskbar follows the "system" theme, not the "app" theme.)
pub fn light_theme() -> bool {
    reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("SystemUsesLightTheme")) == Some(1)
}

/// Are the taskbar icons centered? (Windows 11 default: yes.)
fn icons_centered() -> bool {
    reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"), w!("TaskbarAl")) != Some(0)
}

// ───────────── Position of the taskbar buttons (UI Automation, on a separate thread) ─────────────
//
// Our strip is a child of the taskbar, so it's part of Explorer's accessibility tree.
// If we ran the UI Automation query on the main thread, Explorer would ask our window something while
// we wait for Explorer: deadlock. So the scan runs on an MTA thread that owns no windows.

const NONE: i32 = i32::MIN;
static WIDGETS_RIGHT: AtomicI32 = AtomicI32::new(NONE);
static APPS_LEFT: AtomicI32 = AtomicI32::new(NONE);
static SCAN_TB: AtomicIsize = AtomicIsize::new(0);

/// While a scan runs, the main thread doesn't touch our window on the taskbar (and vice versa).
/// Otherwise Explorer could be sending our window a message while we wait for Explorer.
pub static UI_LOCK: Mutex<()> = Mutex::new(());

pub struct Scanner {
    tx: Sender<()>,
}

fn rect_of(uia: &IUIAutomation, tb: HWND, id: &str) -> Option<RECT> {
    unsafe {
        let root = uia.ElementFromHandle(tb).ok()?;
        let cond = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BSTR::from(id))).ok()?;
        let el = root.FindFirst(TreeScope_Descendants, &cond).ok()?;
        let r = el.CurrentBoundingRectangle().ok()?;
        (r.right > r.left).then_some(r)
    }
}

impl Scanner {
    /// `notify`: the message to post to the main window when a scan finishes.
    pub fn start(main: HWND, notify: u32) -> Self {
        let (tx, rx) = channel::<()>();
        let main = main.0 as isize;
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return };
            loop {
                // Scan on request, or at least every 30 seconds.
                match rx.recv_timeout(Duration::from_secs(30)) {
                    Err(RecvTimeoutError::Disconnected) => break,
                    _ => {}
                }
                while rx.try_recv().is_ok() {}
                let tb = HWND(SCAN_TB.load(Ordering::Relaxed) as *mut _);
                if tb.is_invalid() {
                    continue;
                }
                // The Widgets (weather) button sits on the left; the Start button leads the centered group.
                let guard = UI_LOCK.lock();
                let wr = rect_of(&uia, tb, "WidgetsButton").map(|r| r.right).unwrap_or(NONE);
                let al = rect_of(&uia, tb, "StartButton").map(|r| r.left).unwrap_or(NONE);
                drop(guard);
                let changed_w = WIDGETS_RIGHT.swap(wr, Ordering::Relaxed) != wr;
                let changed_a = APPS_LEFT.swap(al, Ordering::Relaxed) != al;
                // Notify even if nothing changed: a draw may have been deferred during the scan.
                let changed = changed_w || changed_a;
                let _ = PostMessageW(HWND(main as *mut _), notify, WPARAM(changed as usize), LPARAM(0));
            }
        });
        Self { tx }
    }

    pub fn request(&self, tb: HWND) {
        SCAN_TB.store(tb.0 as isize, Ordering::Relaxed);
        let _ = self.tx.send(());
    }
}

pub fn obstacles() -> Obstacles {
    let get = |a: &AtomicI32| Some(a.load(Ordering::Relaxed)).filter(|v| *v != NONE);
    Obstacles { widgets_right: get(&WIDGETS_RIGHT), apps_left: get(&APPS_LEFT) }
}

pub struct Spot {
    /// Top-left in screen coordinates.
    pub x: i32,
    pub y: i32,
    /// Largest usable width (pixels).
    pub max_w: i32,
    pub height: i32,
    pub tb_rect: RECT,
}

pub struct Obstacles {
    pub widgets_right: Option<i32>,
    pub apps_left: Option<i32>,
}

/// Works out where the strip goes: on the left if icons are centered, left of the notification area if left-aligned.
pub fn spot(tb: HWND, obs: &Obstacles, want_w: i32) -> Option<Spot> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(tb, &mut r).ok()?;
        let dpi = GetDpiForWindow(tb).max(96);
        let sc = |v: i32| v * dpi as i32 / 96;
        let height = r.bottom - r.top;
        if height > r.right - r.left {
            return None; // vertical taskbar: not supported yet
        }
        if icons_centered() {
            let left = obs.widgets_right.unwrap_or(r.left) + sc(12);
            let right = obs.apps_left.unwrap_or(r.left + (r.right - r.left) / 3) - sc(12);
            return Some(Spot { x: left, y: r.top, max_w: right - left, height, tb_rect: r });
        }
        // Left-aligned: right next to the notification area (including the clock).
        let tray = FindWindowExW(tb, None, w!("TrayNotifyWnd"), None).ok();
        let mut tr = RECT::default();
        let tray_left = match tray {
            Some(t) if GetWindowRect(t, &mut tr).is_ok() && tr.right > tr.left => tr.left,
            _ => r.right - sc(300),
        };
        let x = tray_left - sc(12) - want_w;
        Some(Spot { x, y: r.top, max_w: want_w, height, tb_rect: r })
    }
}
