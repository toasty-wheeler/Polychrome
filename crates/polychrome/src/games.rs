//! Installing the bridge DLL next to a game's exe, so the game's Chroma SDK
//! calls come to Polychrome instead of Razer's service.

use std::path::{Path, PathBuf};

pub const MARKER: &[u8] = b"PolychromeBridge-v1";

/// Folder holding the bridge DLLs shipped with Polychrome.
pub fn bridge_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    exe_dir.join("bridge")
}

/// (64-bit DLL, 32-bit DLL) shipped with the app.
pub fn shipped() -> (PathBuf, PathBuf) {
    let d = bridge_dir();
    (d.join("RzChromaSDK64.dll"), d.join("RzChromaSDK.dll"))
}

/// PE machine type of an exe: 0x8664 = x64, 0x014C = x86.
pub fn pe_machine(exe: &Path) -> Option<u16> {
    let b = std::fs::read(exe).ok()?;
    let pe = u32::from_le_bytes(b.get(0x3C..0x40)?.try_into().ok()?) as usize;
    if b.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes(b.get(pe + 4..pe + 6)?.try_into().ok()?))
}

pub fn is_ours(dll: &Path) -> bool {
    std::fs::read(dll)
        .map(|b| b.windows(MARKER.len()).any(|w| w == MARKER))
        .unwrap_or(false)
}

/// Copy the matching bridge DLL next to `game_exe`. Returns the installed path.
pub fn install(game_exe: &Path) -> Result<PathBuf, String> {
    let machine = pe_machine(game_exe).ok_or("That file is not a Windows program (.exe).")?;
    let (dll64, dll32) = shipped();
    let (src, name) = match machine {
        0x8664 => (dll64, "RzChromaSDK64.dll"),
        0x014C => (dll32, "RzChromaSDK.dll"),
        m => return Err(format!("Unsupported program type (machine {m:#06x}).")),
    };
    if !src.exists() {
        return Err(format!("The bridge DLL is missing: {}", src.display()));
    }
    let dir = game_exe.parent().ok_or("No folder")?;
    let dst = dir.join(name);
    if dst.exists() && !is_ours(&dst) {
        return Err(format!(
            "{} already contains a {name} that isn't Polychrome's (probably Razer's own). Remove or rename it first.",
            dir.display()
        ));
    }
    std::fs::copy(&src, &dst).map_err(|e| format!("Could not copy to {}: {e}", dst.display()))?;
    Ok(dst)
}

/// Delete an installed bridge DLL (only if it is ours).
pub fn uninstall(dll: &Path) -> Result<(), String> {
    if !dll.exists() {
        return Ok(());
    }
    if !is_ours(dll) {
        return Err(format!(
            "{} is not Polychrome's bridge; leaving it alone.",
            dll.display()
        ));
    }
    std::fs::remove_file(dll).map_err(|e| e.to_string())
}
