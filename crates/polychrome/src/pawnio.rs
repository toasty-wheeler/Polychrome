//! The PawnIO driver (https://pawnio.eu): a small signed kernel driver that
//! the bundled OpenRGB (RAM, SMBus) and the sensor helper (motherboard fans
//! and temperatures) use to reach the hardware.
//!
//! Polychrome ships PawnIO's official, signed installer unmodified in
//! `pawnio\PawnIO_setup.exe` (GPL-2.0, source at
//! https://github.com/namazso/PawnIO) and runs it from the elevated
//! "Set up RAM access" / "Set up full sensor access" step, so users don't
//! have to download it themselves.

use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Is the PawnIO driver installed?
pub fn installed() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Services\PawnIO")
        .is_ok()
}

/// The bundled installer, if this copy of Polychrome has one.
pub fn installer() -> Option<PathBuf> {
    let p = std::env::current_exe()
        .ok()?
        .parent()?
        .join("pawnio")
        .join("PawnIO_setup.exe");
    p.is_file().then_some(p)
}

/// Elevated side: install the driver if it is missing. Returns a sentence
/// for the result message ("" when it was already installed).
pub fn ensure() -> Result<&'static str, String> {
    if installed() {
        return Ok("");
    }
    let Some(exe) = installer() else {
        return Err("The PawnIO driver is not installed and its installer is not in Polychrome's folder. Get it from pawnio.eu.".into());
    };
    use std::os::windows::process::CommandExt;
    let status = Command::new(&exe)
        .args(["-install", "-silent"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Could not run the PawnIO installer: {e}"))?;
    // 3010: installed, a restart finishes it.
    match status.code() {
        Some(0) | Some(3010) if installed() => Ok("PawnIO driver installed. "),
        Some(3010) => Ok("PawnIO driver installed; restart Windows to finish. "),
        c => Err(format!(
            "The PawnIO installer failed (exit code {}). Try running pawnio\\PawnIO_setup.exe yourself.",
            c.map_or("none".into(), |c| c.to_string())
        )),
    }
}
