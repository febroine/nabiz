//! Setup, the admin task and starting with Windows.
//!
//! CPU temperature needs access to the PawnIO driver, which needs admin rights. To avoid a UAC prompt
//! on every start, setup (one UAC prompt) does this:
//! 1. An elevated Windows PowerShell (from System32) copies the exe into `Program Files\Nabiz`, a folder
//!    only administrators can modify, and starts that copy with `/setup`. The downloaded exe itself is
//!    never run elevated: from a Downloads folder, a planted DLL next to it would load as admin.
//! 2. The installed copy, now elevated, installs PawnIO if needed and creates a scheduled task ("Nabiz")
//!    with no trigger that runs it with the highest privileges.
//!
//! Afterwards an unelevated Nabiz starts that task (`schtasks /Run`, no prompt); the elevated instance
//! then takes over. The task only ever runs the Program Files copy.
//!
//! Paths come from Windows (known folders), not from environment variables a user could change.
//! Starting with Windows is a value under HKCU\...\Run (no admin rights needed).

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::i18n::t;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Nabiz");
/// Task name before per-user tasks (removed when setup runs again).
const LEGACY_TASK: &str = "Nabiz";
/// Machine-wide lock: one setup or removal at a time.
pub const SETUP_LOCK: &str = "Global\\Nabiz.Setup";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ───────── Start with Windows ─────────

pub fn run_key_set() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

/// Raw Run value, including the launch argument when present.
fn run_key_command() -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = (b.len() * 2) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

/// The executable, without quotes or the startup argument.
pub fn run_key_path() -> Option<PathBuf> {
    let command = run_key_command()?;
    crate::launch::parse_run_command(&command).map(|(path, _)| PathBuf::from(path))
}

/// Upgrade old path-only entries without enabling startup for users who disabled it.
/// Preserve the target chosen by the existing update/installation logic.
pub fn migrate_run_key() {
    if let Some(command) = run_key_command() {
        if let Some((path, true)) = crate::launch::parse_run_command(&command) {
            set_run_key(Path::new(path));
        }
    }
}

