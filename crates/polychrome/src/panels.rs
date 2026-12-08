//! Screens Polychrome fills frame by frame (the drivers are in
//! `devices::panel`): finds them every few seconds, runs one worker thread
//! per screen, and keeps each screen's settings in `panels.json`.
//!
//! A screen shows live readings (a clock and the sensors the user picks,
//! optionally over a dimmed picture), a picture or GIF, or its own built-in
//! screen. Screens that store pictures in the device (NZXT Kraken) get a
//! picture or GIF uploaded once per change, never a stream.

use crate::devices::panel::{self, render, Candidate, Panel, Readout, ReadoutOpts};
use crate::readings::Unit;
use crate::screens::{decode_to, Fit, Media};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const ACCENT: [u8; 3] = [0x44, 0xD6, 0x9A];
const SCAN_EVERY: Duration = Duration::from_secs(3);
const RETRY_AFTER: Duration = Duration::from_secs(10);
const READINGS_EVERY: Duration = Duration::from_secs(1);
/// Screens fall back to their own display without a frame now and then.
const KEEPALIVE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Source {
    #[default]
    Readings,
    Picture,
    Builtin,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelCfg {
    /// None: the screen's default (on, except screens that change mode).
    pub on: Option<bool>,
    pub source: Source,
    pub picture: Option<PathBuf>,
    pub fit: Fit,
    /// Reading ids; empty picks CPU and GPU temperatures and two fans.
    pub readings: Vec<String>,
    /// Draw the readings over the (dimmed) picture.
    pub picture_behind: bool,
    pub brightness: u8,
    /// Number displays: what to show (None: the display's first choice).
    pub readout: Option<Readout>,
    /// Number displays: go through everything they can show, 5 s each.
    pub readout_cycle: bool,
    pub fahrenheit: bool,
    /// Number displays: flash their warning when the CPU reaches 90 °C.
    pub alarm: bool,
}

impl Default for PanelCfg {
    fn default() -> Self {
        PanelCfg {
            on: None,
            source: Source::Readings,
            picture: None,
            fit: Fit::Fill,
            readings: Vec::new(),
            picture_behind: true,
            brightness: 80,
            readout: None,
            readout_cycle: false,
            fahrenheit: false,
            alarm: false,
        }
    }
}

/// What the Settings tab shows for a screen.
#[derive(Clone)]
pub struct View {
    pub key: String,
    pub name: String,
    pub note: &'static str,
    pub default_on: bool,
    pub connected: bool,
    pub size: Option<(u32, u32)>,
    pub streams: bool,
    pub has_builtin: bool,
    pub status: String,
    pub ok: bool,
    pub preview: Option<Arc<RgbaImage>>,
    /// Bumped with every new preview.
    pub preview_n: u64,
    /// Number displays: what they can show (empty for picture screens).
    pub readouts: Vec<Readout>,
}

#[derive(Default)]
struct Shared {
    views: BTreeMap<String, View>,
    cfg: BTreeMap<String, PanelCfg>,
    running: HashMap<String, Arc<AtomicBool>>,
    retry: HashMap<String, Instant>,
}

static SHARED: OnceLock<Arc<Mutex<Shared>>> = OnceLock::new();

fn shared() -> &'static Arc<Mutex<Shared>> {
    SHARED.get_or_init(|| {
        Arc::new(Mutex::new(Shared { cfg: load(), ..Default::default() }))
    })
}

fn cfg_path() -> PathBuf {
    crate::settings::data_dir().join("panels.json")
}

