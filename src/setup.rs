//! First-run setup for CPU temperature: the explanation, PawnIO and the admin task.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO};

use crate::autostart;
use crate::config::Config;
use crate::elevate;
use crate::i18n::t;
use crate::sensors::cputemp::{CpuTemp, State};

/// PawnIO's official, signed installer (github.com/namazso/PawnIO.Setup), pinned by hash.
const PAWNIO_URL: &str = "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";
const PAWNIO_SHA256: &str = "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Nabiz has no taskbar button: without these a dialog can open hidden behind other windows.
pub const ON_TOP: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE =
    windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(MB_TOPMOST.0 | MB_SETFOREGROUND.0);

fn message(text: &str, flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE) -> bool {
    unsafe { MessageBoxW(HWND::default(), &HSTRING::from(text), w!("Nabiz"), flags | ON_TOP) == IDYES }
}

fn wrong_user() -> &'static str {
    t(
        "Yönetici onayı başka bir hesapla verildi; hiçbir şey değiştirilmedi. CPU sıcaklığı, Nabiz'i kullanan hesap yönetici olduğunda kurulabilir.",
        "Administrator approval was given with a different account, so nothing was changed. CPU temperature can be set up when the account using Nabiz is an administrator.",
    )
}

/// Is setup worth offering in this (unelevated) process?
pub fn needed(state: State) -> bool {
    matches!(state, State::NoAdmin | State::NoDriver) && !crate::instance::task_ready()
}

/// Explains what setup does and asks. `true`: the user agreed.
/// Set up before, but this exe is a different build than the installed copy.
pub fn is_update() -> bool {
    autostart::task_exists() && !autostart::running_installed() && !autostart::copy_up_to_date()
}

pub fn ask(owner: HWND) -> bool {
    let update = is_update();
    let text = if update {
        t(
            "Bu Nabiz sürümü kurulu kopyadan farklı.\n\nKurulu kopya (Program Files\\Nabiz) bu sürümle güncellensin mi? Windows bir kez yönetici onayı isteyecek.",
            "This Nabiz build differs from the installed copy.\n\nUpdate the installed copy (Program Files\\Nabiz) to this build? Windows will ask for administrator approval once.",
        )
    } else {
        t(
            "CPU sıcaklığını okumak için Nabiz'in yönetici olarak çalışması gerekiyor. Bir kez onay verirsen:\n\n\
             • Nabiz, Program Files\\Nabiz klasörüne kopyalanır\n\
             • Gerekirse imzalı, açık kaynak PawnIO sürücüsü kurulur\n\
             • Nabiz'i her açılışta onay sormadan yönetici olarak başlatan bir zamanlanmış görev eklenir\n\
             • Nabiz Windows ile başlar (sağ tık menüsünden kapatılabilir)\n\n\
             Şimdi kurulsun mu? Hayır dersen Nabiz CPU sıcaklığı olmadan çalışır; istediğinde menüden etkinleştirebilirsin.",
            "Reading the CPU temperature needs administrator rights. If you approve once:\n\n\
             • Nabiz is copied to Program Files\\Nabiz\n\
             • The signed, open-source PawnIO driver is installed if needed\n\
             • A scheduled task is added that starts Nabiz as administrator without asking each time\n\
             • Nabiz starts with Windows (you can turn this off in the right-click menu)\n\n\
             Set it up now? If you choose No, Nabiz runs without CPU temperature; you can enable it later from the menu.",
        )
    };
    unsafe { MessageBoxW(owner, &HSTRING::from(text), w!("Nabiz"), MB_YESNO | MB_ICONINFORMATION | ON_TOP) == IDYES }
}

pub enum Outcome {
    /// The installed copy is finishing setup and will replace this instance.
    Started,
    /// UAC declined or another account approved: nothing changed.
    NotDone,
    /// Something broke: worth offering again next time.
    Failed,
}

