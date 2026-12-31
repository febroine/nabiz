//! One Nabiz at a time, and handing over to an elevated instance.

use std::time::Duration;

use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};

use crate::autostart;
use crate::sensors::cputemp::{CpuTemp, State};

const MUTEX: windows::core::PCWSTR = w!("Local\\Nabiz.Single");

#[derive(Debug, PartialEq, Eq)]
pub enum Running {
    None,
    /// Running at our privilege level (or lower).
    Yes,
    /// Running elevated.
    Elevated,
}

/// What an existing mutex means. `owner`: the running instance's elevation (outer `None`: it has no
/// window yet; inner `None`: its token can't be read, which only happens with a more privileged one).
fn classify(owner: Option<Option<bool>>) -> Running {
    match owner {
        None | Some(Some(false)) => Running::Yes,
        Some(_) => Running::Elevated,
    }
}

pub fn running() -> Running {
    unsafe {
        match CreateMutexW(None, false, MUTEX) {
            Ok(m) => {
                let exists = GetLastError() == ERROR_ALREADY_EXISTS;
                let _ = CloseHandle(m);
                if exists {
                    // Being able to open the mutex doesn't mean its owner is unelevated: Windows
                    // usually grants the whole sign-in session access to it. Ask the process.
                    classify(running_window().map(|(_, pid)| process_elevated(pid)))
                } else {
                    Running::None
                }
            }
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Running::Elevated,
            Err(_) => Running::None,
        }
    }
}

fn running_window() -> Option<(HWND, u32)> {
    unsafe {
        let hwnd = FindWindowW(w!("NabizMain"), None).ok()?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some((hwnd, pid))
    }
}

fn process_image(pid: u32) -> Option<std::path::PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]).into())
    }
}

/// `None` if it can't be determined.
fn process_elevated(pid: u32) -> Option<bool> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut tok = HANDLE::default();
        let ok = OpenProcessToken(h, TOKEN_QUERY, &mut tok).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut got = 0u32;
        let r = GetTokenInformation(
            tok,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut got,
        );
        let _ = CloseHandle(tok);
        r.ok()?;
        Some(e.TokenIsElevated != 0)
    }
}

/// Another instance is running: should this one replace it?
/// Yes for a different build (an update) or to upgrade an unelevated instance to an elevated one;
/// no for a second start of the same program, which just leaves the running one alone.
/// Opens the right-click menu of the running instance (shared with `main`).
pub const WM_APP_MENU: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

/// A second start of the same build: open the running instance's menu at the cursor instead of
/// doing nothing. That's also the way back to the settings when the strip is hidden (full taskbar).
fn show_running_menu(hwnd: HWND, pid: u32) {
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    unsafe {
        // We were just started by the user, so we may hand the foreground on: the menu needs it.
        let _ = AllowSetForegroundWindow(pid);
        let _ = PostMessageW(hwnd, WM_APP_MENU, WPARAM(0), LPARAM(0));
    }
}

/// Set when this process replaced a different build (see `main`: the Run value may point at it).
pub static REPLACED_OTHER_BUILD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn should_replace(pid: u32) -> bool {
    let (Some(img), Ok(me)) = (process_image(pid), std::env::current_exe()) else { return true };
    if !autostart::same_contents(&img, &me) {
        REPLACED_OTHER_BUILD.store(true, std::sync::atomic::Ordering::Relaxed);
        return true;
    }
    crate::elevate::is_admin() && process_elevated(pid) == Some(false)
}

/// Takes the single-instance mutex, closing a running instance if this one should replace it.
/// `force`: always replace (a finished setup: the running instance has stale sensor state).
/// `open_menu`: if the running instance stays, open its menu.
/// `None`: this process should exit.
pub fn acquire(force: bool, open_menu: bool) -> Option<HANDLE> {
    let mut asked_to_close = false;
    for _ in 0..400 {
        unsafe {
            match CreateMutexW(None, true, MUTEX) {
                Ok(m) if GetLastError() != ERROR_ALREADY_EXISTS => return Some(m),
                Ok(m) => {
                    let _ = CloseHandle(m);
                }
                Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {}
                Err(_) => return None,
            }
            // The other instance may hold the mutex before its window exists: keep looking for it.
            if !asked_to_close {
                if let Some((hwnd, pid)) = running_window() {
                    if !force && !should_replace(pid) {
                        if open_menu {
                            show_running_menu(hwnd, pid);
                        }
                        return None;
                    }
                    // Can fail while its message filter isn't set up yet: then try again.
                    asked_to_close = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok();
                    if asked_to_close {
                        // Once asked, it will close: wait for that rather than give up and leave
                        // no instance at all if it's busy for a while.
                        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                            WaitForSingleObject(p, 60_000);
                            let _ = CloseHandle(p);
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    None
}

/// Can the admin task start this program without a prompt? (Setup done for this exact build.)
pub fn task_ready() -> bool {
    autostart::task_exists() && (autostart::running_installed() || autostart::copy_up_to_date())
}

/// The running instance, if it's elevated and the same build as this one.
fn running_same_build_elevated() -> Option<(HWND, u32)> {
    if !matches!(running(), Running::Elevated) {
        return None;
    }
    let (hwnd, pid) = running_window()?;
    let same = autostart::same_contents(&process_image(pid)?, &std::env::current_exe().ok()?);
    same.then_some((hwnd, pid))
}

#[derive(Debug, PartialEq, Eq)]
pub enum HandOver {
    /// Not applicable: start normally.
    No,
    /// An elevated instance is running: this process should exit.
    Done,
    /// The task was started but Nabiz hasn't come up yet. It still may: an instance that appears
    /// from here on is our own doing, not a second start by the user.
    TimedOut,
}

/// Unelevated start with CPU temperature wanted and setup done: start the elevated copy through the
/// task (no UAC) and check that it really came up.
pub fn hand_over_to_task() -> HandOver {
    if CpuTemp::open("").state != State::NoAdmin || !task_ready() {
        return HandOver::No;
    }
    if let Some((hwnd, pid)) = running_same_build_elevated() {
        // Already running as admin: this is a second start.
        show_running_menu(hwnd, pid);
        return HandOver::Done;
    }
    // (A different build running as admin is replaced by the copy the task starts.)
    // If the task doesn't bring up Nabiz, carry on unelevated (without CPU temperature).
    start_task_and_wait()
}

/// Runs the task and waits up to ~6 s for an elevated Nabiz to appear.
fn start_task_and_wait() -> HandOver {
    if !autostart::run_task() {
        return HandOver::No;
    }
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(150));
        if running_same_build_elevated().is_some() {
            return HandOver::Done;
        }
    }
    HandOver::TimedOut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevated_instance_is_recognized_when_its_mutex_can_be_opened() {
        assert_eq!(classify(Some(Some(true))), Running::Elevated);
        assert_eq!(classify(Some(None)), Running::Elevated);
        assert_eq!(classify(Some(Some(false))), Running::Yes);
        // Holds the mutex but has no window yet: keep polling.
        assert_eq!(classify(None), Running::Yes);
    }

    #[test]
    fn own_elevation_can_be_read() {
        assert_eq!(process_elevated(std::process::id()), Some(crate::elevate::is_admin()));
    }
}
