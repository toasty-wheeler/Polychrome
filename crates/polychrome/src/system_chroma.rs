//! System-wide install: make every game believe a Chroma SDK is present.
//!
//! Games look for Chroma by loading RzChromaSDK64.dll / RzChromaSDK.dll from
//! System32 / SysWOW64 (where Razer's installer puts them), and some also
//! check the "Razer Chroma SDK" registry key. Installing Polychrome's bridge
//! there (needs admin) turns the game's Chroma option on without Razer's
//! software, and the game's lighting comes to Polychrome. A Razer DLL that
//! gets replaced is backed up and restored on removal.

use crate::games::{bridge_dir, is_ours, shipped};
use std::path::{Path, PathBuf};

const SDK_KEY: &str = r"SOFTWARE\WOW6432Node\Razer Chroma SDK";
const OUR_VALUE: &str = "PolychromeEmulated";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SysDll {
    Missing,
    Ours,
    /// Someone else's (normally Razer's own signed DLL).
    Other,
}

#[derive(Clone, Debug)]
pub struct SystemStatus {
    pub dll64: SysDll,
    pub dll32: SysDll,
    /// The registry key exists (Razer's or ours).
    pub key: bool,
    pub backup: bool,
}

impl SystemStatus {
    pub fn installed(&self) -> bool {
        self.dll64 == SysDll::Ours && self.dll32 == SysDll::Ours
    }
    pub fn razer_present(&self) -> bool {
        self.dll64 == SysDll::Other || self.dll32 == SysDll::Other
    }
}

fn windir() -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
}

pub fn backup_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()))
        .join(r"Polychrome\razer-backup")
}

/// (system path, shipped source, backup path) for the 64- and 32-bit DLLs.
fn targets() -> [(PathBuf, PathBuf, PathBuf); 2] {
    let (s64, s32) = shipped();
    let b = backup_dir();
    [
        (
            windir().join(r"System32\RzChromaSDK64.dll"),
            s64,
            b.join("RzChromaSDK64.dll"),
        ),
        (
            windir().join(r"SysWOW64\RzChromaSDK.dll"),
            s32,
            b.join("RzChromaSDK.dll"),
        ),
    ]
}

fn dll_state(p: &Path) -> SysDll {
    if !p.exists() {
        SysDll::Missing
    } else if is_ours(p) {
        SysDll::Ours
    } else {
        SysDll::Other
    }
}

/// HKLM, or HKCU when POLYCHROME_SYS_TEST is set (tests run without admin;
/// WINDIR and ProgramData are pointed at a scratch folder too).
fn hklm() -> winreg::RegKey {
    if std::env::var_os("POLYCHROME_SYS_TEST").is_some() {
        return winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    }
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
}

fn key_is_ours() -> bool {
    hklm()
        .open_subkey(SDK_KEY)
        .map(|k| k.get_value::<u32, _>(OUR_VALUE).is_ok())
        .unwrap_or(false)
}

pub fn status() -> SystemStatus {
    let [(d64, _, b64), (d32, _, b32)] = targets();
    SystemStatus {
        dll64: dll_state(&d64),
        dll32: dll_state(&d32),
        key: hklm().open_subkey(SDK_KEY).is_ok(),
        backup: b64.exists() || b32.exists(),
    }
}

/// Move `p` out of the way. A DLL that a running game has loaded can't be
/// deleted or overwritten, but it can be renamed.
fn move_aside(p: &Path) -> Result<(), String> {
    let old = p.with_extension("dll.polychrome-old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(p, &old).map_err(|e| format!("Could not move {} aside: {e}", p.display()))?;
    let _ = std::fs::remove_file(&old); // fails harmlessly while still loaded
    Ok(())
}

fn replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        move_aside(dst)?;
    }
    std::fs::copy(src, dst)
        .map(|_| ())
        .map_err(|e| format!("Could not write {}: {e}", dst.display()))
}