/// After the user agreed: one UAC prompt; the installed copy then finishes setup and replaces us.
/// Runs on a worker thread (the prompt and the copy can take a while) and posts `msg` to `main`
/// with the result for [`report`]; the strip keeps updating meanwhile.
/// `enable`: started from the menu, so CPU temperature is turned on even when this is an update.
pub fn start_async(main: HWND, msg: u32, enable: bool) {
    let update = is_update();
    let sid = elevate::user_sid();
    let target = main.0 as isize;
    std::thread::spawn(move || {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let code = match autostart::install_elevated(&sid, update, enable) {
            autostart::Install::Started => 0,
            autostart::Install::Declined => 1,
            autostart::Install::WrongUser => 2,
            autostart::Install::Failed => 3,
        };
        unsafe {
            let _ = PostMessageW(HWND(target as _), msg, WPARAM(code), LPARAM(0));
        }
    });
}

/// Shows the result of [`start_async`] (nothing on success).
pub fn report(owner: HWND, code: usize) -> Outcome {
    let (text, icon, outcome) = match code {
        0 => return Outcome::Started,
        1 => (
            t(
                "Kurulum başlatılmadı (yönetici onayı verilmedi). Nabiz CPU sıcaklığı olmadan çalışmaya devam ediyor; istediğinde menüden etkinleştirebilirsin.",
                "Setup didn't start (administrator approval wasn't given). Nabiz keeps running without CPU temperature; you can enable it later from the menu.",
            ),
            MB_ICONINFORMATION,
            Outcome::NotDone,
        ),
        2 => (wrong_user(), MB_ICONWARNING, Outcome::NotDone),
        _ => (
            t(
                "Nabiz, Program Files\\Nabiz klasörüne kopyalanamadı ya da oradan başlatılamadı. Nabiz CPU sıcaklığı olmadan çalışmaya devam ediyor.",
                "Nabiz couldn't be copied to Program Files\\Nabiz or started from there. It keeps running without CPU temperature.",
            ),
            MB_ICONWARNING,
            Outcome::Failed,
        ),
    };
    unsafe {
        MessageBoxW(owner, &HSTRING::from(text), w!("Nabiz"), icon | ON_TOP);
    }
    outcome
}

/// Holds the machine-wide setup lock until dropped.
pub struct SetupLock(windows::Win32::Foundation::HANDLE);

impl SetupLock {
    /// `None` if another setup holds it for more than five minutes, or it can't be created.
    fn take() -> Option<Self> {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        unsafe {
            let h = CreateMutexW(None, false, &HSTRING::from(autostart::SETUP_LOCK)).ok()?;
            let w = WaitForSingleObject(h, 300_000);
            if w == WAIT_OBJECT_0 || w == WAIT_ABANDONED {
                Some(Self(h))
            } else {
                let _ = CloseHandle(h);
                None
            }
        }
    }
}