fn load() -> BTreeMap<String, PanelCfg> {
    std::fs::read(cfg_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(cfg: &BTreeMap<String, PanelCfg>) {
    if let Ok(j) = serde_json::to_vec_pretty(cfg) {
        let _ = std::fs::create_dir_all(crate::settings::data_dir());
        let _ = std::fs::write(cfg_path(), j);
    }
}

/// Start looking for screens (once). `virtual_only`: only virtual screens
/// (demo mode and the self-test never touch real ones).
pub fn start(virtual_only: bool) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let sh = shared().clone();
    std::thread::Builder::new()
        .name("panels".into())
        .spawn(move || manager(sh, virtual_only))
        .ok();
}

pub fn views() -> Vec<View> {
    shared().lock().unwrap().views.values().cloned().collect()
}

pub fn cfg(key: &str) -> PanelCfg {
    shared().lock().unwrap().cfg.get(key).cloned().unwrap_or_default()
}

pub fn set_cfg(key: &str, c: PanelCfg) {
    let mut g = shared().lock().unwrap();
    if g.cfg.get(key) == Some(&c) {
        return;
    }
    g.cfg.insert(key.to_string(), c);
    g.retry.remove(key);
    save(&g.cfg);
}

/// Hand every screen back to its own firmware (on exit).
pub fn stop_all() {
    let flags: Vec<_> = shared().lock().unwrap().running.values().cloned().collect();
    for f in &flags {
        f.store(true, Ordering::SeqCst);
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(2) && !shared().lock().unwrap().running.is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn manager(sh: Arc<Mutex<Shared>>, virtual_only: bool) {
    let mut api = match hidapi::HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            log::warn!("screens: no HID access ({e})");
            return;
        }
    };
    loop {
        let found = if virtual_only { panel::virtual_screen::candidates() } else { panel::scan(&mut api) };
        let mut start = Vec::new();
        {
            let mut g = sh.lock().unwrap();
            for v in g.views.values_mut() {
                v.connected = false;
            }
            for c in &found {
                let v = g.views.entry(c.key.clone()).or_insert_with(|| View {
                    key: c.key.clone(),
                    name: c.name.clone(),
                    note: c.note,
                    default_on: c.default_on,
                    connected: true,
                    size: None,
                    streams: true,
                    has_builtin: false,
                    status: String::new(),
                    ok: true,
                    preview: None,
                    preview_n: 0,
                    readouts: Vec::new(),
                });
                v.connected = true;
                v.name = c.name.clone();
                v.note = c.note;
                v.default_on = c.default_on;
            }
            let running: Vec<String> = g.running.keys().cloned().collect();
            g.views.retain(|k, v| v.connected || running.contains(k));
            for c in &found {
                let on = g.cfg.get(&c.key).and_then(|x| x.on).unwrap_or(c.default_on);
                let waiting = g.retry.get(&c.key).is_some_and(|t| t.elapsed() < RETRY_AFTER);
                if on && !waiting && !g.running.contains_key(&c.key) {
                    let stop = Arc::new(AtomicBool::new(false));
                    g.running.insert(c.key.clone(), stop.clone());
                    start.push((c.clone(), stop));
                }
            }
        }
        for (c, stop) in start {
            let sh = sh.clone();
            let name = format!("panel {}", c.name);
            std::thread::Builder::new()
                .name(name)
                .spawn(move || worker(c, sh, stop))
                .ok();
        }
        std::thread::sleep(SCAN_EVERY);
    }
}

fn set_view(sh: &Mutex<Shared>, key: &str, f: impl FnOnce(&mut View)) {
    if let Some(v) = sh.lock().unwrap().views.get_mut(key) {
        f(v);
    }
}

fn status(sh: &Mutex<Shared>, key: &str, msg: impl Into<String>, ok: bool) {
    let msg = msg.into();
    set_view(sh, key, |v| {
        v.status = msg;
        v.ok = ok;
    });
}

/// The picture for a screen, decoded at its size (cached per path and fit).
struct PictureCache {
    key: Option<(PathBuf, Fit, (u32, u32))>,
    media: Option<Arc<Media>>,
    error: Option<String>,
}

impl PictureCache {
    fn get(&mut self, path: &Option<PathBuf>, fit: Fit, size: (u32, u32)) -> Result<Arc<Media>, String> {
        let Some(path) = path else {
            return Err("Choose a picture or GIF.".into());
        };
        let k = (path.clone(), fit, size);
        if self.key.as_ref() != Some(&k) {
            self.key = Some(k);
            match decode_to(path, fit, size.0, size.1) {
                Ok(m) => {
                    self.media = Some(Arc::new(m));
                    self.error = None;
                }
                Err(e) => {
                    self.media = None;
                    self.error = Some(e);
                }
            }
        }
        match (&self.media, &self.error) {
            (Some(m), _) => Ok(m.clone()),
            (_, Some(e)) => Err(e.clone()),
            _ => Err("no picture".into()),
        }
    }
}

fn frame(m: &Media, i: usize, (w, h): (u32, u32)) -> Option<RgbaImage> {
    RgbaImage::from_raw(w, h, m.frames.get(i % m.frames.len().max(1))?.clone())
}

fn worker(c: Candidate, sh: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    status(&sh, &c.key, "Connecting…", true);
    let finish = |sh: &Mutex<Shared>, retry: bool| {
        let mut g = sh.lock().unwrap();
        g.running.remove(&c.key);
        if retry {
            g.retry.insert(c.key.clone(), Instant::now());
        }
    };
    let mut p: Box<dyn Panel> = match (c.open)() {
        Ok(p) => p,
        Err(e) => {
            log::warn!("{}: {e}", c.name);
            status(&sh, &c.key, e, false);
            finish(&sh, true);
            return;
        }
    };
    let size = p.size();
    let streams = p.streams();
    let has_builtin = p.has_builtin();
    let readouts = p.readouts().to_vec();
    set_view(&sh, &c.key, |v| {
        v.size = if readouts.is_empty() { Some(size) } else { None };
        v.streams = streams;
        v.has_builtin = has_builtin;
        v.readouts = readouts.clone();
    });
    log::info!("{} ({}x{}) connected", c.name, size.0, size.1);
    status(&sh, &c.key, "Connected", true);
    if !readouts.is_empty() {
        let failed = readout_loop(&c, &sh, &stop, p.as_mut(), &readouts);
        if !failed {
            p.release();
            status(&sh, &c.key, "Off", true);
        }
        finish(&sh, failed);
        return;
    }

    let min_gap = Duration::from_secs_f32(1.0 / p.max_fps().max(0.2));
    let mut brightness: Option<u8> = None;
    let mut pictures = PictureCache { key: None, media: None, error: None };
    let mut shown_what = String::new(); // what a storing screen holds now
    let mut index = 0usize;
    let mut last_sent = Instant::now() - Duration::from_secs(60);
    let mut last_readings = Instant::now() - Duration::from_secs(60);
    let mut last_preview = Instant::now() - Duration::from_secs(60);
    let mut preview_n = 0u64;
    let mut failed = false;

    'run: loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let cfg = sh.lock().unwrap().cfg.get(&c.key).cloned().unwrap_or_default();
        if !cfg.on.unwrap_or(c.default_on) {
            break;
        }
        if brightness != Some(cfg.brightness) {
            brightness = Some(cfg.brightness);
            if let Err(e) = p.set_brightness(cfg.brightness) {
                log::warn!("{}: brightness: {e}", c.name);
            }
        }

        // What to send now, and how long until the next frame.
        let mut next: Option<RgbaImage> = None;
        let mut wait = Duration::from_millis(200);
        let source = if !streams && cfg.source == Source::Readings {
            Source::Builtin // see the module docs
        } else {
            cfg.source
        };
        match source {
            Source::Builtin => {
                if shown_what != "builtin" {
                    match p.builtin() {
                        Ok(()) => status(&sh, &c.key, "Showing its own screen", true),
                        Err(e) => status(&sh, &c.key, e, false),
                    }
                    shown_what = "builtin".into();
                }
            }
            Source::Picture => match pictures.get(&cfg.picture, cfg.fit, size) {
                Err(e) => {
                    status(&sh, &c.key, e, false);
                    shown_what.clear();
                }
                Ok(m) if !streams => {
                    let what = format!("{:?}{:?}", cfg.picture, cfg.fit);
                    if shown_what != what {
                        status(&sh, &c.key, "Uploading the picture…", true);
                        let frames: Vec<RgbaImage> = (0..m.frames.len()).filter_map(|i| frame(&m, i, size)).collect();
                        let r = if frames.len() > 1 {
                            p.store_gif(&frames, m.delay_ms).or_else(|_| p.show(&frames[0]))
                        } else if let Some(f) = frames.first() {
                            p.show(f)
                        } else {
                            Err("empty picture".into())
                        };
                        if let Err(e) = r {
                            status(&sh, &c.key, e, false);
                            failed = true;
                            break 'run;
                        }
                        status(&sh, &c.key, "Showing the picture", true);
                        shown_what = what;
                        if let Some(f) = frames.first() {
                            publish_preview(&sh, &c.key, f, &mut preview_n);
                        }
                    }
                }
                Ok(m) => {
                    let animated = m.frames.len() > 1;
                    let due = if animated {
                        Duration::from_millis(m.delay_ms.max(20) as u64).max(min_gap)
                    } else {
                        KEEPALIVE
                    };
                    if last_sent.elapsed() >= due {
                        next = frame(&m, index, size);
                        index = index.wrapping_add(1);
                    }
                    wait = due.saturating_sub(last_sent.elapsed()).min(Duration::from_millis(200));
                    status(&sh, &c.key, "Showing the picture", true);
                }
            },
            Source::Readings => {
                if last_readings.elapsed() >= READINGS_EVERY {
                    last_readings = Instant::now();
                    let bg = if cfg.picture_behind {
                        pictures.get(&cfg.picture, cfg.fit, size).ok().and_then(|m| frame(&m, 0, size))
                    } else {
                        None
                    };
                    let r = readings(&cfg.readings);
                    next = Some(render::stats(size.0, size.1, p.round(), &r, &clock(), bg.as_ref(), ACCENT));
                    status(&sh, &c.key, "Showing live readings", true);
                }
                wait = READINGS_EVERY.saturating_sub(last_readings.elapsed()).min(Duration::from_millis(200));
            }
        }

        if let Some(f) = next {
            if let Err(e) = p.show(&f) {
                log::warn!("{}: {e}", c.name);
                status(&sh, &c.key, e, false);
                failed = true;
                break;
            }
            last_sent = Instant::now();
            if last_preview.elapsed() >= Duration::from_millis(900) {
                last_preview = Instant::now();
                publish_preview(&sh, &c.key, &f, &mut preview_n);
            }
        } else if let Some(every) = p.resend_every() {
            // Screens that fall back to their own picture without a steady
            // stream get the last frame again.
            if last_sent.elapsed() >= every {
                if let Err(e) = p.resend() {
                    log::warn!("{}: {e}", c.name);
                    status(&sh, &c.key, e, false);
                    failed = true;
                    break;
                }
                last_sent = Instant::now();
            }
        }
        if let Some(every) = p.resend_every() {
            wait = wait.min(every.saturating_sub(last_sent.elapsed()));
        }
        std::thread::sleep(wait.max(Duration::from_millis(10)));
    }

    if !failed {
        p.release();
        status(&sh, &c.key, "Off", true);
    }
    log::info!("{} released", c.name);
    finish(&sh, failed);
}