/// Runs in the elevated child (`--system-chroma install`).
pub fn install() -> Result<String, String> {
    let mut done = Vec::new();
    for (dst, src, backup) in targets() {
        if !src.exists() {
            return Err(format!("The bridge DLL is missing: {}", src.display()));
        }
        if dll_state(&dst) == SysDll::Other && !backup.exists() {
            std::fs::create_dir_all(backup.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::copy(&dst, &backup)
                .map_err(|e| format!("Could not back up {}: {e}", dst.display()))?;
            done.push(format!("backed up {}", dst.display()));
        }
        replace_file(&src, &dst)?;
        done.push(format!("installed {}", dst.display()));
    }
    if hklm().open_subkey(SDK_KEY).is_err() {
        let (k, _) = hklm()
            .create_subkey(SDK_KEY)
            .map_err(|e| format!("registry: {e}"))?;
        let dir = bridge_dir()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .display()
            .to_string();
        let text = |n: &str, v: &str| k.set_value(n, &v.to_string());
        text("InstallPath", &dir)
            .and(text("InstallPath64", &dir))
            .and(text("DataPath", &dir))
            .and(text("ProductVersion", "4.1.0.0"))
            .and(k.set_value("MajorVersion", &4u32))
            .and(k.set_value("MinorVersion", &1u32))
            .and(k.set_value("RevisionNumber", &0u32))
            .and(k.set_value(OUR_VALUE, &1u32))
            .map_err(|e| format!("registry: {e}"))?;
        done.push(format!("created HKLM\\{SDK_KEY}"));
    }
    Ok(done.join("\n"))
}

/// Runs in the elevated child (`--system-chroma remove`).
pub fn remove() -> Result<String, String> {
    let mut done = Vec::new();
    for (dst, _, backup) in targets() {
        if dll_state(&dst) != SysDll::Ours {
            continue;
        }
        if backup.exists() {
            replace_file(&backup, &dst)?;
            let _ = std::fs::remove_file(&backup);
            done.push(format!("restored the original {}", dst.display()));
        } else {
            move_aside(&dst)?;
            done.push(format!("removed {}", dst.display()));
        }
    }
    if key_is_ours() {
        hklm()
            .delete_subkey_all(SDK_KEY)
            .map_err(|e| format!("registry: {e}"))?;
        done.push(format!("removed HKLM\\{SDK_KEY}"));
    }
    let _ = std::fs::remove_dir(backup_dir());
    let _ = std::fs::remove_dir(backup_dir().parent().unwrap());
    Ok(if done.is_empty() {
        "nothing to remove".into()
    } else {
        done.join("\n")
    })
}

// ---------------------------------------------------------------------------
// Other vendors' game lighting SDKs (same bridge DLL, other entry points)
// ---------------------------------------------------------------------------

/// Logitech's LED SDK library loads whatever DLL this registry value names.
const LOGI_KEYS_REAL: [&str; 2] = [
    r"SOFTWARE\Classes\CLSID\{a6519e67-7632-4375-afdf-caa889744403}\ServerBinary",
    r"SOFTWARE\Classes\WOW6432Node\CLSID\{a6519e67-7632-4375-afdf-caa889744403}\ServerBinary",
];

/// The real keys, or scratch copies under POLYCHROME_SYS_TEST (HKCUSoftwareClasses
/// is live too, so tests must not touch it).
fn logi_keys() -> [String; 2] {
    let test = std::env::var_os("POLYCHROME_SYS_TEST").is_some();
    LOGI_KEYS_REAL.map(|k| if test { format!(r"Software\PolychromeTest\{k}") } else { k.to_string() })
}
const LOGI_BACKUP: &str = "PolychromeOriginal";

#[derive(Clone, Debug, PartialEq)]
pub enum LogiState {
    Missing,
    Ours,
    /// Logitech's (G HUB / LGS) or another app's DLL.
    Other(String),
}

#[derive(Clone, Debug)]
pub struct WrapperStatus {
    pub lightfx64: SysDll,
    pub lightfx32: SysDll,
    pub logi64: LogiState,
    pub logi32: LogiState,
    /// The registry names Logitech's signed DLLs (G HUB stand-in), not our wrapper.
    pub logi_signed: bool,
    /// Signed copies exist, or G HUB is installed to copy them from.
    pub signed_available: bool,
}

impl WrapperStatus {
    pub fn installed(&self) -> bool {
        self.lightfx64 == SysDll::Ours
            && self.lightfx32 == SysDll::Ours
            && self.logi64 == LogiState::Ours
            && self.logi32 == LogiState::Ours
    }
    pub fn any_ours(&self) -> bool {
        self.lightfx64 == SysDll::Ours
            || self.lightfx32 == SysDll::Ours
            || self.logi64 == LogiState::Ours
            || self.logi32 == LogiState::Ours
    }
}

/// Stable copies the Logitech registry entry points at (not the app
/// folder, which is replaced on every update).
pub fn wrappers_dir() -> PathBuf {
    backup_dir().with_file_name("wrappers")
}

fn logi_dlls() -> [(PathBuf, PathBuf); 2] {
    let (s64, s32) = shipped();
    let d = wrappers_dir();
    [(d.join(r"x64\LogitechLed.dll"), s64), (d.join(r"x86\LogitechLed.dll"), s32)]
}

/// Logitech's own signed LED SDK DLLs, copied from a G HUB install. Games
/// that check the DLL's signature (and anti-cheat) accept these; they talk
/// to G HUB's agent port, where Polychrome's stand-in (`ghub`) answers.
pub fn logi_signed_dlls() -> [PathBuf; 2] {
    let d = wrappers_dir().join("logitech-signed");
    [d.join("sdk_legacy_led_x64.dll"), d.join("sdk_legacy_led_x86.dll")]
}

/// Where G HUB keeps them.
fn ghub_sdk_dlls() -> [PathBuf; 2] {
    let pf = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let d = pf.join(r"LGHUB\sdks");
    [d.join("sdk_legacy_led_x64.dll"), d.join("sdk_legacy_led_x86.dll")]
}

/// Copy G HUB's DLLs if it is installed. Returns whether copies exist now.
fn harvest_signed() -> bool {
    for (src, dst) in ghub_sdk_dlls().iter().zip(logi_signed_dlls()) {
        if src.exists() {
            let _ = std::fs::create_dir_all(dst.parent().unwrap());
            if let Err(e) = std::fs::copy(src, &dst) {
                log::warn!("copying {}: {e}", src.display());
            }
        }
    }
    logi_signed_dlls().iter().all(|p| p.exists())
}

/// The DLL the registry should name for each architecture: Logitech's signed
/// ones when we have them, else our wrapper.
fn logi_targets() -> [PathBuf; 2] {
    let [s64, s32] = logi_signed_dlls();
    if s64.exists() && s32.exists() {
        [s64, s32]
    } else {
        logi_dlls().map(|(d, _)| d)
    }
}

/// (system path, shipped source, backup path) for LightFX.dll.
fn lightfx_targets() -> [(PathBuf, PathBuf, PathBuf); 2] {
    let (s64, s32) = shipped();
    let b = backup_dir().with_file_name("sdk-backup");
    [
        (windir().join(r"System32\LightFX.dll"), s64, b.join("LightFX64.dll")),
        (windir().join(r"SysWOW64\LightFX.dll"), s32, b.join("LightFX32.dll")),
    ]
}

fn logi_value(key: &str) -> Option<String> {
    hklm().open_subkey(key).and_then(|k| k.get_value::<String, _>("")).ok()
}

fn logi_state(key: &str, ours: &[PathBuf]) -> LogiState {
    match logi_value(key).ok_or(()) {
        Err(_) => LogiState::Missing,
        Ok(v) if ours.iter().any(|o| Path::new(&v) == o) => LogiState::Ours,
        Ok(v) if v.is_empty() => LogiState::Missing,
        Ok(v) => LogiState::Other(v),
    }
}

pub fn wrapper_status() -> WrapperStatus {
    let [(l64, ..), (l32, ..)] = lightfx_targets();
    let [(d64, _), (d32, _)] = logi_dlls();
    let [s64, s32] = logi_signed_dlls();
    let names = |i: usize, p: &Path| logi_value(&logi_keys()[i]).is_some_and(|v| Path::new(&v) == p);
    WrapperStatus {
        lightfx64: dll_state(&l64),
        lightfx32: dll_state(&l32),
        logi64: logi_state(&logi_keys()[0], &[d64, s64.clone()]),
        logi32: logi_state(&logi_keys()[1], &[d32, s32.clone()]),
        logi_signed: names(0, &s64) && names(1, &s32),
        signed_available: (s64.exists() && s32.exists()) || ghub_sdk_dlls().iter().all(|p| p.exists()),
    }
}

/// Runs in the elevated child (`--system-chroma wrappers-install`).
pub fn install_wrappers() -> Result<String, String> {
    let mut done = Vec::new();
    for (dst, src, backup) in lightfx_targets() {
        if !src.exists() {
            return Err(format!("The bridge DLL is missing: {}", src.display()));
        }
        if dll_state(&dst) == SysDll::Other && !backup.exists() {
            std::fs::create_dir_all(backup.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::copy(&dst, &backup)
                .map_err(|e| format!("Could not back up {}: {e}", dst.display()))?;
            done.push(format!("backed up {}", dst.display()));
        }
        replace_file(&src, &dst)?;
        done.push(format!("installed {}", dst.display()));
    }
    if harvest_signed() {
        done.push("using Logitech's signed LED SDK DLLs (G HUB stand-in)".to_string());
    }
    for ((key, (wrapper, src)), dll) in logi_keys().iter().zip(logi_dlls()).zip(logi_targets()) {
        std::fs::create_dir_all(wrapper.parent().unwrap()).map_err(|e| e.to_string())?;
        replace_file(&src, &wrapper)?;
        let (k, _) = hklm().create_subkey(key).map_err(|e| format!("registry: {e}"))?;
        if let LogiState::Other(old) = logi_state(key, &[wrapper.clone(), dll.clone()]) {
            if k.get_value::<String, _>(LOGI_BACKUP).is_err() {
                k.set_value(LOGI_BACKUP, &old).map_err(|e| format!("registry: {e}"))?;
            }
        }
        k.set_value("", &dll.display().to_string())
            .map_err(|e| format!("registry: {e}"))?;
        done.push(format!("pointed HKLM\\{key} at {}", dll.display()));
    }
    Ok(done.join("\n"))
}

/// Runs in the elevated child (`--system-chroma wrappers-remove`).
pub fn remove_wrappers() -> Result<String, String> {
    let mut done = Vec::new();
    for (dst, _, backup) in lightfx_targets() {
        if dll_state(&dst) != SysDll::Ours {
            continue;
        }
        if backup.exists() {
            replace_file(&backup, &dst)?;
            let _ = std::fs::remove_file(&backup);
            done.push(format!("restored the original {}", dst.display()));
        } else {
            move_aside(&dst)?;
            done.push(format!("removed {}", dst.display()));
        }
    }
    for ((key, (dll, _)), signed) in logi_keys().iter().zip(logi_dlls()).zip(logi_signed_dlls()) {
        if logi_state(key, &[dll.clone(), signed]) == LogiState::Ours {
            let k = hklm()
                .open_subkey_with_flags(key, winreg::enums::KEY_ALL_ACCESS)
                .map_err(|e| format!("registry: {e}"))?;
            match k.get_value::<String, _>(LOGI_BACKUP) {
                // Not if that DLL is gone (G HUB uninstalled since).
                Ok(old) if Path::new(&old).exists() => {
                    k.set_value("", &old).map_err(|e| format!("registry: {e}"))?;
                    let _ = k.delete_value(LOGI_BACKUP);
                    done.push(format!("restored HKLM\\{key} to {old}"));
                }
                _ => {
                    drop(k);
                    hklm().delete_subkey(key).map_err(|e| format!("registry: {e}"))?;
                    done.push(format!("removed HKLM\\{key}"));
                }
            }
        }
        if dll.exists() {
            move_aside(&dll)?;
            let _ = std::fs::remove_dir(dll.parent().unwrap());
        }
    }
    let _ = std::fs::remove_dir(wrappers_dir());
    let _ = std::fs::remove_dir(backup_dir().with_file_name("sdk-backup"));
    let _ = std::fs::remove_dir(backup_dir().parent().unwrap());
    Ok(if done.is_empty() {
        "nothing to remove".into()
    } else {
        done.join("\n")
    })
}

/// Entry point of the elevated child: `Polychrome.exe --system-chroma <action> <result file>`.
pub fn cli(action: &str, out: Option<&str>) -> i32 {
    let r = match action {
        "install" => install(),
        "remove" => remove(),
        "wrappers-install" => install_wrappers(),
        "wrappers-remove" => remove_wrappers(),
        _ => Err(format!("unknown action {action}")),
    };
    let (code, msg) = match r {
        Ok(m) => (0, m),
        Err(e) => (1, e),
    };
    if let Some(p) = out {
        let _ = std::fs::write(p, &msg);
    }
    code
}

/// Run the action in an elevated copy of Polychrome (UAC prompt) and wait.
pub fn run_elevated(action: &str) -> Result<String, String> {
    elevate(&format!("--system-chroma {action}"))
}

/// Run Polychrome elevated with `args` plus a result file, and wait.
pub fn elevate(args: &str) -> Result<String, String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = std::env::temp_dir().join(format!("polychrome-sys-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let verb = wide("runas");
    let file = wide(&exe.display().to_string());
    let params = wide(&format!("{args} \"{}\"", out.display()));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err("Administrator permission was not given.".into());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        let msg = std::fs::read_to_string(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        if code == 0 {
            Ok(msg)
        } else if msg.is_empty() {
            Err(format!("failed (exit code {code})"))
        } else {
            Err(msg)
        }
    }
}
