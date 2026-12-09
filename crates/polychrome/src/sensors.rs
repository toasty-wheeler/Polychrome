//! Temperatures, fan speeds and fan control, through the sensor helper
//! (`sensor-host\`, LibreHardwareMonitor, MPL-2.0) that ships in Polychrome's
//! `sensors\` folder.
//!
//! The helper runs as its own process and talks newline-delimited JSON on
//! 127.0.0.1. Without admin rights it only sees graphics cards; motherboard
//! fans, CPU temperatures and drives need admin, so (like the bundled OpenRGB)
//! it can be started through a scheduled task with highest privileges, set up
//! once with a UAC prompt.
//!
//! Safety: the helper only touches a fan control while Polychrome keeps
//! sending a speed for it. Anything else (no curve, no temperature, Polychrome
//! gone, fan control switched off) hands the fan back to the BIOS. USB coolers
//! are never commanded; the Kraken's status is read by its lighting driver.

use crate::fans::Evaluator;
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PORT: u16 = 54240;
const RESTART_EVERY: Duration = Duration::from_secs(30);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn task() -> &'static str {
    r"Polychrome\Sensors"
}

pub fn port() -> u16 {
    std::env::var("POLYCHROME_SENSOR_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(PORT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Temp,
    Fan,
    Control,
    /// CPU / GPU load, %.
    Load,
    /// CPU / GPU power, W.
    Power,
    /// CPU / GPU clock, MHz.
    Clock,
}

#[derive(Clone, Debug)]
pub struct Sensor {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub value: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Hw {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub parent: Option<String>,
    pub sensors: Vec<Sensor>,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    /// Connected to the helper (or showing demo readings).
    pub live: bool,
    pub admin: bool,
    pub hw: Vec<Hw>,
    pub note: String,
    /// Fan Control is running, so Polychrome leaves the fans alone.
    pub fan_control: bool,
    /// Speeds being sent, by control id.
    pub speeds: BTreeMap<String, f32>,
    /// Each curve's current output.
    pub curves: BTreeMap<String, f32>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn state() -> State {
    let mut s = STATE.lock().unwrap().clone().unwrap_or_default();
    if let Some(k) = kraken_hw() {
        s.hw.push(k);
    }
    s
}

fn update(f: impl FnOnce(&mut State)) {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(State::default));
}

// ---------------------------------------------------------------------------
// Kraken status (read by the lighting driver; nothing is sent for it)

static KRAKEN: Mutex<Option<(Instant, f32, u16, u16)>> = Mutex::new(None);

/// Liquid temperature, fan and pump RPM from the Kraken's status report.
pub fn kraken_status(liquid: f32, fan: u16, pump: u16) {
    if let Some(h) = kraken_hw_from(liquid, fan, pump) {
        crate::readings::record_hw(&[h]);
    }
    *KRAKEN.lock().unwrap() = Some((Instant::now(), liquid, fan, pump));
}

fn kraken_hw() -> Option<Hw> {
    let (t, liquid, fan, pump) = (*KRAKEN.lock().unwrap())?;
    if t.elapsed() > Duration::from_secs(15) {
        return None;
    }
    kraken_hw_from(liquid, fan, pump)
}

/// Whether the Kraken has reported its fan connector spinning since start.
/// Radiator fans are often plugged into the motherboard instead; the Kraken
/// then reports 0 RPM, which would read as stopped fans.
static KRAKEN_FANS_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn kraken_hw_from(liquid: f32, fan: u16, pump: u16) -> Option<Hw> {
    use std::sync::atomic::Ordering;
    if fan > 0 {
        KRAKEN_FANS_SEEN.store(true, Ordering::Relaxed);
    }
    Some(kraken_hw_with(liquid, fan, pump, KRAKEN_FANS_SEEN.load(Ordering::Relaxed)))
}

fn kraken_hw_with(liquid: f32, fan: u16, pump: u16, fans_on_kraken: bool) -> Hw {
    let s = |id: &str, name: &str, kind, v: f32| Sensor { id: format!("nzxt:170E/{id}"), name: name.into(), kind, value: Some(v) };
    let mut sensors = vec![s("temperature/0", "Liquid", Kind::Temp, liquid), s("fan/0", "Pump", Kind::Fan, pump as f32)];
    if fans_on_kraken {
        sensors.push(s("fan/1", "Radiator fans", Kind::Fan, fan as f32));
    }
    Hw {
        id: "nzxt:170E".into(),
        name: "NZXT Kraken X".into(),
        kind: "Cooler".into(),
        parent: None,
        sensors,
    }
}

#[cfg(test)]
mod kraken_tests {
    use super::*;

    #[test]
    fn radiator_fans_only_when_on_the_kraken() {
        let ids = |h: Hw| h.sensors.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert!(!ids(kraken_hw_with(39.5, 0, 1959, false)).iter().any(|i| i.ends_with("fan/1")));
        assert!(ids(kraken_hw_with(39.5, 1200, 1959, true)).iter().any(|i| i.ends_with("fan/1")));
    }
}

// ---------------------------------------------------------------------------
// Grouping for the device grid

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Motherboard,
    Cpu,
    Gpu,
    Storage,
    Memory,
    Cooler,
    Other,
}

#[derive(Clone, Debug)]
pub struct Fan {
    /// The control id when it can be set, else the RPM sensor id.
    pub id: String,
    pub control: Option<String>,
    /// The RPM sensor, if any.
    pub rpm_id: Option<String>,
    pub name: String,
    pub rpm: Option<f32>,
    pub pct: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub kind: GroupKind,
    pub temps: Vec<Sensor>,
    pub fans: Vec<Fan>,
}

/// A plausible temperature (sensors report 0, -62, 127 or 255 when unused).
pub fn valid_temp(v: Option<f32>) -> Option<f32> {
    v.filter(|t| *t > 1.0 && *t < 125.0)
}

fn group_kind(t: &str) -> GroupKind {
    match t {
        "Motherboard" | "SuperIO" | "EmbeddedController" => GroupKind::Motherboard,
        "Cpu" => GroupKind::Cpu,
        t if t.starts_with("Gpu") => GroupKind::Gpu,
        "Storage" => GroupKind::Storage,
        "Memory" => GroupKind::Memory,
        "Cooler" => GroupKind::Cooler,
        _ => GroupKind::Other,
    }
}

/// Hardware merged under its top parent (a motherboard and its SuperIO chip
/// are one group), with fans paired to their controls.
pub fn groups(hw: &[Hw]) -> Vec<Group> {
    let top = |start: &str| {
        let mut id: String = start.to_string();
        for _ in 0..8 {
            match hw.iter().find(|h| h.id == id).and_then(|h| h.parent.clone()) {
                Some(p) => id = p,
                None => break,
            }
        }
        id
    };
    let mut out: Vec<Group> = Vec::new();
    for h in hw {
        let root = top(&h.id);
        let gi = match out.iter().position(|g| g.id == root) {
            Some(i) => i,
            None => {
                let r = hw.iter().find(|x| x.id == root).unwrap_or(h);
                out.push(Group { id: root.clone(), name: r.name.clone(), kind: group_kind(&r.kind), temps: Vec::new(), fans: Vec::new() });
                out.len() - 1
            }
        };
        let g = &mut out[gi];
        for s in &h.sensors {
            if s.kind == Kind::Temp && valid_temp(s.value).is_some() {
                g.temps.push(s.clone());
            }
        }
        let rpm_of = |idx: &str| {
            let id = format!("{}/fan/{idx}", h.id);
            h.sensors.iter().find(|s| s.kind == Kind::Fan && s.id == id)
        };
        let mut paired = Vec::new();
        for s in h.sensors.iter().filter(|s| s.kind == Kind::Control) {
            let idx = s.id.rsplit('/').next().unwrap_or("");
            let rpm = rpm_of(idx);
            if let Some(r) = rpm {
                paired.push(r.id.clone());
            }
            g.fans.push(Fan {
                id: s.id.clone(),
                control: (!s.id.starts_with("/usbhid/")).then(|| s.id.clone()),
                rpm_id: rpm.map(|r| r.id.clone()),
                name: rpm.map(|r| r.name.clone()).unwrap_or_else(|| s.name.clone()),
                rpm: rpm.and_then(|r| r.value),
                pct: s.value,
            });
        }
        for s in h.sensors.iter().filter(|s| s.kind == Kind::Fan && !paired.contains(&s.id)) {
            if s.value.is_some() {
                g.fans.push(Fan { id: s.id.clone(), control: None, rpm_id: Some(s.id.clone()), name: s.name.clone(), rpm: s.value, pct: None });
            }
        }
    }
    out.retain(|g| !g.temps.is_empty() || !g.fans.is_empty());
    out
}

/// What number displays show (DeepCool digital coolers and cases): the
/// CPU's and the main graphics card's readings, from the sensor helper.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PcStats {
    pub cpu_temp: Option<f32>,
    /// %.
    pub cpu_usage: Option<f32>,
    /// W.
    pub cpu_power: Option<f32>,
    /// MHz, the average of the cores.
    pub cpu_clock: Option<f32>,
    /// RPM.
    pub cpu_fan: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub gpu_usage: Option<f32>,
    pub gpu_power: Option<f32>,
    pub gpu_clock: Option<f32>,
}

