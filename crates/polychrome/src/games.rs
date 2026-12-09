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

/// iCUE SDK 4 bridge (64-bit, 32-bit) shipped with the app.
pub fn shipped_icue4() -> (PathBuf, PathBuf) {
    let d = bridge_dir();
    (d.join("iCUESDK.x64_2019.dll"), d.join("iCUESDK_2019.dll"))
}

/// iCUE SDK 4 DLLs are named `iCUESDK...`, SDK 2/3 ones `CUESDK...`.
fn is_icue4(dll: &Path) -> bool {
    dll.file_name()
        .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("icuesdk"))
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
        let orig = orig_of(dll);
        if orig.exists() {
            std::fs::rename(&orig, dll).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    if !is_ours(dll) {
        return Err(format!(
            "{} is not Polychrome's bridge; leaving it alone.",
            dll.display()
        ));
    }
    std::fs::remove_file(dll).map_err(|e| e.to_string())?;
    // A game DLL Polychrome stood in for (iCUE) goes back.
    let orig = orig_of(dll);
    if orig.exists() {
        std::fs::rename(&orig, dll).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Suffix of the game's own DLL while Polychrome's stands in for it.
const ORIG: &str = "polychrome-orig";

fn orig_of(dll: &Path) -> PathBuf {
    let mut s = dll.as_os_str().to_owned();
    s.push(".");
    s.push(ORIG);
    PathBuf::from(s)
}

/// Corsair's SDK DLLs in a game's folder, up to three levels down (Unity keeps
/// plugins deeper): CUE SDK 2/3 (`CUESDK.x64_2019.dll`, `CUESDK_2017.dll`, ...)
/// and iCUE SDK 4 (`iCUESDK.x64_2019.dll`, ...).
pub fn find_cue_dlls(game_dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 {
                    walk(&p, depth + 1, out);
                }
                continue;
            }
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            if (n.starts_with("cuesdk") || n.starts_with("icuesdk")) && n.ends_with(".dll") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(game_dir, 0, &mut out);
    out.sort();
    out
}

/// Put Polychrome's bridge in place of each Corsair SDK DLL the game ships,
/// keeping the original beside it. Returns the replaced paths.
pub fn install_cue(game_exe: &Path) -> Result<Vec<PathBuf>, String> {
    let dir = game_exe.parent().ok_or("No folder")?;
    let found = find_cue_dlls(dir);
    if found.is_empty() {
        return Err(format!(
            "No Corsair CUESDK DLL in {} or its subfolders, so this game doesn't use iCUE lighting.",
            dir.display()
        ));
    }
    let (dll64, dll32) = shipped();
    let (v4_64, v4_32) = shipped_icue4();
    let mut done = Vec::new();
    for dll in found {
        let v4 = is_icue4(&dll);
        let src = match pe_machine(&dll) {
            Some(0x8664) if v4 => &v4_64,
            Some(0x014C) if v4 => &v4_32,
            Some(0x8664) => &dll64,
            Some(0x014C) => &dll32,
            _ => continue,
        };
        if !src.exists() {
            return Err(format!("The bridge DLL is missing: {}", src.display()));
        }
        if !is_ours(&dll) {
            let orig = orig_of(&dll);
            if !orig.exists() {
                std::fs::rename(&dll, &orig)
                    .map_err(|e| format!("Could not move {} aside (is the game running?): {e}", dll.display()))?;
            }
        }
        std::fs::copy(src, &dll).map_err(|e| format!("Could not copy to {}: {e}", dll.display()))?;
        done.push(dll);
    }
    if done.is_empty() {
        return Err("The Corsair DLLs there aren't Windows DLLs Polychrome understands.".into());
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cue_dlls_found() {
        let root = std::env::temp_dir().join(format!("polychrome-cue-{}", std::process::id()));
        let plugins = root.join(r"Game_Data\Plugins\x86_64");
        std::fs::create_dir_all(&plugins).unwrap();
        // A minimal PE header saying x64, standing in for Corsair's DLL.
        let mut pe = vec![0u8; 0x100];
        pe[0x3C] = 0x80;
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        let cue = plugins.join("CUESDK.x64_2019.dll");
        std::fs::write(&cue, &pe).unwrap();
        let v4 = plugins.join("iCUESDK.x64_2019.dll");
        std::fs::write(&v4, &pe).unwrap();
        std::fs::write(plugins.join("readme.txt"), b"").unwrap();
        assert_eq!(find_cue_dlls(&root), vec![cue.clone(), v4.clone()]);
        assert!(!is_icue4(&cue) && is_icue4(&v4));
        let _ = std::fs::remove_dir_all(&root);
    }
}