/// Number displays: send the chosen readings every second. Returns whether
/// the display failed (so it is retried later).
fn readout_loop(c: &Candidate, sh: &Mutex<Shared>, stop: &AtomicBool, p: &mut dyn Panel, list: &[Readout]) -> bool {
    let t0 = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let cfg = sh.lock().unwrap().cfg.get(&c.key).cloned().unwrap_or_default();
        if !cfg.on.unwrap_or(c.default_on) {
            return false;
        }
        let what = if cfg.readout_cycle {
            list[(t0.elapsed().as_secs() / 5) as usize % list.len()]
        } else {
            cfg.readout.filter(|r| list.contains(r)).unwrap_or(list[0])
        };
        let opts = ReadoutOpts { fahrenheit: cfg.fahrenheit, alarm: cfg.alarm };
        if let Err(e) = p.show_readout(what, &crate::sensors::pc_stats(), opts) {
            log::warn!("{}: {e}", c.name);
            status(sh, &c.key, e, false);
            return true;
        }
        status(sh, &c.key, format!("Showing {}", what.label().to_lowercase()), true);
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn publish_preview(sh: &Mutex<Shared>, key: &str, f: &RgbaImage, n: &mut u64) {
    let (w, h) = f.dimensions();
    let s = (240.0 / w.max(h) as f32).min(1.0);
    let small = image::imageops::thumbnail(f, ((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1));
    *n += 1;
    let n = *n;
    set_view(sh, key, |v| {
        v.preview = Some(Arc::new(small));
        v.preview_n = n;
    });
}

/// The short name of a reading: the sensor part of "Device · Sensor".
pub fn short_name(name: &str) -> &str {
    name.rsplit(" · ").next().unwrap_or(name)
}

/// The readings to show: the chosen ones, or CPU and GPU temperatures and
/// the first two fans.
pub fn readings(ids: &[String]) -> Vec<render::Reading> {
    let all = crate::readings::list();
    let pick: Vec<String> = if ids.is_empty() { default_ids(&all) } else { ids.to_vec() };
    pick.iter()
        .filter_map(|id| all.iter().find(|r| &r.0 == id))
        .map(|(_, name, unit, v)| render::Reading {
            label: short_name(name).to_string(),
            value: v.map(|v| unit.format(v)).unwrap_or_else(|| "–".into()),
            frac: match unit {
                Unit::Celsius | Unit::Percent => v.map(|v| v / 100.0),
                _ => None,
            },
        })
        .collect()
}

pub fn default_ids(all: &[(String, String, Unit, Option<f32>)]) -> Vec<String> {
    let mut out = Vec::new();
    for want in ["cpu", "gpu"] {
        if let Some(r) = all
            .iter()
            .find(|r| r.2 == Unit::Celsius && r.1.to_ascii_lowercase().contains(want) && !out.contains(&r.0))
        {
            out.push(r.0.clone());
        }
    }
    out.extend(all.iter().filter(|r| r.2 == Unit::Rpm).take(2).map(|r| r.0.clone()));
    out
}

fn clock() -> String {
    #[cfg(windows)]
    {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
        format!("{:02}:{:02}", st.wHour, st.wMinute)
    }
    #[cfg(not(windows))]
    {
        String::new()
    }
}
