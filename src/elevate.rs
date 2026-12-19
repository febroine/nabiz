//! Running as administrator (UAC) and who we are.

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

/// The account's SID ("S-1-5-21-…"): identifies the user for the task and the setup checks.
pub fn user_sid() -> String {
    use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).is_err() {
            return String::new();
        }
        let mut buf = [0u64; 64];
        let mut got = 0u32;
        let ok = GetTokenInformation(tok, TokenUser, Some(buf.as_mut_ptr() as *mut _), std::mem::size_of_val(&buf) as u32, &mut got).is_ok();
        let _ = CloseHandle(tok);
        if !ok {
            return String::new();
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        if ConvertSidToStringSidW(user.User.Sid, &mut s).is_err() {
            return String::new();
        }
        let r = s.to_string().unwrap_or_default();
        let _ = LocalFree(HLOCAL(s.0 as _));
        r
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Starts `file` elevated (UAC prompt), hidden. `None`: declined or couldn't start.
/// `Some(code)`: started; with `wait`, the exit code (None if it didn't finish within 2 minutes).
fn runas(file: &str, params: &str, wait: bool) -> Option<Option<u32>> {
    let file = HSTRING::from(file);
    let params = HSTRING::from(params);
    // Don't start in the caller's folder (e.g. Downloads).
    let dir = HSTRING::from(crate::autostart::system_dir().as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).ok()?;
        if info.hProcess.is_invalid() {
            return Some(None);
        }
        let mut code = None;
        if wait && WaitForSingleObject(info.hProcess, 120_000) == WAIT_OBJECT_0 {
            let mut c = 0u32;
            if GetExitCodeProcess(info.hProcess, &mut c).is_ok() {
                code = Some(c);
            }
        }
        let _ = CloseHandle(info.hProcess);
        Some(code)
    }
}

/// Windows PowerShell arguments that run `script` hidden, without the user's profile.
pub fn ps_args(script: &str) -> [String; 8] {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-EncodedCommand"]
        .map(String::from)
        .into_iter()
        .chain([base64(&utf16)])
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

/// Runs a script in an elevated, hidden Windows PowerShell.
pub fn run_powershell(powershell: &str, script: &str, wait: bool) -> Option<Option<u32>> {
    runas(powershell, &ps_args(script).join(" "), wait)
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodings() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert!(super::user_sid().starts_with("S-1-5-"));
    }
}