pub fn pc_stats() -> PcStats {
    stats_of(&state().hw)
}

pub fn stats_of(hw: &[Hw]) -> PcStats {
    let cpu: Vec<&Hw> = hw.iter().filter(|h| h.kind == "Cpu").collect();
    // A discrete card before the processor's built-in graphics.
    let mut gpu: Vec<&Hw> = hw.iter().filter(|h| h.kind.starts_with("Gpu")).collect();
    gpu.sort_by_key(|h| h.kind == "GpuIntel");
    let find = |hs: &[&Hw], kind: Kind, names: &[&str]| -> Option<f32> {
        for n in names {
            for h in hs {
                let v = h
                    .sensors
                    .iter()
                    .filter(|s| s.kind == kind && s.name.to_lowercase().contains(n))
                    .find_map(|s| s.value.filter(|v| v.is_finite()));
                if v.is_some() {
                    return v;
                }
            }
        }
        None
    };
    let cores: Vec<f32> = cpu
        .iter()
        .flat_map(|h| &h.sensors)
        .filter(|s| s.kind == Kind::Clock && s.name.to_lowercase().starts_with("core #"))
        .filter_map(|s| s.value.filter(|v| *v > 0.0))
        .collect();
    let boards: Vec<&Hw> = hw.iter().filter(|h| matches!(h.kind.as_str(), "Motherboard" | "SuperIO" | "EmbeddedController")).collect();
    PcStats {
        cpu_temp: find(&cpu, Kind::Temp, &["package", "tctl", "tdie", "core max", "core average"])
            .filter(|v| valid_temp(Some(*v)).is_some()),
        cpu_usage: find(&cpu, Kind::Load, &["cpu total", "total"]),
        cpu_power: find(&cpu, Kind::Power, &["package", "cpu cores"]),
        cpu_clock: (!cores.is_empty()).then(|| cores.iter().sum::<f32>() / cores.len() as f32),
        cpu_fan: find(&boards, Kind::Fan, &["cpu"]).or_else(|| find(&boards, Kind::Fan, &["fan #1", "fan 1"])),
        gpu_temp: find(&gpu, Kind::Temp, &["gpu core", "core", "hot spot"]).filter(|v| valid_temp(Some(*v)).is_some()),
        gpu_usage: find(&gpu, Kind::Load, &["gpu core", "core", "d3d 3d"]),
        gpu_power: find(&gpu, Kind::Power, &["gpu package", "package", "gpu power", "total", "core"]),
        gpu_clock: find(&gpu, Kind::Clock, &["gpu core", "core"]),
    }
}

