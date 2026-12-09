//! The lighting engine thread: finds devices (and notices plug/unplug),
//! renders each device's colours ~30 times a second from either a game or
//! the user's effect, and writes them out.

use crate::devices::{
    self, aura, gravastar, kraken, skydimo, openrgb, razer, DeviceDesc, Driver, Hint, Output,
};
use crate::effects;
use crate::sdk::SharedHub;
use crate::settings::{GameMode, Settings};
use chroma_types::{ChromaKind, Rgb};
use hidapi::HidApi;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(33);
const SCAN_EVERY: Duration = Duration::from_secs(2);
const RETRY_FAILED: Duration = Duration::from_secs(10);
const OPENRGB_RETRY: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct DevView {
    pub desc: Arc<DeviceDesc>,
    pub colors: Vec<Rgb>,
    /// Who is driving the lights right now.
    pub source: String,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct FailedView {
    pub name: String,
    pub error: String,
}

#[derive(Clone)]
pub struct SessionView {
    pub title: String,
    pub native: bool,
    pub kinds: Vec<ChromaKind>,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub devices: Vec<DevView>,
    pub failed: Vec<FailedView>,
    pub openrgb: String,
    pub conflicts: Vec<String>,
    pub sessions: Vec<SessionView>,
    /// OBS Studio is running.
    pub obs_running: bool,
    /// The Polychrome OBS script is reporting.
    pub obs_script: bool,
    pub scanning: bool,
    /// The canvas background, rendered as a grid for the preview.
    pub background: Option<BackgroundView>,
}

/// The canvas background as a grid of cells over its box (world units).
#[derive(Clone)]
pub struct BackgroundView {
    pub cols: usize,
    pub rows: usize,
    /// Row-major, top-left first.
    pub colors: Vec<Rgb>,
}

/// Most cells the background preview is drawn with.
const BACKGROUND_CELLS: f32 = 2400.0;

/// Render the background over its whole box, for the canvas preview.
fn background_view(bg: &crate::settings::Background, t: f32, live: &effects::Live, brightness: f32) -> Option<BackgroundView> {
    let frame = bg.frame()?;
    let (w, h) = (frame.2 - frame.0, frame.3 - frame.1);
    let cell = (w * h / BACKGROUND_CELLS).sqrt().max(0.5);
    let (cols, rows) = ((w / cell).ceil().max(1.0) as usize, (h / cell).ceil().max(1.0) as usize);
    let (cw, ch) = (w / cols as f32, h / rows as f32);
    let pts: Vec<(f32, f32)> = (0..rows)
        .flat_map(|r| (0..cols).map(move |c| (frame.0 + (c as f32 + 0.5) * cw, frame.1 + (r as f32 + 0.5) * ch)))
        .collect();
    let idx: Vec<usize> = (0..pts.len()).collect();
    let mut colors = vec![Rgb::BLACK; pts.len()];
    effects::render_fx_in(&bg.fx, &idx, &pts, &vec![0; pts.len()], t, live, &mut colors, Some(frame));
    effects::scale(&mut colors, brightness);
    Some(BackgroundView { cols, rows, colors })
}

pub type SharedSnapshot = Arc<Mutex<Snapshot>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Hid,
    /// Opened once at start (GPU lighting over NvAPI).
    Native,
    OpenRgb,
    Demo,
    /// Added from the Chroma emulator window.
    Emulated,
    /// The desktop wallpaper grid.
    Wallpaper,
}

struct Live {
    desc: Arc<DeviceDesc>,
    driver: Box<dyn Driver>,
    origin: Origin,
    last_colors: Vec<Rgb>,
    last_hint: Option<Hint>,
    last_write: Instant,
    errors: u32,
    error: Option<String>,
    headers: Vec<(u32, u32)>,
}

