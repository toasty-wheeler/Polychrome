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

/// Entry point of the elevated child: `Polychrome.exe --system-chroma <action> <result file>`.
pub fn cli(action: &str, out: Option<&str>) -> i32 {
    let r = match action {
        "install" => install(),
        "remove" => remove(),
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