/// The temperature the Temperature effect follows by default: the CPU package
/// (or its hottest core), else the first temperature there is.
pub fn default_temp(hw: &[Hw]) -> Option<String> {
    let gs = groups(hw);
    let cpu = gs.iter().filter(|g| g.kind == GroupKind::Cpu).flat_map(|g| &g.temps);
    for want in ["package", "core max", "core average", "tctl", "tdie"] {
        if let Some(s) = cpu.clone().find(|s| s.name.to_lowercase().contains(want)) {
            return Some(s.id.clone());
        }
    }
    cpu.clone().next().or_else(|| gs.iter().flat_map(|g| &g.temps).next()).map(|s| s.id.clone())
}

/// Every temperature, as (id, "Hardware · Sensor", value), for pickers.
pub fn temp_choices(hw: &[Hw]) -> Vec<(String, String, Option<f32>)> {
    groups(hw)
        .iter()
        .flat_map(|g| g.temps.iter().map(move |s| (s.id.clone(), format!("{} · {}", g.name, s.name), valid_temp(s.value))))
        .collect()
}

/// Temperature of a sensor id, if plausible.
pub fn temp_of(hw: &[Hw], id: &str) -> Option<f32> {
    hw.iter()
        .flat_map(|h| &h.sensors)
        .find(|s| s.id == id)
        .and_then(|s| valid_temp(s.value))
}

// ---------------------------------------------------------------------------
// Parsing the helper's snapshots

/// One log line describing what the helper sees (logged when it changes).
fn hw_summary(admin: bool, hw: &[Hw]) -> String {
    let n = |h: &Hw, k: Kind| h.sensors.iter().filter(|s| s.kind == k).count();
    let parts: Vec<String> = hw
        .iter()
        .map(|h| {
            let temps: Vec<&str> = h.sensors.iter().filter(|s| s.kind == Kind::Temp).map(|s| s.name.as_str()).collect();
            format!("{} ({}): {} fans, {} controls, temps [{}]", h.name, h.id, n(h, Kind::Fan), n(h, Kind::Control), temps.join(", "))
        })
        .collect();
    format!("{} access; {}", if admin { "full" } else { "limited" }, parts.join("; "))
}