pub struct Engine {
    settings: Arc<Mutex<Settings>>,
    hub: SharedHub,
    snap: SharedSnapshot,
    live: Vec<Live>,
    failed: HashMap<String, (String, String, Instant)>,
    native_tried: bool,
    api: Option<HidApi>,
    orgb: openrgb::Shared,
    orgb_status: String,
    orgb_last_try: Option<Instant>,
    conflicts: Vec<String>,
    /// OBS Studio is running.
    obs_running: bool,
    /// Last report of the OBS script and when it was read.
    obs: (Option<Instant>, Option<crate::obs::ObsState>),
    demo: bool,
    start: Instant,
    dark_since: Option<std::time::SystemTime>,
    /// Emulated devices currently added (ids).
    emulated: Vec<String>,
    /// The wallpaper device currently added, by its settings.
    wallpaper: Option<crate::devices::wallpaper::WallpaperCfg>,
}

pub fn spawn(settings: Arc<Mutex<Settings>>, hub: SharedHub, snap: SharedSnapshot, demo: bool) {
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || {
            let mut e = Engine {
                settings,
                hub,
                snap,
                live: Vec::new(),
                failed: HashMap::new(),
                native_tried: false,
                api: None,
                orgb: Arc::new(Mutex::new(None)),
                orgb_status: "Not connected".into(),
                orgb_last_try: None,
                conflicts: Vec::new(),
                obs_running: false,
                obs: (None, None),
                demo,
                start: Instant::now(),
                dark_since: None,
                emulated: Vec::new(),
                wallpaper: None,
            };
            e.run();
        })
        .expect("spawn engine");
}

impl Engine {
    fn run(&mut self) {
        if self.demo {
            for (desc, driver) in devices::demo::devices() {
                self.add(desc, driver, Origin::Demo);
            }
        }
        let mut last_scan: Option<Instant> = None;
        let mut last_procs: Option<Instant> = None;
        loop {
            let tick_start = Instant::now();
            if !self.demo && last_scan.map(|t| t.elapsed() >= SCAN_EVERY).unwrap_or(true) {
                self.snap.lock().unwrap().scanning = last_scan.is_none();
                self.scan_hid();
                self.scan_native();
                self.scan_openrgb();
                last_scan = Some(Instant::now());
                self.snap.lock().unwrap().scanning = false;
            }
            if last_procs
                .map(|t| t.elapsed() >= Duration::from_secs(5))
                .unwrap_or(true)
            {
                self.conflicts = if self.demo {
                    Vec::new()
                } else {
                    crate::procs::conflicting()
                };
                self.obs_running = !self.demo && crate::obs::obs_running(&crate::procs::process_names());
                last_procs = Some(Instant::now());
                self.hub.lock().unwrap().prune();
            }
            self.sync_emulated();
            self.sync_wallpaper();
            self.render();
            let spent = tick_start.elapsed();
            if spent < TICK {
                std::thread::sleep(TICK - spent);
            }
        }
    }

    /// Adds and removes emulated devices to match the emulator's switches.
    fn sync_emulated(&mut self) {
        let want = self.settings.lock().unwrap().emulated.clone();
        if want == self.emulated {
            return;
        }
        // Virtual screens live on the Screens tab, not the grid.
        devices::panel::virtual_screen::set_active(want.iter().filter_map(|w| w.strip_prefix("screen:")).map(String::from).collect());
        self.live.retain(|l| {
            let keep = l.origin != Origin::Emulated || l.desc.key.strip_prefix("emu:").is_some_and(|id| want.iter().any(|w| w == id));
            if !keep {
                log::info!("emulated device removed: {}", l.desc.name);
            }
            keep
        });
        for id in &want {
            let key = format!("emu:{id}");
            if !self.live.iter().any(|l| l.desc.key == key) {
                if let Some((desc, driver)) = devices::demo::emulated(id) {
                    self.add(desc, driver, Origin::Emulated);
                }
            }
        }
        self.emulated = want;
    }

