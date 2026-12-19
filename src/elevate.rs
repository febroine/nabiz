//! Running as administrator (UAC).

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

/// Starts with a UAC prompt. `false` if the user declines.
fn runas(file: &str, params: &str, hidden: bool, wait: bool) -> bool {
    let file = HSTRING::from(file);
    let params = HSTRING::from(params);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: if wait { SEE_MASK_NOCLOSEPROCESS } else { Default::default() },
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: if hidden { SW_HIDE.0 } else { SW_SHOWNORMAL.0 },
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            return false;
        }
        if wait && !info.hProcess.is_invalid() {
            WaitForSingleObject(info.hProcess, 60_000);
            let _ = CloseHandle(info.hProcess);
        }
    }
    true
}

pub fn run_and_wait(file: &str, params: &str, hidden: bool) -> bool {
    runas(file, params, hidden, true)
}

/// Restarts this exe as administrator with the given arguments.
pub fn relaunch_self(args: &str) -> bool {
    match std::env::current_exe() {
        Ok(exe) => runas(&exe.to_string_lossy(), args, false, false),
        Err(_) => false,
    }
}
