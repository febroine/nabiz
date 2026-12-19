//! Setup, the admin task and starting with Windows.
//!
//! CPU temperature needs access to the PawnIO driver, which needs admin rights. To avoid a UAC prompt
//! on every start, first-time setup (one UAC prompt):
//! - copies the exe to `Program Files\Nabiz`, which the user can't modify,
//! - creates a scheduled task ("Nabiz") with no trigger that runs with the highest privileges.
//!
//! Afterwards, when Nabiz starts unelevated it runs the task with `schtasks /Run` and exits;
//! the task starts Nabiz as admin without a UAC prompt. Auto-running an exe from the user's folder
//! as admin would hand admin rights to any program that can modify that file, so the task only
//! runs the copy in Program Files.
//!
//! Starting with Windows is a value under HKCU\...\Run (no admin rights needed).

use crate::i18n::t;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Nabiz");
const TASK: &str = "Nabiz";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ───────── Start with Windows ─────────

pub fn run_key_set() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_run_key(exe: &Path) {
    let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(v.as_ptr() as *const _), (v.len() * 2) as u32);
    }
}

pub fn remove_run_key() {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
    }
}

/// The exe to autostart: the Program Files copy if setup was done, otherwise this exe.
pub fn startup_exe() -> Option<PathBuf> {
    match installed_exe().filter(|p| p.exists()) {
        Some(p) if task_exists() => Some(p),
        _ => std::env::current_exe().ok(),
    }
}

// ───────── Program Files copy and the task ─────────

pub fn install_dir() -> Option<PathBuf> {
    std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).map(|p| PathBuf::from(p).join("Nabiz"))
}

pub fn installed_exe() -> Option<PathBuf> {
    install_dir().map(|d| d.join("nabiz.exe"))
}

/// Does the running exe have the same contents as the Program Files copy?
pub fn copy_up_to_date() -> bool {
    let (Ok(cur), Some(dst)) = (std::env::current_exe(), installed_exe()) else { return false };
    match (std::fs::read(&cur), std::fs::read(&dst)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Identity of this exe (size + modification time), for "did we already offer setup for this version?".
pub fn exe_stamp() -> u32 {
    let Ok(m) = std::env::current_exe().and_then(std::fs::metadata) else { return 1 };
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    ((m.len() ^ t.rotate_left(17)) as u32) | 1
}

fn system32(exe: &str) -> String {
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{sys}\\System32\\{exe}")
}

fn schtasks(args: &[&str]) -> bool {
    Command::new(system32("schtasks.exe"))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn task_exists() -> bool {
    schtasks(&["/Query", "/TN", TASK])
}

/// Starts the admin task (no UAC prompt).
pub fn run_task() -> bool {
    schtasks(&["/Run", "/TN", TASK])
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Called elevated: copies the exe to Program Files and creates the task.
pub fn install_task() -> Result<PathBuf, String> {
    let dir = install_dir().ok_or(t("Program Files bulunamadı", "Program Files not found"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", t("Klasör oluşturulamadı", "Couldn't create folder")))?;
    let dst = dir.join("nabiz.exe");
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    if !same_file(&cur, &dst) && !copy_up_to_date() && std::fs::copy(&cur, &dst).is_err() {
        // A still-running old copy can't be overwritten, but it can be renamed.
        let old = dir.join("nabiz.old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&dst, &old).map_err(|e| format!("{}: {e}", t("Eski kopya taşınamadı", "Couldn't move the old copy")))?;
        std::fs::copy(&cur, &dst).map_err(|e| format!("{}: {e}", t("Kopyalanamadı", "Couldn't copy")))?;
    }
    let user = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts the Nabiz taskbar monitor as administrator so it can read the CPU temperature.</Description></RegistrationInfo>
  <Triggers />
  <Principals><Principal id="Author"><UserId>{u}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>/from-task</Arguments></Exec></Actions>
</Task>"#,
        u = xml_escape(&user),
        exe = xml_escape(&dst.to_string_lossy())
    );
    // schtasks /XML expects a UTF-16 file with a BOM.
    let mut bytes = vec![0xFF, 0xFE];
    for c in xml.encode_utf16() {
        bytes.extend_from_slice(&c.to_le_bytes());
    }
    let tmp = dir.join("task.xml");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", t("Görev dosyası yazılamadı", "Couldn't write the task file")))?;
    let ok = schtasks(&["/Create", "/F", "/TN", TASK, "/XML", &tmp.to_string_lossy()]);
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(dir.join("nabiz.old"));
    if ok {
        Ok(dst)
    } else {
        Err(t("Zamanlanmış görev oluşturulamadı.", "Couldn't create the scheduled task.").into())
    }
}

/// Elevated: deletes the task and the Program Files copy.
pub fn remove_task_and_copy() {
    schtasks(&["/Delete", "/F", "/TN", TASK]);
    let Some(dir) = install_dir() else { return };
    let exe = dir.join("nabiz.exe");
    let running_from_it = std::env::current_exe().map(|c| same_file(&c, &exe)).unwrap_or(false);
    if running_from_it {
        // A running file can't be deleted: delete it on the next reboot.
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
        unsafe {
            let _ = MoveFileExW(&HSTRING::from(exe.as_os_str()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
            let _ = MoveFileExW(&HSTRING::from(dir.as_os_str()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// From an unelevated process: deletes the task and the copy with a single UAC prompt.
pub fn remove_task_and_copy_elevated() -> bool {
    let Some(dir) = install_dir() else { return false };
    let params = format!("/c schtasks /Delete /F /TN {TASK} & rmdir /s /q \"{}\"", dir.display());
    crate::elevate::run_and_wait(&system32("cmd.exe"), &params, true)
}
