//! Runs the copy of OpenRGB that ships in Polychrome's folder (`openrgb\`) as
//! a hidden SDK server, so RAM, graphics cards and the rest of OpenRGB's
//! devices show up without the user installing or starting anything.
//!
//! OpenRGB is GPL-2 and runs unmodified as its own process; Polychrome only
//! talks to it over the SDK protocol.
//!
//! Two ways to start it:
//! - as a normal child process (no admin): graphics cards and USB devices work,
//!   but RAM and other SMBus devices don't, because the PawnIO driver only
//!   accepts administrators;
//! - through a scheduled task with highest privileges ("RAM access"), set up
//!   once with a UAC prompt; after that it starts without prompting.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The task's name. `POLYCHROME_TASK_TEST` uses a separate, non-admin task so
/// the start/stop plumbing can be tested without a UAC prompt.
fn task() -> &'static str {
    if std::env::var_os("POLYCHROME_TASK_TEST").is_some() {
        r"Polychrome\OpenRGB-test"
    } else {
        r"Polychrome\OpenRGB"
    }
}
const RESTART_EVERY: Duration = Duration::from_secs(30);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Whether to turn off an OpenRGB detector: only when Polychrome drives
/// every USB id it covers (so a device Polychrome can't light properly is
/// never left without a driver). None for detectors not in the table.
///
/// Razer devices OpenRazer describes are driven by Polychrome and their
/// OpenRGB detectors are off, because OpenRGB's Razer support missed keyboard
/// zones and two programs can't share a Razer device's report buffer. See
/// docs/razer.md before changing this.
fn is_native_detector(name: &str) -> Option<bool> {
    let mut any = false;
    for (_, vid, pid) in crate::devices::openrgb_detectors().filter(|(n, ..)| *n == name) {
        if !crate::devices::drives_natively(vid, pid) {
            return Some(false);
        }
        any = true;
    }
    any.then_some(true)
}

/// The bundled OpenRGB.exe (or `POLYCHROME_OPENRGB_EXE` for testing).
pub fn bundled_exe() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("POLYCHROME_OPENRGB_EXE") {
        return Some(PathBuf::from(p));
    }
    let p = std::env::current_exe()
        .ok()?
        .parent()?
        .join("openrgb")
        .join("OpenRGB.exe");
    p.is_file().then_some(p)
}

/// OpenRGB's settings for our copy, kept apart from a standalone OpenRGB.
pub fn config_dir() -> PathBuf {
    crate::settings::data_dir().join("openrgb")
}

/// Is the PawnIO driver (needed for RAM) installed?
pub fn pawnio_installed() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Services\PawnIO")
        .is_ok()
}

/// Make sure OpenRGB's config turns off the detectors for our own devices.
pub fn prepare_config(dir: &Path) -> std::io::Result<()> {
    use serde_json::{Map, Value};
    std::fs::create_dir_all(dir)?;
    let file = dir.join("OpenRGB.json");
    let mut root: Value = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()));
    let obj = root.as_object_mut().unwrap();
    let det = obj
        .entry("Detectors")
        .or_insert_with(|| Value::Object(Map::new()));
    if !det.is_object() {
        *det = Value::Object(Map::new());
    }
    let list = det
        .as_object_mut()
        .unwrap()
        .entry("detectors")
        .or_insert_with(|| Value::Object(Map::new()));
    if !list.is_object() {
        *list = Value::Object(Map::new());
    }
    let list = list.as_object_mut().unwrap();
    let mut changed = false;
    let mut set = |list: &mut Map<String, Value>, name: &str, on: bool| {
        if list.get(name) != Some(&Value::Bool(on)) {
            list.insert(name.to_string(), Value::Bool(on));
            changed = true;
        }
    };
    let mut names: Vec<&str> = crate::devices::openrgb_detectors().map(|(n, ..)| n).collect();
    names.dedup();
    for n in names {
        if let Some(native) = is_native_detector(n) {
            set(list, n, !native);
        }
    }
    // Earlier versions turned off every "Razer …" detector, including ones
    // for models Polychrome doesn't know; switch those back on.
    let stale: Vec<String> = list
        .iter()
        .filter(|(k, v)| k.starts_with("Razer ") && **v == Value::Bool(false) && is_native_detector(k).is_none())
        .map(|(k, _)| k.clone())
        .collect();
    for n in stale {
        set(list, &n, true);
    }
    if changed || !file.exists() {
        std::fs::write(&file, serde_json::to_vec_pretty(&root)?)?;
    }
    Ok(())
}

fn args(port: u16, cfg: &Path) -> Vec<String> {
    vec![
        "--server".into(),
        "--server-host".into(),
        "127.0.0.1".into(),
        "--server-port".into(),
        port.to_string(),
        "--config".into(),
        cfg.display().to_string(),
    ]
}