    /// Adds, replaces or removes the wallpaper device to match its settings.
    fn sync_wallpaper(&mut self) {
        let want = Some(self.settings.lock().unwrap().wallpaper.clone()).filter(|w| w.on);
        if want == self.wallpaper {
            return;
        }
        self.live.retain(|l| l.origin != Origin::Wallpaper);
        if let Some(cfg) = &want {
            let driver = devices::wallpaper::Wallpaper::new(cfg);
            self.add(devices::wallpaper::desc(cfg), Box::new(driver), Origin::Wallpaper);
        }
        self.wallpaper = want;
    }

    fn add(&mut self, desc: DeviceDesc, driver: Box<dyn Driver>, origin: Origin) {
        log::info!(
            "device ready: {} [{}] ({} LEDs)",
            desc.name,
            desc.backend,
            desc.leds.len()
        );
        self.failed.remove(&desc.key);
        self.live.push(Live {
            desc: Arc::new(desc),
            driver,
            origin,
            last_colors: Vec::new(),
            last_hint: None,
            last_write: Instant::now() - Duration::from_secs(60),
            errors: 0,
            error: None,
            headers: Vec::new(),
        });
    }

    fn fail(&mut self, key: &str, name: &str, err: String) {
        if !self.failed.contains_key(key) {
            log::warn!("{name}: {err}");
        }
        self.failed
            .insert(key.to_string(), (name.to_string(), err, Instant::now()));
    }

    fn may_retry(&self, key: &str) -> bool {
        self.failed
            .get(key)
            .map(|(_, _, t)| t.elapsed() >= RETRY_FAILED)
            .unwrap_or(true)
    }

