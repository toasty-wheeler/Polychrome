//! Fallback sensor source: a running OpenHardwareMonitor (or the
//! LibreHardwareMonitor app) publishes its readings in WMI
//! (`root\OpenHardwareMonitor` / `root\LibreHardwareMonitor`, classes
//! `Hardware` and `Sensor`). Used only while Polychrome's own sensor helper
//! can't be reached, and read-only: fans are never controlled through it.
//!
//! A hidden PowerShell loop does the WMI queries and prints the same JSON
//! lines as the helper, so `sensors::parse` reads both. It quits by itself
//! when Polychrome exits.

use crate::sensors::Hw;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const SCRIPT: &str = r#"
param([int]$Owner)
$ErrorActionPreference = 'SilentlyContinue'
while ($true) {
  if (-not (Get-Process -Id $Owner)) { exit }
  $out = '{"none":true}'
  foreach ($ns in 'root/LibreHardwareMonitor', 'root/OpenHardwareMonitor') {
    $hw = @(Get-CimInstance -Namespace $ns -ClassName Hardware)
    if ($hw.Count -eq 0) { continue }
    $se = @(Get-CimInstance -Namespace $ns -ClassName Sensor)
    $list = foreach ($h in $hw) {
      $p = $null
      if ($h.Parent) { $p = [string]$h.Parent }
      [ordered]@{
        id = [string]$h.Identifier; name = [string]$h.Name; type = [string]$h.HardwareType; parent = $p
        sensors = @($se | Where-Object { $_.Parent -eq $h.Identifier } | ForEach-Object {
          [ordered]@{ id = [string]$_.Identifier; name = [string]$_.Name; type = [string]$_.SensorType; value = [double]$_.Value }
        })
      }
    }
    $out = [ordered]@{ admin = $true; source = $ns; hw = @($list) } | ConvertTo-Json -Depth 6 -Compress
    break
  }
  [Console]::Out.WriteLine($out)
  [Console]::Out.Flush()
  Start-Sleep -Seconds 2
}
"#;

struct Runner {
    child: Child,
    latest: Arc<Mutex<Option<(Instant, String)>>>,
}

static RUNNER: Mutex<Option<Runner>> = Mutex::new(None);
static LAST_START: Mutex<Option<Instant>> = Mutex::new(None);

fn spawn() -> Option<Runner> {
    let path = std::env::temp_dir().join("polychrome-ohm.ps1");
    std::fs::write(&path, SCRIPT).ok()?;
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&path)
        .arg("-Owner")
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    let latest = Arc::new(Mutex::new(None));
    let l2 = latest.clone();
    std::thread::Builder::new()
        .name("ohm-fallback".into())
        .spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                *l2.lock().unwrap() = Some((Instant::now(), line));
            }
        })
        .ok()?;
    Some(Runner { child, latest })
}

/// OpenHardwareMonitor's names for hardware types, as the helper names them.
fn normalise_kind(t: &str) -> String {
    match t {
        "Mainboard" => "Motherboard",
        "CPU" => "Cpu",
        "RAM" => "Memory",
        "HDD" => "Storage",
        "GpuAti" => "GpuAmd",
        t => t,
    }
    .to_string()
}

/// Parse one line of the loop's output: `None` without readings (neither
/// app running), else the hardware with names in the helper's style.
pub fn parse(line: &str) -> Option<(String, Vec<Hw>)> {
    let source = serde_json::from_str::<serde_json::Value>(line)
        .ok()?
        .get("source")?
        .as_str()?
        .rsplit('/')
        .next()?
        .to_string();
    let (_, mut hw) = crate::sensors::parse(line)?;
    for h in &mut hw {
        h.kind = normalise_kind(&h.kind);
        h.parent = h.parent.take().filter(|p| !p.is_empty());
    }
    (!hw.is_empty()).then_some((source, hw))
}

/// Latest readings from a running OpenHardwareMonitor / LibreHardwareMonitor,
/// starting the WMI reader if needed. Returns the app name with them.
pub fn poll() -> Option<(String, Vec<Hw>)> {
    let mut r = RUNNER.lock().unwrap();
    let dead = match r.as_mut() {
        Some(run) => run.child.try_wait().ok().flatten().is_some(),
        None => true,
    };
    if dead {
        *r = None;
        let mut last = LAST_START.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return None;
        }
        *last = Some(Instant::now());
        *r = spawn();
        if r.is_some() {
            log::info!("sensors: helper unreachable, reading OpenHardwareMonitor / LibreHardwareMonitor through WMI");
        }
    }
    let latest = r.as_ref()?.latest.lock().unwrap().clone();
    let (at, line) = latest?;
    if at.elapsed() > Duration::from_secs(8) {
        return None;
    }
    parse(&line)
}

/// Stop the WMI reader (the helper is back, or Polychrome is closing).
pub fn stop() {
    if let Some(mut run) = RUNNER.lock().unwrap().take() {
        let _ = run.child.kill();
        let _ = run.child.wait();
        log::info!("sensors: WMI fallback stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ohm_output() {
        let line = r#"{"admin":true,"source":"root/OpenHardwareMonitor","hw":[{"id":"/intelcpu/0","name":"Intel Core i7","type":"CPU","parent":"","sensors":[{"id":"/intelcpu/0/temperature/0","name":"CPU Package","type":"Temperature","value":54.0},{"id":"/intelcpu/0/load/0","name":"CPU Total","type":"Load","value":12.5}]},{"id":"/mainboard","name":"Board","type":"Mainboard","parent":null,"sensors":[]}]}"#;
        let (src, hw) = parse(line).unwrap();
        assert_eq!(src, "OpenHardwareMonitor");
        assert_eq!(hw[0].kind, "Cpu");
        assert_eq!(hw[0].parent, None);
        assert_eq!(hw[1].kind, "Motherboard");
        assert_eq!(crate::sensors::stats_of(&hw).cpu_temp, Some(54.0));
        assert!(parse(r#"{"none":true}"#).is_none());
    }
}
