//! CPU temperature through the PawnIO driver.
//!
//! On Windows the CPU's temperature registers can only be read from kernel mode. PawnIO is a signed,
//! general-purpose driver; we load a small signed "module" into it and do only the reads that
//! module allows. Modules: vendor/pawnio (PawnIO.Modules 0.2.12, LGPL-2.1).

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{RegOpenKeyExW, RegCloseKey, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, StartServiceW, SC_MANAGER_CONNECT, SERVICE_START,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::System::IO::DeviceIoControl;

static AMD_MODULE: &[u8] = include_bytes!("../../vendor/pawnio/AMDFamily17.bin");
static INTEL_MODULE: &[u8] = include_bytes!("../../vendor/pawnio/IntelMSR.bin");

// PawnIO control codes: CTL_CODE(0xA1B2, 0x821 / 0x841, METHOD_BUFFERED, FILE_ANY_ACCESS)
const IOCTL_PIO_LOAD_BINARY: u32 = 0xA1B2_2084;
const IOCTL_PIO_EXECUTE_FN: u32 = 0xA1B2_2104;

const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Ok,
    /// PawnIO isn't installed.
    NoDriver,
    /// The driver is there but this process isn't elevated.
    NoAdmin,
    /// Unsupported processor (e.g. ARM or a very old AMD).
    Unsupported,
    Failed,
}

#[derive(Clone, Copy)]
enum Vendor {
    Intel { tjmax: f32 },
    Amd { offset: f32 },
}

pub struct CpuTemp {
    h: HANDLE,
    vendor: Option<Vendor>,
    pci_mutex: HANDLE,
    pub state: State,
}

fn cpu_vendor() -> Option<(bool, u32)> {
    #[cfg(target_arch = "x86_64")]
    #[allow(unused_unsafe)]
    unsafe {
        use core::arch::x86_64::__cpuid;
        let r = __cpuid(0);
        let mut id = [0u8; 12];
        id[0..4].copy_from_slice(&r.ebx.to_le_bytes());
        id[4..8].copy_from_slice(&r.edx.to_le_bytes());
        id[8..12].copy_from_slice(&r.ecx.to_le_bytes());
        let f = __cpuid(1).eax;
        let family = ((f >> 8) & 0xF) + if (f >> 8) & 0xF == 0xF { (f >> 20) & 0xFF } else { 0 };
        return match &id {
            b"GenuineIntel" => Some((true, family)),
            b"AuthenticAMD" => Some((false, family)),
            _ => None,
        };
    }
    #[allow(unreachable_code)]
    None
}

/// On older Zen 1/Zen+ models Tctl reads higher than the real temperature by a fixed offset.
fn amd_tctl_offset(brand: &str) -> f32 {
    const T: [(&str, f32); 6] = [
        ("1600X", 20.0),
        ("1700X", 20.0),
        ("1800X", 20.0),
        ("2700X", 10.0),
        ("Threadripper 19", 27.0),
        ("Threadripper 29", 27.0),
    ];
    T.iter().find(|(id, _)| brand.contains(id)).map(|t| t.1).unwrap_or(0.0)
}

/// Is the PawnIO driver installed (its service registered), even if it isn't running?
pub fn driver_installed() -> bool {
    let mut k = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Services\\PawnIO"), 0, KEY_READ, &mut k).is_ok();
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    }
}

/// Elevated: starts the PawnIO service. It's a demand-start driver, so after a reboot it may not be
/// running until something starts it.
pub fn start_driver() -> bool {
    unsafe {
        let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return false };
        let ok = match OpenServiceW(scm, w!("PawnIO"), SERVICE_START) {
            Ok(svc) => {
                // Already running counts as success too.
                let r = StartServiceW(svc, None).is_ok() || GetLastError().0 == 1056;
                let _ = CloseServiceHandle(svc);
                r
            }
            Err(_) => false,
        };
        let _ = CloseServiceHandle(scm);
        ok
    }
}

fn open_device() -> Result<HANDLE, windows::Win32::Foundation::WIN32_ERROR> {
    unsafe {
        CreateFileW(
            w!("\\\\?\\GLOBALROOT\\Device\\PawnIO"),
            GENERIC_READ_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            HANDLE::default(),
        )
        .map_err(|_| GetLastError())
    }
}