pub fn parse(line: &str) -> Option<(bool, Vec<Hw>)> {
    use serde_json::Value;
    let v: Value = serde_json::from_str(line).ok()?;
    let admin = v.get("admin").and_then(Value::as_bool).unwrap_or(false);
    let s = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let hw = v
        .get("hw")?
        .as_array()?
        .iter()
        .map(|h| Hw {
            id: s(h, "id"),
            name: s(h, "name"),
            kind: s(h, "type"),
            parent: h.get("parent").and_then(Value::as_str).map(str::to_string),
            sensors: h
                .get("sensors")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|x| {
                    Some(Sensor {
                        id: s(x, "id"),
                        name: s(x, "name"),
                        kind: match x.get("type")?.as_str()? {
                            "Temperature" => Kind::Temp,
                            "Fan" => Kind::Fan,
                            "Control" => Kind::Control,
                            "Load" => Kind::Load,
                            "Power" => Kind::Power,
                            "Clock" => Kind::Clock,
                            _ => return None,
                        },
                        value: x.get("value").and_then(Value::as_f64).map(|f| f as f32),
                    })
                })
                .filter(|x: &Sensor| x.kind != Kind::Temp || is_reading(&x.name))
                .collect(),
        })
        .collect();
    Some((admin, hw))
}

/// Whether a temperature sensor is a measurement, not a derived value or a
/// fixed threshold (CPU "Distance to TjMax", drive "Warning/Critical
/// Temperature", DIMM "Temperature Sensor Resolution").
pub fn is_reading(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    !["tjmax", "warning", "critical", "limit", "threshold", "resolution"].iter().any(|k| n.contains(k))
}

// ---------------------------------------------------------------------------
// The helper process

/// The helper exe: `sensors\PolychromeSensors.exe` next to Polychrome, or the
/// development build in `target\sensor-host`.
pub fn helper_exe() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("POLYCHROME_SENSORS_EXE") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("sensors").join("PolychromeSensors.exe"),
        dir.parent()?.join("sensor-host").join("PolychromeSensors.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TaskState {
    Missing,
    Ready,
    Stale,
}

/// Whether a task definition runs `exe --port <port>`. Task Scheduler trims
/// the arguments when it stores them, so compare the trimmed text.
fn task_matches(xml: &str, exe: &str, port: u16) -> bool {
    let x = xml.to_ascii_lowercase();
    let tag = |name: &str| -> Option<String> {
        let open = format!("<{name}>");
        let start = x.find(&open)? + open.len();
        let end = x[start..].find(&format!("</{name}>"))? + start;
        Some(x[start..end].trim().to_string())
    };
    let cmd = crate::openrgb_host::xml_escape(exe).to_ascii_lowercase();
    tag("command").is_some_and(|c| c.trim_matches('"') == cmd)
        && tag("arguments").is_some_and(|a| a.split_whitespace().collect::<Vec<_>>() == ["--port", &port.to_string()])
}

pub fn task_state() -> TaskState {
    let Some(xml) = crate::openrgb_host::task_xml_named(task()) else {
        return TaskState::Missing;
    };
    let ok = helper_exe()
        .map(|exe| task_matches(&xml, &exe.display().to_string(), port()))
        .unwrap_or(false);
    if ok {
        TaskState::Ready
    } else {
        TaskState::Stale
    }
}