pub fn set_run_key(exe: &Path) {
    let v: Vec<u16> = crate::launch::run_command(&exe.to_string_lossy()).encode_utf16().chain([0]).collect();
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

// ───────── Paths ─────────

fn program_files() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

pub fn system_dir() -> PathBuf {
    let mut b = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    if n == 0 || n >= b.len() {
        return PathBuf::from("C:\\Windows\\System32");
    }
    PathBuf::from(String::from_utf16_lossy(&b[..n]))
}

pub fn install_dir() -> Option<PathBuf> {
    program_files().map(|p| p.join("Nabiz"))
}

pub fn installed_exe() -> Option<PathBuf> {
    install_dir().map(|d| d.join("nabiz.exe"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Is this process the Program Files copy?
pub fn running_installed() -> bool {
    match (std::env::current_exe(), installed_exe()) {
        (Ok(c), Some(i)) => same_file(&c, &i),
        _ => false,
    }
}

/// Same contents? Sizes first, so the common "different version" case doesn't read both files.
pub fn same_contents(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) if x.len() == y.len() => {}
        _ => return false,
    }
    match (std::fs::read(a), std::fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Does the running exe have the same contents as the Program Files copy?
pub fn copy_up_to_date() -> bool {
    match (std::env::current_exe(), installed_exe()) {
        (Ok(c), Some(i)) => same_contents(&c, &i),
        _ => false,
    }
}

/// Identity of this build (version + size + modification time), for "did we already offer setup for it?".
pub fn exe_stamp() -> u32 {
    let mut h: u32 = 2166136261;
    for b in env!("CARGO_PKG_VERSION").bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    if let Ok(m) = std::env::current_exe().and_then(std::fs::metadata) {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        h ^= (m.len() ^ t.rotate_left(17)) as u32;
    }
    h | 1
}

// ───────── The task ─────────

fn schtasks(args: &[&str]) -> bool {
    Command::new(system_dir().join("schtasks.exe"))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// One task per Windows account, so two administrators on one PC don't replace each other's task.
fn task_name() -> String {
    format!("Nabiz-{}", crate::elevate::user_sid())
}

pub fn task_exists() -> bool {
    schtasks(&["/Query", "/TN", &task_name()])
}

/// Does the shared task of earlier builds exist and belong to this account? (Another account's
/// task is left alone.)
pub fn legacy_task_ours() -> bool {
    let Ok(out) = Command::new(system_dir().join("schtasks.exe"))
        .args(["/Query", "/TN", LEGACY_TASK, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let xml = String::from_utf8_lossy(&out.stdout);
    let Some(uid) = xml.split("<UserId>").nth(1).and_then(|r| r.split("</UserId>").next()) else { return false };
    let uid = uid.trim().to_lowercase();
    let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    uid == crate::elevate::user_sid().to_lowercase() || (!user.is_empty() && (uid == user || uid.ends_with(&format!("\\{user}"))))
}

/// Starts the admin task (no UAC prompt).
pub fn run_task() -> bool {
    schtasks(&["/Run", "/TN", &task_name()])
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Elevated, from the Program Files copy: creates (or updates) the task that starts `exe` as admin.
pub fn create_task(exe: &Path, user_sid: &str) -> Result<(), String> {
    let dir = exe.parent().ok_or(t("Program Files bulunamadı", "Program Files not found"))?;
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
        u = xml_escape(user_sid),
        exe = xml_escape(&exe.to_string_lossy())
    );
    // schtasks /XML expects a UTF-16 file with a BOM.
    let mut bytes = vec![0xFF, 0xFE];
    for c in xml.encode_utf16() {
        bytes.extend_from_slice(&c.to_le_bytes());
    }
    let tmp = dir.join(format!("task-{}.xml", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", t("Görev dosyası yazılamadı", "Couldn't write the task file")))?;
    let ok = schtasks(&["/Create", "/F", "/TN", &task_name(), "/XML", &tmp.to_string_lossy()]);
    let _ = std::fs::remove_file(&tmp);
    if ok {
        // Earlier builds used one shared task name.
        if legacy_task_ours() {
            let _ = schtasks(&["/Delete", "/F", "/TN", LEGACY_TASK]);
        }
        Ok(())
    } else {
        Err(t("Zamanlanmış görev oluşturulamadı.", "Couldn't create the scheduled task.").into())
    }
}

/// Elevated, from the installed copy, when setup failed: moves this exe aside and puts back the
/// previous one (`old`, a file name in the install folder), so the task and the Run key keep
/// starting a build that worked.
pub fn rollback(old: Option<&str>) {
    let Some(dir) = install_dir() else { return };
    let cur = dir.join("nabiz.exe");
    let aside = dir.join(format!("nabiz.old-failed-{}", std::process::id()));
    if std::fs::rename(&cur, &aside).is_err() {
        return;
    }
    // Only a plain file name made by the copy step.
    let Some(old) = old.filter(|o| o.starts_with("nabiz.old-") && !o.contains(['\\', '/', ':'])) else { return };
    if std::fs::rename(dir.join(old), &cur).is_err() {
        let _ = std::fs::rename(&aside, &cur);
    }
}

/// Is a setup or removal running right now (possibly from another account)?
pub fn setup_busy() -> bool {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
    unsafe {
        match CreateMutexW(None, false, &windows::core::HSTRING::from(SETUP_LOCK)) {
            Ok(h) => {
                let existed = GetLastError() == ERROR_ALREADY_EXISTS;
                let w = WaitForSingleObject(h, 0);
                let free = w == WAIT_OBJECT_0 || w == WAIT_ABANDONED;
                if free {
                    let _ = ReleaseMutex(h);
                }
                let _ = CloseHandle(h);
                existed && !free
            }
            // Created by an elevated setup we can't open: it exists, so it's in use.
            Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        }
    }
}

/// Removes copies left by earlier updates (they may still be in use until the old instance exits).
pub fn cleanup_old_copies() {
    let Some(dir) = install_dir() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("nabiz.old") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ───────── Elevated helpers (Windows PowerShell, one UAC prompt) ─────────

/// A PowerShell single-quoted string literal.
fn ps_quote(s: &str) -> String {
    // PowerShell also ends a single-quoted string at the typographic quotes ‘ ’ ‚ ‛: double those too.
    let mut o = String::with_capacity(s.len() + 2);
    o.push('\'');
    for c in s.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            o.push(c);
        }
        o.push(c);
    }
    o.push('\'');
    o
}

fn powershell() -> String {
    system_dir().join("WindowsPowerShell\\v1.0\\powershell.exe").to_string_lossy().into_owned()
}

pub enum Install {
    Started,
    Declined,
    /// Another account's administrator approved the prompt: nothing was changed.
    WrongUser,
    Failed,
}

/// Copies this exe into Program Files and starts that copy elevated with `/setup`.
/// `enable`: the user asked for CPU temperature (from the menu), so turn it on even for an update.
pub fn install_elevated(user_sid: &str, update: bool, enable: bool) -> Install {
    let (Ok(src), Some(dir)) = (std::env::current_exe(), install_dir()) else { return Install::Failed };
    let script = install_script(&src, &dir, user_sid, update, enable);
    // Waits for the copy (the script gives up on the setup lock after 60 s, well within the 120 s we
    // wait), not for the setup that follows.
    match crate::elevate::run_powershell(&powershell(), &script, true) {
        None => Install::Declined,
        Some(Some(0)) => Install::Started,
        Some(Some(3)) => Install::WrongUser,
        Some(_) => Install::Failed,
    }
}

fn install_script(src: &Path, dir: &Path, user_sid: &str, update: bool, enable: bool) -> String {
    // Checks the account first: if another account's administrator approved the prompt, nothing is
    // touched. Then, under the setup lock: copy to a new name, move the old exe aside (a running exe
    // can be renamed, not overwritten), swap, and start the copy. On any failure, put the old exe back.
    format!(
        r#"$ErrorActionPreference = 'Stop'
if ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value -ne {sid}) {{ exit 3 }}
$lock = New-Object System.Threading.Mutex($false, {lock})
$got = $false
try {{ $got = $lock.WaitOne(60000) }} catch [System.Threading.AbandonedMutexException] {{ $got = $true }}
if (-not $got) {{ exit 4 }}
$src = {src}; $dir = {dir}
$dst = Join-Path $dir 'nabiz.exe'; $new = Join-Path $dir ('nabiz.new-' + [guid]::NewGuid().ToString('N')); $old = $null; $promoted = $false
function Restore {{
  if (Test-Path -LiteralPath $new) {{ Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue }}
  if ($promoted) {{ Remove-Item -LiteralPath $dst -Force -ErrorAction SilentlyContinue }}
  if ($old -and -not (Test-Path -LiteralPath $dst)) {{ Move-Item -LiteralPath $old -Destination $dst -Force -ErrorAction SilentlyContinue }}
}}
try {{
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  Copy-Item -LiteralPath $src -Destination $new -Force
  if (Test-Path -LiteralPath $dst) {{
    $old = Join-Path $dir ('nabiz.old-' + [guid]::NewGuid().ToString('N'))
    Move-Item -LiteralPath $dst -Destination $old -Force
  }}
  Move-Item -LiteralPath $new -Destination $dst -Force
  $promoted = $true
  # The installed copy finishes setup; it gets the old exe's name to put it back if setup fails.
  $a = @('/setup', {user})
  if ($old) {{ $a += ('/old:' + (Split-Path -Leaf $old)) }}
  if ({update}) {{ $a += '/update' }}
  if ({enable}) {{ $a += '/enable' }}
  Start-Process -FilePath $dst -ArgumentList $a -WorkingDirectory $dir
}} catch {{
  Restore
  $lock.ReleaseMutex()
  exit 1
}}
$lock.ReleaseMutex()
exit 0
"#,
        sid = ps_quote(user_sid),
        lock = ps_quote(SETUP_LOCK),
        src = ps_quote(&src.to_string_lossy()),
        dir = ps_quote(&dir.to_string_lossy()),
        user = ps_quote(&format!("/user:{user_sid}")),
        update = if update { "$true" } else { "$false" },
        enable = if enable { "$true" } else { "$false" },
    )
}

pub enum Removal {
    Done,
    /// Removal waits for this process to exit (we run from the folder being deleted).
    AfterExit,
    Declined,
    Failed,
}

fn removal_script(dir: &Path, wait_pid: Option<u32>) -> String {
    // When it runs after Nabiz has exited, nobody else can report a failure: the script says it itself.
    format!(
        r#"$dir = {dir}
$wait = {pid}
function Fail($code) {{
  if ($wait) {{ (New-Object -ComObject WScript.Shell).Popup({msg}, 0, 'Nabiz', 48) | Out-Null }}
  exit $code
}}
if ($wait) {{ Wait-Process -Id $wait -Timeout 60 -ErrorAction SilentlyContinue }}
$lock = New-Object System.Threading.Mutex($false, {lock})
$got = $false
try {{ $got = $lock.WaitOne(60000) }} catch [System.Threading.AbandonedMutexException] {{ $got = $true }}
if (-not $got) {{ Fail 4 }}
try {{ $svc = New-Object -ComObject Schedule.Service; $svc.Connect(); $root = $svc.GetFolder('\') }} catch {{ Fail 3 }}
$t = $null
try {{ $t = $root.GetTask({task}) }} catch {{ }}
if ($t) {{ try {{ $root.DeleteTask({task}, 0) }} catch {{ Fail 2 }} }}
# The shared task of earlier builds, if it was this account's.
$me = [Security.Principal.WindowsIdentity]::GetCurrent()
$lt = $null
try {{ $lt = $root.GetTask('Nabiz') }} catch {{ }}
if ($lt) {{
  $uid = $lt.Definition.Principal.UserId
  if ($uid -eq $me.User.Value -or $uid -eq $me.Name -or $uid -eq $me.Name.Split('\')[-1]) {{
    try {{ $root.DeleteTask('Nabiz', 0) }} catch {{ Fail 2 }}
  }}
}}
# Another Windows account still uses the shared copy (its own task, or another account's old shared one): keep the folder.
$others = @($root.GetTasks(1) | Where-Object {{ $_.Name -like 'Nabiz-*' -or $_.Name -eq 'Nabiz' }})
if ($others.Count -gt 0) {{ exit 0 }}
for ($i = 0; $i -lt 40 -and (Test-Path -LiteralPath $dir); $i++) {{
  Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
  if (Test-Path -LiteralPath $dir) {{ Start-Sleep -Milliseconds 250 }}
}}
if (Test-Path -LiteralPath $dir) {{ Fail 1 }}
exit 0
"#,
        dir = ps_quote(&dir.to_string_lossy()),
        pid = wait_pid.unwrap_or(0),
        msg = ps_quote(&format!(
            "{} {}",
            t("Nabiz tam kaldırılamadı. Şunları elle silebilirsin: Görev Zamanlayıcı'daki \"Nabiz-…\" görevi ve klasör", "Nabiz couldn't be removed completely. You can delete these by hand: the \"Nabiz-…\" task in Task Scheduler and the folder"),
            dir.to_string_lossy()
        )),
        lock = ps_quote(SETUP_LOCK),
        task = ps_quote(&task_name()),
    )
}

/// Is there anything that needs admin rights to remove?
pub fn installed() -> bool {
    // The folder alone counts too: a failed first setup leaves only a moved-aside copy in it.
    task_exists() || legacy_task_ours() || install_dir().is_some_and(|d| d.exists())
}

/// Deletes the task and the Program Files folder: directly if we're admin, otherwise with one UAC
/// prompt. If we run from that folder ourselves, the removal finishes after this process exits.
pub fn remove_installed() -> Removal {
    let Some(dir) = install_dir() else { return Removal::Done };
    if !installed() {
        return Removal::Done;
    }
    let ours = running_installed();
    let script = removal_script(&dir, ours.then(std::process::id));
    if crate::elevate::is_admin() {
        let child = Command::new(powershell())
            .args(crate::elevate::ps_args(&script))
            .current_dir(system_dir())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        return match child {
            Err(_) => Removal::Failed,
            Ok(_) if ours => Removal::AfterExit,
            Ok(mut c) => match c.wait() {
                Ok(s) if s.success() => Removal::Done,
                _ => Removal::Failed,
            },
        };
    }
    match crate::elevate::run_powershell(&powershell(), &script, !ours) {
        None => Removal::Declined,
        Some(_) if ours => Removal::AfterExit,
        Some(Some(0)) => Removal::Done,
        Some(_) => Removal::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The generated scripts must parse (PowerShell reports syntax errors only when run elevated).
    fn parses(script: &str) {
        let check = "$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput([Console]::In.ReadToEnd(), [ref]$null, [ref]$e); if ($e.Count) { $e | ForEach-Object { $_.Message }; exit 1 }";
        let mut c = Command::new(powershell())
            .args(["-NoProfile", "-NonInteractive", "-Command", check])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        c.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), script);
    }

    #[test]
    fn scripts_parse() {
        let dir = Path::new("C:\\Program Files\\Nabiz");
        parses(&install_script(Path::new("C:\\Users\\o'brien\\Downloads\\nabiz.exe"), dir, "S-1-5-21-1-2-3-1001", true, true));
        parses(&install_script(Path::new("C:\\Users\\O\u{2019}Brien\\Downloads\\nabiz.exe"), dir, "S-1-5-21-1-2-3-1001", false, false));
        parses(&removal_script(dir, Some(1234)));
        parses(&removal_script(dir, None));
    }
}