impl CpuTemp {
    pub fn open(brand: &str) -> Self {
        let mut s = Self { h: HANDLE::default(), vendor: None, pci_mutex: HANDLE::default(), state: State::Failed };
        let Some((intel, family)) = cpu_vendor() else {
            s.state = State::Unsupported;
            return s;
        };
        if !intel && family < 0x17 {
            s.state = State::Unsupported;
            return s;
        }
        let mut h = open_device();
        if h.is_err() && h != Err(ERROR_ACCESS_DENIED) && driver_installed() && crate::elevate::is_admin() && start_driver() {
            h = open_device();
        }
        let h = match h {
            Ok(h) => h,
            Err(e) => {
                let installed = driver_installed();
                s.state = if crate::elevate::is_admin() {
                    // Elevated and still no device: the driver is missing or broken (setup can repair it).
                    if installed {
                        State::Failed
                    } else {
                        State::NoDriver
                    }
                } else if e == ERROR_ACCESS_DENIED || installed {
                    // Unelevated: admin rights are what's missing (an elevated process can also start a stopped driver).
                    State::NoAdmin
                } else {
                    State::NoDriver
                };
                return s;
            }
        };
        s.h = h;
        let module = if intel { INTEL_MODULE } else { AMD_MODULE };
        let mut got = 0u32;
        let loaded = unsafe {
            DeviceIoControl(
                h,
                IOCTL_PIO_LOAD_BINARY,
                Some(module.as_ptr() as *const _),
                module.len() as u32,
                None,
                0,
                Some(&mut got),
                None,
            )
        };
        if loaded.is_err() {
            s.close();
            s.state = State::Failed;
            return s;
        }
        if intel {
            // MSR_TEMPERATURE_TARGET (0x1A2), bits 23:16 = TjMax
            let tj = s.exec("ioctl_read_msr", 0x1A2).map(|v| ((v >> 16) & 0xFF) as f32).unwrap_or(0.0);
            s.vendor = Some(Vendor::Intel { tjmax: if (60.0..=130.0).contains(&tj) { tj } else { 100.0 } });
        } else {
            // Shared lock that serializes SMN access with other hardware tools (LibreHardwareMonitor etc.).
            s.pci_mutex = unsafe { CreateMutexW(None, false, w!("Global\\Access_PCI")) }.unwrap_or_default();
            if s.pci_mutex.is_invalid() {
                // Without the shared lock every reading would be skipped: report it instead of "Ok".
                s.close();
                s.state = State::Failed;
                return s;
            }
            s.vendor = Some(Vendor::Amd { offset: amd_tctl_offset(brand) });
        }
        s.state = State::Ok;
        s
    }

    fn exec(&self, func: &str, arg: u64) -> Option<u64> {
        let mut input = [0u8; 40];
        let n = func.len().min(31);
        input[..n].copy_from_slice(&func.as_bytes()[..n]);
        input[32..40].copy_from_slice(&arg.to_le_bytes());
        let mut out = 0u64;
        let mut got = 0u32;
        unsafe {
            DeviceIoControl(
                self.h,
                IOCTL_PIO_EXECUTE_FN,
                Some(input.as_ptr() as *const _),
                input.len() as u32,
                Some(&mut out as *mut u64 as *mut _),
                8,
                Some(&mut got),
                None,
            )
            .ok()?;
        }
        (got >= 8).then_some(out)
    }

    pub fn read(&self) -> Option<f32> {
        if self.state != State::Ok {
            return None;
        }
        let t = match self.vendor? {
            Vendor::Intel { tjmax } => {
                // IA32_PACKAGE_THERM_STATUS (0x1B1), bits 22:16 = degrees below TjMax
                let v = self.exec("ioctl_read_msr", 0x1B1)?;
                tjmax - ((v >> 16) & 0x7F) as f32
            }
            Vendor::Amd { offset } => {
                // Without the shared lock we could collide with another tool's SMN access: skip the reading.
                if self.pci_mutex.is_invalid() {
                    return None;
                }
                let w = unsafe { WaitForSingleObject(self.pci_mutex, 20) };
                if w != WAIT_OBJECT_0 && w != WAIT_ABANDONED {
                    return None;
                }
                // SMU THM_TCON_CUR_TMP (SMN 0x59800): bits 31:21 = temperature × 8, bit 19 = -49 °C range
                let v = self.exec("ioctl_read_smn", 0x0005_9800);
                unsafe {
                    let _ = ReleaseMutex(self.pci_mutex);
                }
                let v = v?;
                let mut c = ((v >> 21) & 0x7FF) as f32 / 8.0;
                if v & (1 << 19) != 0 {
                    c -= 49.0;
                }
                c - offset
            }
        };
        (t > 0.0 && t < 125.0).then_some(t)
    }

    fn close(&mut self) {
        if !self.h.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.h);
            }
            self.h = HANDLE::default();
        }
    }
}

impl Drop for CpuTemp {
    fn drop(&mut self) {
        self.close();
        if !self.pci_mutex.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.pci_mutex);
            }
        }
    }
}