fn install_task(exe: &Path, port: u16) -> Result<String, String> {
    use crate::openrgb_host::{schtasks, xml_escape};
    let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts Polychrome's sensor helper with administrator rights, so it can read motherboard fans, CPU and drive temperatures and set fan speeds. Run on demand by Polychrome.</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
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
      <Arguments>--port {port} </Arguments>
      <WorkingDirectory>{}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#,
        xml_escape(&exe.display().to_string()),
        xml_escape(&dir)
    );
    let tmp = std::env::temp_dir().join(format!("polychrome-sensors-task-{}.xml", std::process::id()));
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    let tmp_s = tmp.display().to_string();
    let r = schtasks(&["/create", "/tn", task(), "/xml", &tmp_s, "/f"]);
    let _ = std::fs::remove_file(&tmp);
    match r {
        Ok(o) if o.status.success() => Ok("Full sensor access is set up.".into()),
        Ok(o) => Err(format!(
            "schtasks: {}{}",
            String::from_utf8_lossy(&o.stdout).trim(),
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(e.to_string()),
    }
}

fn remove_task() -> Result<String, String> {
    use crate::openrgb_host::schtasks;
    let _ = schtasks(&["/end", "/tn", task()]);
    match schtasks(&["/delete", "/tn", task(), "/f"]) {
        Ok(o) if o.status.success() => Ok("Full sensor access removed.".into()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// `Polychrome.exe --sensors-task install <port> <result file>` or
/// `--sensors-task remove <result file>` (elevated).
pub fn cli(a: &[String]) -> i32 {
    let (r, out) = match a.first().map(String::as_str) {
        Some("install") => {
            let r = match (helper_exe(), a.get(1).and_then(|p| p.parse().ok())) {
                (Some(exe), Some(port)) => {
                    // Without PawnIO the helper still reads GPUs and drives, so set up anyway.
                    let pre = crate::pawnio::ensure().map(str::to_string).unwrap_or_else(|e| format!("{e} "));
                    install_task(&exe, port).map(|m| format!("{pre}{m}"))
                }
                (None, _) => Err("The sensor helper is not in Polychrome's folder.".into()),
                _ => Err("bad arguments".into()),
            };
            (r, a.get(2))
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

/// Set up (or remove) full sensor access through a UAC prompt, then restart
/// the helper so it picks it up.
pub fn setup_elevated(install: bool) -> Result<String, String> {
    let args = if install {
        format!("--sensors-task install {}", port())
    } else {
        "--sensors-task remove".to_string()
    };
    let r = crate::system_chroma::elevate(&args);
    stop();
    r
}

struct Host {
    child: Option<Child>,
    job: isize,
    via_task: bool,
    last_start: Option<Instant>,
}

static HOST: Mutex<Host> = Mutex::new(Host { child: None, job: 0, via_task: false, last_start: None });

/// Start the helper if it isn't reachable (at most every 30 s).
fn ensure() -> String {
    let mut h = HOST.lock().unwrap();
    if let Some(c) = h.child.as_mut() {
        match c.try_wait() {
            Ok(None) => return "Starting the sensor helper...".into(),
            _ => h.child = None,
        }
    }
    if h.last_start.is_some_and(|t| t.elapsed() < RESTART_EVERY) {
        return "Waiting for the sensor helper...".into();
    }
    let Some(exe) = helper_exe() else {
        return "The sensor helper is missing (sensors\\PolychromeSensors.exe).".into();
    };
    h.last_start = Some(Instant::now());
    if task_state() == TaskState::Ready {
        if let Ok(o) = crate::openrgb_host::schtasks(&["/run", "/tn", task()]) {
            if o.status.success() {
                log::info!("started the sensor helper with full access (task)");
                h.via_task = true;
                return "Starting the sensor helper...".into();
            }
        }
    }
    use std::os::windows::process::CommandExt;
    match Command::new(&exe)
        .args(["--port", &port().to_string()])
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => {
            log::info!("started the sensor helper (pid {}, limited access)", c.id());
            if h.job == 0 {
                h.job = crate::openrgb_host::kill_on_close_job();
            }
            if h.job != 0 {
                use std::os::windows::io::AsRawHandle;
                unsafe {
                    windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(h.job as _, c.as_raw_handle() as _);
                }
            }
            h.child = Some(c);
            "Starting the sensor helper...".into()
        }
        Err(e) => format!("Could not start the sensor helper: {e}"),
    }
}

/// Stop the helper (on exit, and after setting up access).
pub fn stop() {
    crate::ohm::stop();
    let mut h = HOST.lock().unwrap();
    if let Some(mut c) = h.child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if h.via_task {
        let _ = crate::openrgb_host::schtasks(&["/end", "/tn", task()]);
        h.via_task = false;
    }
    h.last_start = None;
}

// ---------------------------------------------------------------------------
// The client thread

pub fn start(settings: Arc<Mutex<Settings>>, demo: bool) {
    std::thread::Builder::new()
        .name("sensors".into())
        .spawn(move || {
            if demo {
                demo_loop(settings)
            } else {
                run(settings)
            }
        })
        .ok();
}

/// Work out the speeds to send and publish them with the readings.
fn plan(settings: &Arc<Mutex<Settings>>, ev: &mut Evaluator, hw: &[Hw], fan_control: bool) -> BTreeMap<String, f32> {
    let fs = settings.lock().unwrap().fans.clone();
    let temp = |id: &str| temp_of(hw, id).or_else(|| kraken_hw().and_then(|k| temp_of(&[k], id)));
    let curves: BTreeMap<String, f32> = fs
        .curves
        .iter()
        .filter_map(|c| Some((c.name.clone(), ev.speed(&fs.curves, &c.name, &temp)?)))
        .collect();
    let controls: Vec<&str> = hw
        .iter()
        .flat_map(|h| &h.sensors)
        .filter(|s| s.kind == Kind::Control && !s.id.starts_with("/usbhid/"))
        .map(|s| s.id.as_str())
        .collect();
    let speeds: BTreeMap<String, f32> = if fs.control && !fan_control {
        fs.links
            .iter()
            .filter(|(id, _)| controls.contains(&id.as_str()))
            .filter_map(|(id, c)| Some((id.clone(), *curves.get(c)?)))
            .collect()
    } else {
        BTreeMap::new()
    };
    update(|s| {
        s.curves = curves;
        s.speeds = speeds.clone();
        s.fan_control = fan_control;
    });
    speeds
}

fn run(settings: Arc<Mutex<Settings>>) {
    let mut ev = Evaluator::default();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port()));
    let mut fc_checked: Option<Instant> = None;
    let mut fan_control = false;
    let mut down_since: Option<Instant> = None;
    // The helper takes a while to start; only fall back early once it has worked.
    let mut seen_helper = false;
    loop {
        let conn = TcpStream::connect_timeout(&addr, Duration::from_millis(500));
        let Ok(stream) = conn else {
            let note = ensure();
            // Fallback once the helper has been gone a while: a running
            // OpenHardwareMonitor / LibreHardwareMonitor, read-only.
            let down = *down_since.get_or_insert_with(Instant::now);
            let grace = Duration::from_secs(if seen_helper { 15 } else { 60 });
            let fb = if down.elapsed() >= grace { crate::ohm::poll() } else { None };
            match fb {
                Some((src, hw)) => {
                    crate::readings::record_hw(&hw);
                    let why = if note.is_empty() { String::new() } else { format!(" ({note})") };
                    update(|s| {
                        s.live = true;
                        s.admin = true;
                        s.hw = hw;
                        s.speeds.clear();
                        s.note = format!("Polychrome's sensor helper isn't answering{why}. Showing readings from {src} instead; fan control is paused until the helper is back.");
                    });
                }
                None => update(|s| {
                    s.live = false;
                    s.note = note;
                }),
            }
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        down_since = None;
        seen_helper = true;
        crate::ohm::stop();
        let _ = stream.set_read_timeout(Some(Duration::from_millis(2500)));
        let _ = stream.set_nodelay(true);
        let mut w = match stream.try_clone() {
            Ok(w) => w,
            Err(_) => continue,
        };
        let mut r = BufReader::new(stream);
        let mut line = String::new();
        let mut hw: Vec<Hw> = Vec::new();
        let mut last_summary = String::new();
        loop {
            line.clear();
            match r.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if let Some((admin, h)) = parse(&line) {
                        let summary = hw_summary(admin, &h);
                        if summary != last_summary {
                            log::info!("sensors: {summary}");
                            last_summary = summary;
                        }
                        // Also catches a Fan Control import made later.
                        let ids: Vec<String> = h.iter().map(|x| x.id.clone()).collect();
                        let mut st = settings.lock().unwrap();
                        if st.fans.fix_ids(&ids) {
                            log::info!("sensors: updated fan and curve ids to the helper's naming");
                            st.save();
                        }
                        drop(st);
                        hw = h;
                        let note = if admin {
                            String::new()
                        } else {
                            "Limited access: motherboard fans, CPU and drives need full sensor access.".into()
                        };
                        crate::readings::record_hw(&hw);
                        update(|s| {
                            s.live = true;
                            s.admin = admin;
                            s.hw = hw.clone();
                            s.note = note;
                        });
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
            if fc_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                fan_control = crate::procs::fan_control_running();
                fc_checked = Some(Instant::now());
            }
            let speeds = plan(&settings, &mut ev, &hw, fan_control);
            let msg = serde_json::json!({ "set": speeds }).to_string() + "\n";
            if w.write_all(msg.as_bytes()).is_err() {
                break;
            }
        }
        update(|s| s.live = false);
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Readings for screenshots and UI tests: a board with a SuperIO chip, a CPU,
/// a graphics card and two drives. Nothing is sent anywhere.
pub fn demo_hw(t: f32) -> Vec<Hw> {
    let w = |a: f32, b: f32| a + b * (t * 0.3).sin();
    let s = |id: String, name: &str, kind, v: f32| Sensor { id, name: name.into(), kind, value: Some(v) };
    let lpc = "/lpc/nct6798d";
    let mut sio = Hw { id: lpc.into(), name: "Nuvoton NCT6798D".into(), kind: "SuperIO".into(), parent: Some("/motherboard".into()), sensors: Vec::new() };
    for (i, (n, v)) in [("CPU Core", 44.0), ("System", 33.0), ("VRM MOS", 48.5), ("PCH", 52.0), ("CPU Socket", 39.0)].iter().enumerate() {
        sio.sensors.push(s(format!("{lpc}/temperature/{i}"), n, Kind::Temp, w(*v, 1.5)));
    }
    let rpm = [1180.0, 0.0, 920.0, 910.0, 1430.0];
    for i in 0..5 {
        let name = format!("Fan #{}", i + 1);
        sio.sensors.push(s(format!("{lpc}/fan/{i}"), &name, Kind::Fan, w(rpm[i], 20.0)));
        sio.sensors.push(s(format!("{lpc}/control/{i}"), &name, Kind::Control, 45.0 + i as f32 * 5.0));
    }
    let gpu = "/gpu-nvidia/0";
    let mut hw = vec![
        Hw { id: "/motherboard".into(), name: "ASUS ROG STRIX Z590-E GAMING WIFI".into(), kind: "Motherboard".into(), parent: None, sensors: Vec::new() },
        sio,
        Hw {
            id: "/intelcpu/0".into(),
            name: "Intel Core i9-11900K".into(),
            kind: "Cpu".into(),
            parent: None,
            sensors: vec![
                s("/intelcpu/0/temperature/0".into(), "CPU Package", Kind::Temp, w(46.0, 4.0)),
                s("/intelcpu/0/temperature/1".into(), "Core Max", Kind::Temp, w(49.0, 5.0)),
                s("/intelcpu/0/temperature/2".into(), "Core Average", Kind::Temp, w(41.0, 3.0)),
            ],
        },
        Hw {
            id: gpu.into(),
            name: "NVIDIA GeForce RTX 3070 Ti".into(),
            kind: "GpuNvidia".into(),
            parent: None,
            sensors: vec![
                s(format!("{gpu}/temperature/0"), "GPU Core", Kind::Temp, w(51.0, 2.0)),
                s(format!("{gpu}/temperature/2"), "GPU Hot Spot", Kind::Temp, w(59.8, 2.0)),
                s(format!("{gpu}/temperature/3"), "GPU Memory Junction", Kind::Temp, w(56.0, 1.0)),
                s(format!("{gpu}/fan/1"), "GPU Fan 1", Kind::Fan, 0.0),
                s(format!("{gpu}/fan/2"), "GPU Fan 2", Kind::Fan, 0.0),
                s(format!("{gpu}/control/1"), "GPU Fan 1", Kind::Control, 0.0),
                s(format!("{gpu}/control/2"), "GPU Fan 2", Kind::Control, 0.0),
            ],
        },
        Hw {
            id: "/nvme/0".into(),
            name: "Samsung SSD 980 PRO 1TB".into(),
            kind: "Storage".into(),
            parent: None,
            sensors: vec![
                s("/nvme/0/temperature/0".into(), "Composite", Kind::Temp, w(41.0, 1.0)),
                s("/nvme/0/temperature/1".into(), "Sensor 2", Kind::Temp, w(47.0, 1.0)),
            ],
        },
        Hw {
            id: "/hdd/1".into(),
            name: "WDC WD40EZAZ".into(),
            kind: "Storage".into(),
            parent: None,
            sensors: vec![s("/hdd/1/temperature/0".into(), "Temperature", Kind::Temp, 34.0)],
        },
    ];
    for i in 0..4 {
        hw.push(Hw {
            id: format!("/memory/dimm/{i}"),
            name: format!("G Skill Intl - F4-3200C16-16GTZR (#{i})"),
            kind: "Memory".into(),
            parent: None,
            sensors: vec![
                s(format!("/memory/dimm/{i}/temperature/0"), &format!("DIMM #{i}"), Kind::Temp, w(36.0 + i as f32, 0.5)),
                s(format!("/memory/dimm/{i}/temperature/1"), "Temperature Sensor Resolution", Kind::Temp, 0.25),
            ],
        });
    }
    hw.into_iter()
        .map(|mut h| {
            h.sensors.retain(|x| x.kind != Kind::Temp || is_reading(&x.name));
            h
        })
        .collect()
}

fn demo_loop(settings: Arc<Mutex<Settings>>) {
    let mut ev = Evaluator::default();
    let t0 = Instant::now();
    kraken_status(31.4, 1020, 2760);
    // Five minutes of made-up history so graphs have something to show.
    let past: Vec<(f32, Vec<Hw>)> = (1..300).rev().map(|k| (k as f32, demo_hw(-(k as f32)))).collect();
    for h in demo_hw(0.0) {
        for s in &h.sensors {
            let unit = match s.kind {
                Kind::Temp => crate::readings::Unit::Celsius,
                Kind::Fan => crate::readings::Unit::Rpm,
                Kind::Control | Kind::Load => crate::readings::Unit::Percent,
                Kind::Power => crate::readings::Unit::Watts,
                Kind::Clock => continue,
            };
            let pts = past
                .iter()
                .filter_map(|(ago, hw)| hw.iter().flat_map(|h| &h.sensors).find(|x| x.id == s.id).and_then(|x| x.value).map(|v| (*ago, v)))
                .collect();
            crate::readings::backfill(&s.id, &format!("{} · {}", h.name, s.name), unit, pts);
        }
    }
    loop {
        let hw = demo_hw(t0.elapsed().as_secs_f32());
        let speeds = plan(&settings, &mut ev, &hw, false);
        let mut hw2 = hw.clone();
        for h in &mut hw2 {
            for s in &mut h.sensors {
                if let Some(v) = speeds.get(&s.id) {
                    s.value = Some(*v);
                }
            }
        }
        update(|s| {
            s.live = true;
            s.admin = true;
            s.hw = hw2.clone();
            s.note = String::new();
        });
        crate::readings::record_hw(&hw2);
        kraken_status(31.4, 1020, 2760);
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_derived_values_are_not_readings() {
        for n in ["CPU Core #1 Distance to TjMax", "Warning Temperature", "Critical Temperature", "Temperature Sensor Resolution", "Thermal Sensor High Limit"] {
            assert!(!is_reading(n), "{n}");
        }
        for n in ["CPU Package", "Core Max", "Composite Temperature", "DIMM #0", "GPU Hot Spot", "Temperature #1"] {
            assert!(is_reading(n), "{n}");
        }
    }

    #[test]
    fn task_args_trimmed_by_scheduler_still_match() {
        let exe = r"C:\Apps\Polychrome\sensors\PolychromeSensors.exe";
        let xml = format!("<Exec><Command>{exe}</Command><Arguments>--port 54240</Arguments></Exec>");
        assert!(task_matches(&xml, exe, 54240));
        assert!(task_matches(&xml.replace("54240<", "54240 <"), exe, 54240));
        assert!(!task_matches(&xml, exe, 54241));
        assert!(!task_matches(&xml, r"C:\Other\PolychromeSensors.exe", 54240));
    }
    use crate::fans;

    #[test]
    fn groups_merge_superio_and_pair_fans() {
        let g = groups(&demo_hw(0.0));
        let kinds: Vec<GroupKind> = g.iter().map(|g| g.kind).collect();
        assert_eq!(kinds, [GroupKind::Motherboard, GroupKind::Cpu, GroupKind::Gpu, GroupKind::Storage, GroupKind::Storage, GroupKind::Memory, GroupKind::Memory, GroupKind::Memory, GroupKind::Memory]);
        let mb = &g[0];
        assert_eq!(mb.temps.len(), 5);
        assert_eq!(mb.fans.len(), 5);
        assert_eq!(mb.fans[2].control.as_deref(), Some("/lpc/nct6798d/control/2"));
        assert!(mb.fans[2].rpm.unwrap() > 800.0);
        assert_eq!(g[2].fans[0].name, "GPU Fan 1");
    }

    #[test]
    fn parses_helper_snapshot() {
        let line = r#"{"admin":false,"hw":[{"id":"/gpu-nvidia/0","name":"RTX","type":"GpuNvidia","parent":null,"sensors":[{"id":"/gpu-nvidia/0/temperature/0","name":"GPU Core","type":"Temperature","value":51},{"id":"x","name":"y","type":"Load","value":1},{"id":"/gpu-nvidia/0/control/1","name":"c","type":"Control","value":null}]}]}"#;
        let (admin, hw) = parse(line).unwrap();
        assert!(!admin);
        // Load sensors are kept (CPU and GPU usage for the number displays).
        assert_eq!(hw[0].sensors.len(), 3);
        assert_eq!(temp_of(&hw, "/gpu-nvidia/0/temperature/0"), Some(51.0));
        assert_eq!(hw[0].sensors[2].value, None);
    }

    #[test]
    fn junk_temperatures_are_ignored() {
        assert_eq!(valid_temp(Some(-62.0)), None);
        assert_eq!(valid_temp(Some(127.0)), None);
        assert_eq!(valid_temp(Some(0.0)), None);
        assert_eq!(valid_temp(Some(45.0)), Some(45.0));
    }

    #[test]
    fn nothing_is_sent_unless_control_is_on() {
        let st = Arc::new(Mutex::new(Settings::default()));
        {
            let mut s = st.lock().unwrap();
            s.fans.curves.push(fans::new_curve("c".into(), "Linear", "/intelcpu/0/temperature/1"));
            s.fans.links.insert("/lpc/nct6798d/control/0".into(), "c".into());
            s.fans.links.insert("/usbhid/1E71/170E/x/control/0".into(), "c".into());
        }
        let hw = demo_hw(0.0);
        let mut ev = Evaluator::default();
        assert!(plan(&st, &mut ev, &hw, false).is_empty());
        st.lock().unwrap().fans.control = true;
        let sp = plan(&st, &mut ev, &hw, false);
        assert_eq!(sp.keys().collect::<Vec<_>>(), ["/lpc/nct6798d/control/0"]);
        // Fan Control running: hands off.
        assert!(plan(&st, &mut ev, &hw, true).is_empty());
    }
}