    fn scan_hid(&mut self) {
        let api = match self.api.as_mut() {
            Some(a) => {
                let _ = a.refresh_devices();
                a
            }
            None => match HidApi::new() {
                Ok(a) => self.api.insert(a),
                Err(e) => {
                    log::error!("HID unavailable: {e}");
                    return;
                }
            },
        };
        // Everything present on the bus right now, by key.
        let mut present: HashSet<String> = HashSet::new();
        let mut todo: Vec<(
            String,
            String,
            Box<dyn FnOnce(&HidApi) -> Result<(DeviceDesc, Box<dyn Driver>), String>>,
        )> = Vec::new();
        let have: HashSet<String> = self.live.iter().map(|l| l.desc.key.clone()).collect();

        for f in razer::scan(api) {
            present.insert(f.key.clone());
            if !have.contains(&f.key) {
                let name = razer::model_for(f.pid).name.to_string();
                todo.push((
                    f.key.clone(),
                    name,
                    Box::new(move |api| razer::open(api, &f)),
                ));
            }
        }
        let settings = self.settings.lock().unwrap().clone();
        for (key, path, pid) in aura::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let n = settings.device_or_default(&key).header_cfg();
                let k = key.clone();
                todo.push((
                    key,
                    "ASUS Aura motherboard".into(),
                    Box::new(move |api| aura::open(api, &path, &k, pid, n)),
                ));
            }
        }
        for path in kraken::scan(api) {
            let key = "nzxt:170E".to_string();
            present.insert(key.clone());
            if !have.contains(&key) {
                todo.push((
                    key,
                    "NZXT Kraken X (pump)".into(),
                    Box::new(move |api| kraken::open(api, &path)),
                ));
            }
        }
        for (key, path) in gravastar::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((
                    key,
                    "Gravastar mouse".into(),
                    Box::new(move |api| gravastar::open(api, &path, &k)),
                ));
            }
        }
        for (key, path) in devices::galleon::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((key, "Corsair Galleon 100 SD".into(), Box::new(move |api| devices::galleon::open(api, &path, &k))));
            }
        }
        for (key, path) in devices::lianli_tl::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((key, "Lian Li Uni Fan TL".into(), Box::new(move |api| devices::lianli_tl::open(api, &path, &k))));
            }
        }
        for (key, info, pid) in devices::lianli_flex::scan() {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((key, "Lian Li Flex receiver".into(), Box::new(move |_| devices::lianli_flex::open(&info, &k, pid))));
            }
        }
        for (key, info) in devices::lianli_edge::scan() {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((key, "HydroShift II Curved edge lights".into(), Box::new(move |_| devices::lianli_edge::open(&info, &k))));
            }
        }
        for (key, path) in devices::umbra::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((key, "Asiahorse Umbra V2".into(), Box::new(move |api| devices::umbra::open(api, &path, &k))));
            }
        }
        for (key, paths, m) in devices::ibp::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                todo.push((key, "iBUYPOWER device".into(), Box::new(move |api| devices::ibp::open(api, &paths, &k, m))));
            }
        }

        for (key, path, m) in devices::monitors::scan(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                todo.push((key, m.name.into(), Box::new(move |api| devices::monitors::open(api, &path, m))));
            }
        }

        for (key, path, name) in skydimo::scan_hid(api) {
            present.insert(key.clone());
            if !have.contains(&key) {
                let (k, n) = (key.clone(), name.clone());
                let saved = settings.device_or_default(&key).strip;
                todo.push((key, name, Box::new(move |api| skydimo::open_hid(api, &k, &path, &n, saved.as_ref()))));
            }
        }
        for (key, port, m) in devices::hyte_hub::scan() {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                let n = settings.device_or_default(&key).header_cfg();
                todo.push((key, format!("{m:?} ({port})"), Box::new(move |_| devices::hyte_hub::open(&k, &port, m, n))));
            }
        }
        for (key, port) in skydimo::scan_serial() {
            present.insert(key.clone());
            if !have.contains(&key) {
                let k = key.clone();
                let saved = settings.device_or_default(&key).strip;
                todo.push((key, format!("Skydimo strip ({port})"), Box::new(move |_| skydimo::open_serial(&k, &port, saved.as_ref()))));
            }
        }

        // Unplugged devices.
        self.live.retain(|l| {
            let keep = l.origin != Origin::Hid || present.contains(&l.desc.key);
            if !keep {
                log::info!("device removed: {}", l.desc.name);
            }
            keep
        });
        self.failed
            .retain(|k, _| present.contains(k) || k.starts_with("openrgb:"));

        for (key, name, open) in todo {
            if !self.may_retry(&key) {
                continue;
            }
            let api = self.api.as_ref().unwrap();
            match open(api) {
                Ok((desc, driver)) => self.add(desc, driver, Origin::Hid),
                Err(e) => self.fail(&key, &name, e),
            }
        }
    }

    /// Devices reached through other APIs than HID; tried once.
    fn scan_native(&mut self) {
        if std::mem::replace(&mut self.native_tried, true) {
            return;
        }
        match devices::fusion_gpu::open() {
            Ok((desc, driver)) => self.add(desc, driver, Origin::Native),
            Err(e) => log::info!("RGB Fusion GPU: {e}"),
        }
    }

    fn scan_openrgb(&mut self) {
        let (enabled, port) = {
            let s = self.settings.lock().unwrap();
            (s.openrgb, s.openrgb_port)
        };
        let mut drop_all = false;
        let mut enumerate = false;
        {
            let mut g = self.orgb.lock().unwrap();
            if !enabled {
                if g.is_some() {
                    *g = None;
                    drop_all = true;
                }
                crate::openrgb_host::stop();
                self.orgb_status = "Disabled".into();
            } else if let Some(c) = g.as_mut() {
                c.poll_notifications();
                if c.list_changed {
                    c.list_changed = false;
                    drop_all = true;
                    enumerate = true;
                }
            } else {
                drop_all = self.live.iter().any(|l| l.origin == Origin::OpenRgb);
                if self
                    .orgb_last_try
                    .map(|t| t.elapsed() >= OPENRGB_RETRY)
                    .unwrap_or(true)
                {
                    self.orgb_last_try = Some(Instant::now());
                    match openrgb::Client::connect(port) {
                        Ok(c) => {
                            log::info!("connected to OpenRGB on port {port}");
                            *g = Some(c);
                            enumerate = true;
                        }
                        Err(_) => {
                            if crate::openrgb_host::ensure(port) {
                                // It listens within a second or two; try again soon.
                                self.orgb_last_try = Instant::now()
                                    .checked_sub(OPENRGB_RETRY - Duration::from_millis(1500));
                            }
                            self.orgb_status = if crate::openrgb_host::bundled_exe().is_some() {
                                format!("Starting OpenRGB (port {port})")
                            } else {
                                format!("Not running (port {port})")
                            };
                        }
                    }
                }
            }
        }
        if drop_all {
            self.live.retain(|l| l.origin != Origin::OpenRgb);
        }
        if enumerate {
            let mut found = Vec::new();
            let mut skipped = 0;
            {
                let mut g = self.orgb.lock().unwrap();
                let Some(c) = g.as_mut() else { return };
                match c.count() {
                    Ok(n) => {
                        for i in 0..n {
                            match c.controller(i) {
                                Ok(ctrl) if openrgb::is_native(&ctrl) => skipped += 1,
                                Ok(ctrl) if ctrl.zones.iter().map(|z| z.leds).sum::<u32>() == 0 => {
                                    skipped += 1
                                }
                                Ok(ctrl) => found.push((i, ctrl)),
                                Err(e) => log::warn!("OpenRGB controller {i}: {e}"),
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("OpenRGB: {e}");
                        *g = None;
                        return;
                    }
                }
            }
            self.orgb_status = format!(
                "Connected: {} device{}{}",
                found.len(),
                if found.len() == 1 { "" } else { "s" },
                if skipped > 0 {
                    format!(" ({skipped} handled natively)")
                } else {
                    String::new()
                }
            );
            for (i, ctrl) in found {
                let (desc, driver) = openrgb::make(&self.orgb, i, &ctrl);
                self.add(desc, driver, Origin::OpenRgb);
            }
        }
    }

    /// Start the inputs the active effects need and collect this frame's.
    fn gather_live(&self, settings: &crate::settings::Settings) -> effects::Live {
        use crate::settings::EffectKind;
        let mut live = effects::Live::default();
        let (mut keys, mut audio, mut ambient) = (false, false, None);
        let mut temps: Vec<String> = Vec::new();
        for l in &self.live {
            let s = settings.device_or_default(&l.desc.key);
            if !s.enabled {
                continue;
            }
            let bg = settings.background.frame().map(|_| &settings.background.fx);
            for fx in std::iter::once(&s.fx).chain(s.zones.iter().map(|z| &z.fx)).chain(bg) {
                keys |= fx.effect.uses_keys();
                audio |= fx.effect == EffectKind::AudioMeter;
                if fx.effect == EffectKind::Temperature && !temps.contains(&fx.temp_sensor) {
                    temps.push(fx.temp_sensor.clone());
                }
                if fx.effect == EffectKind::Ambient && ambient.is_none() {
                    ambient = Some((fx.speed * 0.22).clamp(0.0, 0.92));
                }
            }
        }
        if keys {
            let presses = crate::inputs::keys::touch(Duration::from_secs(3));
            if !presses.is_empty() {
                let mut cells = std::collections::HashMap::new();
                for l in self.live.iter().filter(|l| l.desc.kind == ChromaKind::Keyboard) {
                    let s = settings.device_or_default(&l.desc.key);
                    let g = crate::layout::geom(&l.desc, &s);
                    for (led, c) in l.desc.leds.iter().zip(&g.centres) {
                        if let Some(i) = led.chroma {
                            cells.entry(i).or_insert(*c);
                        }
                    }
                }
                for p in presses {
                    let i = p.cell.0 as usize * 22 + p.cell.1 as usize;
                    if let Some((x, y)) = cells.get(&i) {
                        live.presses.push((*x, *y, p.at.elapsed().as_secs_f32(), p.n));
                    }
                }
            }
        }
        if audio {
            live.audio = Some(crate::inputs::audio::touch());
        }
        if let Some(k) = ambient {
            live.screen = Some(crate::inputs::screen::touch(k));
        }
        if !temps.is_empty() {
            live.temps = smoothed_temps(&temps);
        }
        live
    }

    /// Sleep and wake. True while the PC is going to sleep or asleep: nothing
    /// else is drawn then.
    fn power(&mut self) -> bool {
        use crate::power::*;
        use std::sync::atomic::Ordering;
        match STATE.load(Ordering::SeqCst) {
            GOING_TO_SLEEP => {
                let started = Instant::now();
                let settings = self.settings.lock().unwrap().clone();
                // Devices that keep their colour in sleep (RAM, motherboards:
                // they save what they're sent) first, so they're dark even if
                // Windows stops waiting.
                let mut order: Vec<usize> = (0..self.live.len()).collect();
                order.sort_by_key(|&i| !self.live[i].driver.hint_driven());
                let mut sent = Vec::new();
                for i in order {
                    let l = &mut self.live[i];
                    if !settings.device_or_default(&l.desc.key).enabled {
                        continue;
                    }
                    let black = vec![Rgb::BLACK; l.desc.leds.len()];
                    let out = Output { colors: &black, hint: Hint::Static(Rgb::BLACK), brightness: 0.0 };
                    match l.driver.sleep(&out) {
                        Ok(()) => sent.push(i),
                        Err(e) => log::warn!("{}: lights off for sleep: {e}", l.desc.name),
                    }
                    l.last_colors.clear();
                    l.last_hint = None;
                }
                for i in sent {
                    let l = &mut self.live[i];
                    if let Err(e) = l.driver.sleep_confirm() {
                        log::warn!("{}: lights off for sleep not confirmed: {e}", l.desc.name);
                    }
                }
                log::info!("lights off for sleep in {} ms", started.elapsed().as_millis());
                self.dark_since = Some(std::time::SystemTime::now());
                let _ = STATE.compare_exchange(GOING_TO_SLEEP, DARK, Ordering::SeqCst, Ordering::SeqCst);
                true
            }
            DARK => {
                // Sleep was cancelled after all (no wake event comes then).
                let stuck = self.dark_since.and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(15));
                if stuck {
                    let _ = STATE.compare_exchange(DARK, WOKE, Ordering::SeqCst, Ordering::SeqCst);
                }
                true
            }
            WOKE => {
                for l in &mut self.live {
                    l.driver.resumed();
                    l.last_colors.clear();
                    l.last_hint = None;
                }
                self.dark_since = None;
                let _ = STATE.compare_exchange(WOKE, AWAKE, Ordering::SeqCst, Ordering::SeqCst);
                false
            }
            _ => false,
        }
    }

    fn render(&mut self) {
        if self.power() {
            return;
        }
        let t = self.start.elapsed().as_secs_f32();
        let settings = self.settings.lock().unwrap().clone();
        if self.obs.0.map(|w| w.elapsed() >= Duration::from_secs(1)).unwrap_or(true) {
            self.obs = (Some(Instant::now()), if self.obs_running { crate::obs::read() } else { None });
        }
        let obs_led = self.obs.1.and_then(|st| crate::obs::indicator(st, t));
        let live_in = self.gather_live(&settings);
        let bg_view = background_view(&settings.background, t, &live_in, settings.master_brightness);
        // Copy what the games sent and let go of the hub at once: device
        // writes below can take a while, and the UI and the game servers
        // need the hub meanwhile.
        let (active, sessions) = {
            let hub = self.hub.lock().unwrap();
            let kinds: std::collections::BTreeSet<ChromaKind> = hub.sessions.iter().flat_map(|s| s.frames.keys().copied()).collect();
            let active: std::collections::HashMap<ChromaKind, (String, Vec<u32>)> = kinds
                .into_iter()
                .filter_map(|k| hub.active(k).map(|(a, g)| (k, (a.to_string(), g.to_vec()))))
                .collect();
            let sessions: Vec<SessionView> = hub
                .sessions
                .iter()
                .map(|s| SessionView {
                    title: s.title.clone(),
                    native: s.source == crate::sdk::Source::Native,
                    kinds: {
                        let mut k: Vec<_> = s.frames.keys().copied().collect();
                        k.sort();
                        k
                    },
                })
                .collect();
            (active, sessions)
        };
        let act = |k: ChromaKind| active.get(&k).map(|(a, g)| (a.as_str(), g.as_slice()));
        let mut views = Vec::with_capacity(self.live.len());
        let mut dead = Vec::new();
        for (idx, l) in self.live.iter_mut().enumerate() {
            let s = settings.device_or_default(&l.desc.key);
            // Resizable zones (Aura ARGB headers).
            let cfg = if crate::devices::skydimo::takes_layout(&l.desc) {
                crate::devices::skydimo::layout_for(&l.desc, s.strip.as_ref()).to_cfg()
            } else {
                s.header_cfg()
            };
            if cfg != l.headers {
                l.headers = cfg.clone();
                if let Some(leds) = l.driver.resize(&cfg) {
                    let mut d = (*l.desc).clone();
                    d.leds = leds;
                    l.desc = Arc::new(d);
                    l.last_colors.clear();
                }
            }
            if !s.enabled {
                views.push(DevView {
                    desc: l.desc.clone(),
                    colors: vec![Rgb::BLACK; l.desc.leds.len()],
                    source: "Not controlled by Polychrome".into(),
                    error: None,
                });
                continue;
            }
            let game = match s.games {
                GameMode::Off => None,
                GameMode::Auto => act(l.desc.kind)
                    .map(|(a, g)| (a, l.desc.kind, g))
                    .or_else(|| {
                        act(ChromaKind::Keyboard)
                            .map(|(a, g)| (a, ChromaKind::Keyboard, g))
                    }),
                GameMode::MirrorKeyboard => act(ChromaKind::Keyboard)
                    .map(|(a, g)| (a, ChromaKind::Keyboard, g)),
            };
            let geom = crate::layout::geom(&l.desc, &s);
            let pos = crate::layout::normalise(&geom);
            let (mut colors, hint, source) = match game {
                Some((app, kind, grid)) => (
                    effects::map_game(&l.desc, &pos, kind, grid),
                    Hint::Frame,
                    format!("Game: {app}"),
                ),
                None if settings.background.covers(&geom.centres) => {
                    let bg = &settings.background;
                    let n = l.desc.leds.len();
                    let rings: Vec<u16> = l.desc.leds.iter().map(|x| x.ring).collect();
                    let mut c = vec![Rgb::BLACK; n];
                    effects::render_fx_in(&bg.fx, &(0..n).collect::<Vec<_>>(), &geom.centres, &rings, t, &live_in, &mut c, bg.frame());
                    (c, Hint::Frame, format!("Background: {}", bg.fx.effect.label()))
                }
                None => {
                    match s.hw.as_ref().filter(|h| l.desc.hw_modes.iter().any(|m| m.name == h.mode)) {
                        Some(hw) => {
                            let (c, h) = effects::render_hw(&l.desc, &geom.centres, hw, t);
                            (c, h, format!("Built-in effect: {}", hw.mode))
                        }
                        None => {
                        let (c, h) = effects::render_user(&l.desc, &geom.centres, &s, t, &live_in);
                    (c, h, format!("Your effect: {}", s.fx.effect.label()))
                        }
                    }
                }
            };
            let brightness = (s.brightness * settings.master_brightness).clamp(0.0, 1.0);
            effects::scale(&mut colors, brightness);
            let hint = match hint {
                Hint::Static(c) => Hint::Static(c.scale(brightness)),
                Hint::Breathing(c, sp) => Hint::Breathing(c.scale(brightness), sp),
                h => h,
            };
            // OBS recording / streaming light on keyboards.
            let hint = match (obs_led, crate::obs::indicator_led(&l.desc, &pos)) {
                (Some(c), Some(i)) if i < colors.len() => {
                    colors[i] = c.scale(brightness.max(0.35));
                    Hint::Frame
                }
                _ => hint,
            };

            let since = l.last_write.elapsed();
            let due = if since < l.driver.min_interval() {
                false
            } else if l.driver.hint_driven() {
                l.last_hint.as_ref() != Some(&hint)
                    || (hint == Hint::Frame && colors != l.last_colors)
                    || l.driver.pending()
            } else {
                colors != l.last_colors || l.driver.keepalive().map(|k| since >= k).unwrap_or(false)
            };
            if due {
                let out = Output {
                    colors: &colors,
                    hint: hint.clone(),
                    brightness,
                };
                l.last_write = Instant::now();
                match l.driver.write(&out) {
                    Ok(()) => {
                        l.errors = 0;
                        l.error = None;
                        l.last_colors = colors.clone();
                        l.last_hint = Some(hint);
                    }
                    Err(e) => {
                        l.errors += 1;
                        if l.error.as_deref() != Some(e.as_str()) {
                            log::warn!("{}: {e}", l.desc.name);
                        }
                        l.error = Some(e);
                        if l.errors >= 10 && l.origin == Origin::Hid {
                            dead.push(idx);
                        }
                    }
                }
            }
            views.push(DevView {
                desc: l.desc.clone(),
                colors,
                source,
                error: l.error.clone(),
            });
        }
        for idx in dead.into_iter().rev() {
            let l = self.live.remove(idx);
            let err = l.error.clone().unwrap_or_default();
            self.fail(
                &l.desc.key,
                &l.desc.name,
                format!("stopped responding: {err}"),
            );
        }
        let mut snap = self.snap.lock().unwrap();
        snap.devices = views;
        snap.failed = self
            .failed
            .iter()
            .filter(|(k, _)| !self.live.iter().any(|l| &l.desc.key == *k))
            .map(|(_, (n, e, _))| FailedView {
                name: n.clone(),
                error: e.clone(),
            })
            .collect();
        snap.failed.sort_by(|a, b| a.name.cmp(&b.name));
        snap.openrgb = self.orgb_status.clone();
        snap.conflicts = self.conflicts.clone();
        snap.obs_running = self.obs_running;
        snap.obs_script = self.obs.1.is_some();
        snap.sessions = sessions;
        snap.background = bg_view;
    }
}

/// Current temperatures for the Temperature effect, eased so the colour glides
/// between the helper's once-a-second readings instead of stepping.
fn smoothed_temps(wanted: &[String]) -> std::collections::HashMap<String, f32> {
    use std::sync::Mutex;
    static EASED: Mutex<Option<(Instant, std::collections::HashMap<String, f32>)>> = Mutex::new(None);
    let hw = crate::sensors::state().hw;
    let mut g = EASED.lock().unwrap();
    let (last, map) = g.get_or_insert_with(|| (Instant::now(), Default::default()));
    let dt = last.elapsed().as_secs_f32().min(1.0);
    *last = Instant::now();
    let k = (dt * 2.5).min(1.0);
    let mut out = std::collections::HashMap::new();
    for w in wanted {
        let id = if w.is_empty() { crate::sensors::default_temp(&hw) } else { Some(w.clone()) };
        let Some(t) = id.and_then(|id| crate::sensors::temp_of(&hw, &id)) else {
            map.remove(w);
            continue;
        };
        let v = map.entry(w.clone()).or_insert(t);
        *v += (t - *v) * k;
        out.insert(w.clone(), *v);
    }
    out
}
