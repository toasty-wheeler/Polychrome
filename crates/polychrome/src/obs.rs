//! OBS Studio: noticing that it runs, and its recording / streaming state.
//!
//! OBS has no way to report its state without a script, so Polychrome ships
//! one (`obs\polychrome-obs.lua`, OBS's built-in Lua). The script writes a
//! small text file once a second; while it is fresh and OBS is live, the
//! keyboard's indicator LED shows it.

use crate::devices::DeviceDesc;
use chroma_types::{ChromaKind, Rgb};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObsState {
    pub streaming: bool,
    pub recording: bool,
    pub paused: bool,
}

/// Where the script writes (same user, so the same %TEMP%).
pub fn state_path() -> PathBuf {
    std::env::temp_dir().join("polychrome-obs.txt")
}

/// The script shipped next to Polychrome.exe (the repo copy in a dev build).
pub fn script_path() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let shipped = exe_dir.join(r"obs\polychrome-obs.lua");
    // Dev builds run from target\ and use the repo copy; release builds don't
    // carry the build folder's path at all.
    #[cfg(debug_assertions)]
    if !shipped.exists() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(r"..\..\tools\obs\polychrome-obs.lua");
        if let Ok(p) = repo.canonicalize() {
            return PathBuf::from(p.display().to_string().trim_start_matches(r"\\?\"));
        }
    }
    shipped
}

pub fn parse(text: &str, now: u64) -> Option<ObsState> {
    let mut st = ObsState::default();
    let mut time = None;
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        let on = v.trim() == "1";
        match k.trim() {
            "time" => time = v.trim().parse::<u64>().ok(),
            "streaming" => st.streaming = on,
            "recording" => st.recording = on,
            "paused" => st.paused = on,
            _ => {}
        }
    }
    // Stale: OBS closed or the script was removed.
    (now.abs_diff(time?) <= 5).then_some(st)
}

/// The script's latest report, if it is running.
pub fn read() -> Option<ObsState> {
    let text = std::fs::read_to_string(state_path()).ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    parse(&text, now)
}

pub fn obs_running(names: &[String]) -> bool {
    names.iter().any(|n| n == "obs64.exe" || n == "obs32.exe" || n == "obs.exe")
}

/// Indicator colour at time `t`: recording pulses red, paused is amber,
/// streaming (only) is purple.
pub fn indicator(st: ObsState, t: f32) -> Option<Rgb> {
    if st.recording && st.paused {
        Some(Rgb::new(255, 150, 0))
    } else if st.recording {
        let k = 0.55 + 0.45 * (t * std::f32::consts::TAU * 0.8).sin().abs();
        Some(Rgb::new(255, 0, 0).scale(k))
    } else if st.streaming {
        Some(Rgb::new(150, 40, 255))
    } else {
        None
    }
}

/// The LED that carries the indicator on a keyboard: its logo, else Scroll
/// Lock, else the top-right-most LED.
pub fn indicator_led(desc: &DeviceDesc, pos: &[(f32, f32)]) -> Option<usize> {
    if desc.kind != ChromaKind::Keyboard || desc.leds.is_empty() {
        return None;
    }
    let name = |i: usize| desc.leds[i].name.to_ascii_lowercase();
    (0..desc.leds.len())
        .find(|&i| name(i).contains("logo"))
        .or_else(|| (0..desc.leds.len()).find(|&i| name(i).contains("scroll")))
        .or_else(|| {
            (0..pos.len()).min_by(|&a, &b| {
                let s = |i: usize| pos[i].1 - pos[i].0;
                s(a).total_cmp(&s(b))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fresh_state_only() {
        let t = "time=1000\nstreaming=0\nrecording=1\npaused=0\nreplay=0\n";
        let st = parse(t, 1003).unwrap();
        assert!(st.recording && !st.streaming);
        assert!(parse(t, 1010).is_none());
        assert!(indicator(st, 0.0).is_some());
        assert!(indicator(ObsState::default(), 0.0).is_none());
    }
}
