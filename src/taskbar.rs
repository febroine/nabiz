//! Finding the taskbar and working out where the strip goes.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;

use windows::core::{w, BSTR, VARIANT};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_AutomationIdPropertyId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, GetWindowRect, IsWindow, PostMessageW};

pub fn find() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok().filter(|h| !h.is_invalid()) }
}

/// The taskbars of the other displays (Windows setting "Show my taskbar on all displays"), in a stable order.
pub fn find_secondary() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    let mut prev = None;
    // Bounded: the window order can change while we walk it.
    for _ in 0..16 {
        match unsafe { FindWindowExW(None, prev.unwrap_or_default(), w!("Shell_SecondaryTrayWnd"), None) } {
            Ok(h) if !h.is_invalid() => {
                found.push(h);
                prev = Some(h);
            }
            _ => break,
        }
    }
    found.sort_by_key(|h| h.0 as isize);
    found.dedup();
    found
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

/// The taskbars to scan and what the last scan found on each.
static SEEN: Mutex<Vec<(isize, Obstacles)>> = Mutex::new(Vec::new());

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
                let tbs: Vec<isize> = SEEN.lock().unwrap().iter().map(|(tb, _)| *tb).collect();
                if tbs.is_empty() {
                    continue;
                }
                let mut changed = false;
                for id in tbs {
                    let tb = HWND(id as *mut _);
                    let guard = UI_LOCK.lock();
                    if !IsWindow(tb).as_bool() {
                        continue;
                    }
                    // The Widgets (weather) button sits on the left; the Start button leads the centered group.
                    let new = Obstacles {
                        widgets_right: rect_of(&uia, tb, "WidgetsButton").map(|r| r.right),
                        apps_left: rect_of(&uia, tb, "StartButton").map(|r| r.left),
                        // The main taskbar's notification area is a window (see `tray_left`); on the
                        // others there's only the clock.
                        tray_left: if tray_window(tb).is_none() { rect_of(&uia, tb, "SystemTrayIcon").map(|r| r.left) } else { None },
                    };
                    drop(guard);
                    if let Some(e) = SEEN.lock().unwrap().iter_mut().find(|(t, _)| *t == id) {
                        changed |= e.1 != new;
                        e.1 = new;
                    }
                }
                // Notify even if nothing changed: a draw may have been deferred during the scan.
                let _ = PostMessageW(HWND(main as *mut _), notify, WPARAM(changed as usize), LPARAM(0));
            }
        });
        Self { tx }
    }

    /// Scans these taskbars from now on (keeping what's known about them).
    pub fn request(&self, tbs: impl Iterator<Item = HWND>) {
        let mut seen = SEEN.lock().unwrap();
        *seen = tbs.map(|tb| tb.0 as isize).map(|id| (id, known(&seen, id))).collect();
        drop(seen);
        let _ = self.tx.send(());
    }
}

fn known(seen: &[(isize, Obstacles)], id: isize) -> Obstacles {
    seen.iter().find(|(t, _)| *t == id).map(|(_, o)| *o).unwrap_or_default()
}

pub fn obstacles(tb: HWND) -> Obstacles {
    known(&SEEN.lock().unwrap(), tb.0 as isize)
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

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Obstacles {
    pub widgets_right: Option<i32>,
    pub apps_left: Option<i32>,
    /// Left edge of the clock on a taskbar without a notification area window.
    pub tray_left: Option<i32>,
}

/// The notification area's rectangle, on the main taskbar.
fn tray_window(tb: HWND) -> Option<RECT> {
    unsafe {
        let t = FindWindowExW(tb, None, w!("TrayNotifyWnd"), None).ok()?;
        let mut r = RECT::default();
        (GetWindowRect(t, &mut r).is_ok() && r.right > r.left).then_some(r)
    }
}

/// Left edge of the notification area (including the clock), in screen coordinates.
pub fn tray_left(tb: HWND, tb_rect: &RECT, obs: &Obstacles, scale: f32) -> i32 {
    tray_window(tb).map(|r| r.left).or(obs.tray_left).unwrap_or(tb_rect.right - (300.0 * scale) as i32)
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
        let x = tray_left(tb, &r, obs, dpi as f32 / 96.0) - sc(12) - want_w;
        Some(Spot { x, y: r.top, max_w: want_w, height, tb_rect: r })
    }
}