fn quote(a: &str) -> String {
    if a.contains(' ') {
        format!("\"{a}\"")
    } else {
        a.to_string()
    }
}

pub(crate) fn schtasks(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

/// The admin task's definition, if it is installed.
pub(crate) fn task_xml_named(name: &str) -> Option<String> {
    let out = schtasks(&["/query", "/tn", name, "/xml"]).ok()?;
    if !out.status.success() {
        return None;
    }
    // schtasks prints the XML as UTF-16 when redirected on some systems.
    let b = &out.stdout;
    if b.len() >= 2 && b[1] == 0 {
        let w: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&w))
    } else {
        Some(String::from_utf8_lossy(b).into_owned())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TaskState {
    Missing,
    /// Installed for this OpenRGB copy and port.
    Ready,
    /// Installed, but for another folder or port.
    Stale,
}

pub fn task_state(port: u16) -> TaskState {
    let Some(xml) = task_xml_named(task()) else {
        return TaskState::Missing;
    };
    let ok = bundled_exe()
        .map(|exe| {
            let x = xml.to_ascii_lowercase();
            x.contains(&xml_escape(&exe.display().to_string()).to_ascii_lowercase())
                && x.contains(&format!("--server-port {port} "))
                && x.contains(&xml_escape(&config_dir().display().to_string()).to_ascii_lowercase())
        })
        .unwrap_or(false);
    if ok {
        TaskState::Ready
    } else {
        TaskState::Stale
    }
}

pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Elevated side: register the task. Arguments come from the unelevated
/// Polychrome so the paths are the user's, not an admin account's.
pub fn install_task(exe: &Path, port: u16, cfg: &Path) -> Result<String, String> {
    prepare_config(cfg).map_err(|e| format!("OpenRGB config: {e}"))?;
    let argline = args(port, cfg)
        .iter()
        .map(|a| quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    let dir = exe
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts the OpenRGB copy bundled with Polychrome with administrator rights, so it can reach RAM lighting. Run on demand by Polychrome.</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>{}</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{}</Command>
      <Arguments>{} </Arguments>
      <WorkingDirectory>{}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#,
        if std::env::var_os("POLYCHROME_TASK_TEST").is_some() {
            "LeastPrivilege"
        } else {
            "HighestAvailable"
        },
        xml_escape(&exe.display().to_string()),
        xml_escape(&argline),
        xml_escape(&dir)
    );
    let tmp = std::env::temp_dir().join(format!("polychrome-task-{}.xml", std::process::id()));
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    let tmp_s = tmp.display().to_string();
    let r = schtasks(&["/create", "/tn", task(), "/xml", &tmp_s, "/f"]);
    let _ = std::fs::remove_file(&tmp);
    match r {
        Ok(o) if o.status.success() => Ok("RAM access is set up.".into()),
        Ok(o) => Err(format!(
            "schtasks: {}{}",
            String::from_utf8_lossy(&o.stdout).trim(),
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(e.to_string()),
    }
}

pub fn remove_task() -> Result<String, String> {
    let _ = schtasks(&["/end", "/tn", task()]);
    match schtasks(&["/delete", "/tn", task(), "/f"]) {
        Ok(o) if o.status.success() => Ok("RAM access removed.".into()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// `Polychrome.exe --openrgb-task install <port> <config dir> <result file>`
/// or `--openrgb-task remove <result file>`.
pub fn cli(a: &[String]) -> i32 {
    let (r, out) = match a.first().map(String::as_str) {
        Some("install") => {
            let port = a.get(1).and_then(|p| p.parse().ok());
            let cfg = a.get(2).map(PathBuf::from);
            let r = match (bundled_exe(), port, cfg) {
                (Some(exe), Some(port), Some(cfg)) => install_task(&exe, port, &cfg),
                (None, ..) => Err("OpenRGB is not in Polychrome's folder.".into()),
                _ => Err("bad arguments".into()),
            };
            (r, a.get(3))
        }
        Some("remove") => (remove_task(), a.get(1)),
        _ => (Err("unknown action".into()), None),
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

/// Unelevated side: set up or remove the task through a UAC prompt.
pub fn setup_elevated(install: bool, port: u16) -> Result<String, String> {
    let args = if install {
        format!(
            "--openrgb-task install {port} \"{}\"",
            config_dir().display()
        )
    } else {
        "--openrgb-task remove".to_string()
    };
    crate::system_chroma::elevate(&args)
}

// ---------------------------------------------------------------------------
// The running copy

struct Host {
    child: Option<Child>,
    port: u16,
    job: isize,
    via_task: bool,
    last_start: Option<Instant>,
    note: String,
}

static HOST: Mutex<Host> = Mutex::new(Host {
    child: None,
    port: 0,
    job: 0,
    via_task: false,
    last_start: None,
    note: String::new(),
});

/// What the host last did, for the Settings tab.
pub fn note() -> String {
    HOST.lock().unwrap().note.clone()
}

/// Called by the engine while OpenRGB is wanted but not reachable: start our
/// copy (not more than once every 30 s, so a crashing copy isn't hammered).
/// Returns true when it just started a copy (connect again soon).
pub fn ensure(port: u16) -> bool {
    let mut h = HOST.lock().unwrap();
    if h.port != port && h.port != 0 {
        // The port setting changed: our copy listens on the old one.
        drop(h);
        stop();
        h = HOST.lock().unwrap();
    }
    if let Some(c) = h.child.as_mut() {
        match c.try_wait() {
            Ok(None) => return false, // still starting up
            Ok(Some(st)) => {
                log::warn!("bundled OpenRGB exited ({st})");
                h.note = format!("OpenRGB stopped ({st}); restarting");
                h.child = None;
            }
            Err(_) => h.child = None,
        }
    }
    if h.last_start
        .map(|t| t.elapsed() < RESTART_EVERY)
        .unwrap_or(false)
    {
        return false;
    }
    let Some(exe) = bundled_exe() else {
        h.note = String::new();
        return false;
    };
    h.port = port;
    h.last_start = Some(Instant::now());
    let cfg = config_dir();
    if let Err(e) = prepare_config(&cfg) {
        log::warn!("OpenRGB config: {e}");
    }
    let tstate = task_state(port);
    if tstate == TaskState::Ready {
        match schtasks(&["/run", "/tn", task()]) {
            Ok(o) if o.status.success() => {
                log::info!("started bundled OpenRGB with RAM access (task)");
                h.via_task = true;
                h.note = "Started with RAM access".into();
                return true;
            }
            Ok(o) => log::warn!(
                "OpenRGB task: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => log::warn!("OpenRGB task: {e}"),
        }
    }
    use std::os::windows::process::CommandExt;
    match Command::new(&exe)
        .args(args(port, &cfg))
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => {
            log::info!("started bundled OpenRGB (pid {}) on port {port}", c.id());
            if h.job == 0 {
                h.job = kill_on_close_job();
            }
            if h.job != 0 {
                use std::os::windows::io::AsRawHandle;
                unsafe {
                    windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(
                        h.job as _,
                        c.as_raw_handle() as _,
                    );
                }
            }
            h.note = if tstate == TaskState::Ready {
                "Started without RAM access (the task failed)".into()
            } else {
                "Started without RAM access".into()
            };
            h.child = Some(c);
            true
        }
        Err(e) => {
            log::warn!("could not start bundled OpenRGB: {e}");
            h.note = format!("Could not start OpenRGB: {e}");
            false
        }
    }
}

/// Stop our copy (when OpenRGB is turned off, and on exit).
pub fn stop() {
    let mut h = HOST.lock().unwrap();
    if let Some(mut c) = h.child.take() {
        let _ = c.kill();
        let _ = c.wait();
        log::info!("stopped bundled OpenRGB");
    }
    if h.via_task {
        let _ = schtasks(&["/end", "/tn", task()]);
        h.via_task = false;
        log::info!("stopped bundled OpenRGB (task)");
    }
    h.last_start = None;
    h.note.clear();
    h.port = 0;
}

/// A job object that kills our OpenRGB if Polychrome dies without stopping it.
pub(crate) fn kill_on_close_job() -> isize {
    use windows_sys::Win32::System::JobObjects::*;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        job as isize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_turns_off_native_detectors_and_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("polychrome-orgb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("OpenRGB.json"),
            r#"{"Detectors":{"detectors":{"Razer Future Mouse 9":false,"Razer Kraken V3":false,"Razer Cobra":true,"ENE DRAM":true}},"Server":{"default_port":6742}}"#,
        )
        .unwrap();
        prepare_config(&dir).unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("OpenRGB.json")).unwrap()).unwrap();
        let d = &v["Detectors"]["detectors"];
        // Models Polychrome drives itself: off.
        assert_eq!(d["Razer Huntsman Mini"], false);
        assert_eq!(d["ASUS Aura Motherboard"], false);
        assert_eq!(d["ASUS Aura Addressable"], false);
        assert_eq!(d["NZXT Kraken X2"], false);
        // Zone-lit models and Kraken headsets from OpenRazer's data: off,
        // even when an earlier version had them on.
        assert_eq!(d["Razer Cobra"], false);
        assert_eq!(d["Razer Kraken Ultimate"], false);
        // Razer models OpenRazer can't drive stay with OpenRGB, including
        // ones an earlier version turned off.
        assert_eq!(d["Razer Kraken V3"], true);
        assert_eq!(d["Razer Chroma Addressable RGB Controller"], true);
        assert_eq!(d["Razer Future Mouse 9"], true);
        // Everything else is left alone.
        assert_eq!(d["ENE DRAM"], true);
        assert_eq!(v["Server"]["default_port"], 6742);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
