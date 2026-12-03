//! Detect other RGB software that writes to the same devices.

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

const KNOWN: &[(&str, &str)] = &[
    ("rzsdkservice.exe", "Razer Chroma SDK service"),
    ("rzsdkserver.exe", "Razer Chroma SDK service"),
    ("razerappengine.exe", "Razer Synapse / Razer Chroma app"),
    ("razer synapse 3.exe", "Razer Synapse 3"),
    ("razer synapse service.exe", "Razer Synapse 3"),
    (
        "lightingservice.exe",
        "ASUS Armoury Crate lighting (LightingService)",
    ),
    ("nzxt cam.exe", "NZXT CAM"),
    ("signalrgb.exe", "SignalRGB"),
    ("icue.exe", "Corsair iCUE"),
    ("rgbfusion.exe", "Gigabyte RGB Fusion"),
    ("skydimo-core.exe", "Skydimo"),
];

pub fn process_names() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let n = e
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(e.szExeFile.len());
                out.push(String::from_utf16_lossy(&e.szExeFile[..n]).to_ascii_lowercase());
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

/// Friendly names of conflicting programs that are running.
pub fn conflicting() -> Vec<String> {
    let running = process_names();
    let mut found: Vec<String> = KNOWN
        .iter()
        .filter(|(exe, _)| running.iter().any(|r| r == exe))
        .map(|(_, name)| name.to_string())
        .collect();
    found.dedup();
    found
}

/// Full paths of running processes with this exe name (lower case).
pub fn process_paths(exe: &str) -> Vec<std::path::PathBuf> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                if String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case(exe) {
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.th32ProcessID);
                    if !h.is_null() {
                        let mut buf = [0u16; 1024];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                            out.push(String::from_utf16_lossy(&buf[..len as usize]).into());
                        }
                        CloseHandle(h);
                    }
                }
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

/// Is Fan Control (Rem0o) running? It sets the same fan controls.
pub fn fan_control_running() -> bool {
    process_names()
        .iter()
        .any(|p| p == "fancontrol.exe" || p == "fancontrol.service.exe")
}