impl Drop for SetupLock {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn sha256_hex(data: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    st.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Elevated: installs PawnIO if it's missing. The installer goes to the admin-only install folder
/// and only runs if its hash matches.
fn install_pawnio(dir: &Path) -> Result<(), String> {
    // open() also starts an installed but stopped driver (we are admin here). Anything else than a
    // working driver (missing, or installed but broken) gets the installer, which also repairs.
    if matches!(CpuTemp::open("").state, State::Ok | State::Unsupported) {
        return Ok(());
    }
    let file = dir.join(format!("PawnIO_setup-{}.exe", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let downloaded = Command::new(autostart::system_dir().join("curl.exe"))
        .args(["-fsSL", "--proto", "=https", "--tlsv1.2", "--max-time", "180", "-o"])
        .arg(&file)
        .arg(PAWNIO_URL)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if !downloaded {
        let _ = std::fs::remove_file(&file);
        return Err(t(
            "PawnIO indirilemedi. İnternet bağlantını kontrol edip menüden tekrar dene.",
            "Couldn't download PawnIO. Check your internet connection and try again from the menu.",
        )
        .into());
    }
    let ok = std::fs::read(&file).ok().and_then(|b| sha256_hex(&b)).is_some_and(|h| h == PAWNIO_SHA256);
    if !ok {
        let _ = std::fs::remove_file(&file);
        return Err(t("İndirilen PawnIO kurulum dosyası doğrulanamadı; çalıştırılmadı.", "The downloaded PawnIO installer failed verification and was not run.").into());
    }
    let status = Command::new(&file).args(["-install", "-silent"]).current_dir(dir).status();
    let _ = std::fs::remove_file(&file);
    if CpuTemp::open("").state == State::Ok {
        return Ok(());
    }
    Err(format!(
        "{} ({}: {:?})",
        t("PawnIO kurulamadı.", "PawnIO could not be installed."),
        t("çıkış kodu", "exit code"),
        status.ok().and_then(|s| s.code())
    ))
}

/// Elevated (`/setup`, from the installed copy). `None`: refused or failed; this process should exit
/// and leave the running instance alone. On success the setup lock is returned: hold it until this
/// instance has taken over, so an uninstall can't run in between.
pub fn run_elevated(cfg: &mut Config, args: &[String]) -> Option<SetupLock> {
    let (Some(exe), Some(dir)) = (autostart::installed_exe(), autostart::install_dir()) else { return None };
    if !autostart::running_installed() {
        // Never do setup as admin from a user-writable folder.
        return None;
    }
    // The task must run as the user who asked for it. If someone else's admin account approved
    // the prompt (standard user), this process isn't that user.
    let arg = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)).map(str::to_string);
    let me = elevate::user_sid();
    if me.is_empty() || arg("/user:").as_deref() != Some(me.as_str()) {
        message(wrong_user(), MB_ICONWARNING);
        return None;
    }
    // The previous exe, moved aside by the copy step: put back if setup fails.
    let old = arg("/old:");
    let update = args.iter().any(|a| a.eq_ignore_ascii_case("/update"));
    let enable = args.iter().any(|a| a.eq_ignore_ascii_case("/enable"));
    // One setup or removal at a time (two accounts, or a double click).
    let Some(lock) = SetupLock::take() else {
        autostart::rollback(old.as_deref());
        let mut c = Config::load();
        c.setup_asked = 0;
        c.save();
        message(
            t("Başka bir Nabiz kurulumu ya da kaldırması sürüyor. Biraz sonra menüden tekrar dene.", "Another Nabiz setup or uninstall is running. Try again from the menu in a moment."),
            MB_ICONWARNING,
        );
        return None;
    };
    let result = setup_locked(&exe, &dir, &me);
    if result.is_err() {
        autostart::rollback(old.as_deref());
    } else {
        autostart::cleanup_old_copies();
    }
    // Settings may have changed in the running instance during the download: save only these.
    *cfg = Config::load();
    match result {
        // An update keeps the user's CPU temperature choice; a setup (or an explicit enable) asked for it.
        Ok(()) if !update || enable => cfg.cpu_temp = true,
        Ok(()) => {}
        // Not done: offer setup again at the next unelevated start.
        Err(_) => cfg.setup_asked = 0,
    }
    cfg.save();
    if let Err(e) = result {
        drop(lock);
        message(&format!("{}\n\n{e}", t("CPU sıcaklığı etkinleştirilemedi.", "Couldn't enable CPU temperature.")), MB_ICONWARNING);
        // The running instance carries on as before; this one doesn't take over.
        return None;
    }
    Some(lock)
}

fn setup_locked(exe: &Path, dir: &Path, sid: &str) -> Result<(), String> {
    // Without a working driver the task would be useless: stop before changing anything else.
    install_pawnio(dir)?;
    let first_time = !autostart::task_exists() && !autostart::legacy_task_ours();
    autostart::create_task(exe, sid)?;
    // Start with Windows on first setup; later keep the user's choice and point it at the new copy.
    if first_time || autostart::run_key_set() {
        autostart::set_run_key(exe);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256() {
        assert_eq!(super::sha256_hex(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
