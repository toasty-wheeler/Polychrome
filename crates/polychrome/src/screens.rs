//! Screens: the AORUS LCD Edge View on the graphics card and the HM Hub Pro
//! USB hub. Each runs on its own worker thread (an LCD upload takes minutes
//! and must not hold up the hub's power readings); the UI reads
//! [`ScreensState`] and sends commands.

use crate::devices::{aorus_lcd as lcd, hmhub};
use crate::gpu_stats::{self, Stats};
use image::{AnimationDecoder, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const W: u32 = 320;
pub const H: u32 = 170;
/// Largest LCD container we send (about 100 s of upload).
const LCD_MAX: usize = 1_000_000;
const MAX_DECODE_FRAMES: usize = 300;
/// 4 readings a second for 10+ minutes.
const POWER_KEEP: usize = 2600;

pub const LCD_KEY: &str = "screen:aorus-lcd";
pub const HUB_KEY: &str = "screen:hmhub";

pub const LCD_MODES: &[(u8, &str)] = &[
    (lcd::MODE_GIF, "Your GIF"),
    (lcd::MODE_CHIBI, "Chibi"),
    (0, "Faith 1"),
    (1, "Faith 2"),
    (2, "Faith 3"),
];
pub const OVERLAY_NAMES: [&str; 8] = [
    "Temperature",
    "Core clock",
    "Usage",
    "Fan",
    "VRAM clock",
    "VRAM used",
    "FPS",
    "Power",
];

static VERSION: AtomicU64 = AtomicU64::new(1);
fn next_version() -> u64 {
    VERSION.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
pub enum Fit {
    #[default]
    Fill,
    Fit,
    Stretch,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Fill, Fit::Fit, Fit::Stretch];
    pub fn label(self) -> &'static str {
        match self {
            Fit::Fill => "Fill (crop)",
            Fit::Fit => "Fit (bars)",
            Fit::Stretch => "Stretch",
        }
    }
}

/// Frames as 320×170 RGBA, all shown for `delay_ms`.
pub struct Media {
    pub frames: Vec<Vec<u8>>,
    pub delay_ms: u16,
    pub version: u64,
}

// ---------------------------------------------------------------------------
// Decoding

#[cfg(test)]
fn fit_frame(img: &RgbaImage, fit: Fit) -> Vec<u8> {
    fit_frame_to(img, fit, W, H)
}

/// Fit an image to a `tw`×`th` screen (premultiplied onto black, opaque).
pub fn fit_frame_to(img: &RgbaImage, fit: Fit, tw: u32, th: u32) -> Vec<u8> {
    use image::imageops::{crop_imm, overlay, resize, FilterType};
    let (w, h) = img.dimensions();
    let (fw, fh) = (tw as f32 / w.max(1) as f32, th as f32 / h.max(1) as f32);
    let out = match fit {
        Fit::Stretch => resize(img, tw, th, FilterType::Triangle),
        Fit::Fill => {
            let s = fw.max(fh);
            let nw = ((w as f32 * s).ceil() as u32).max(tw);
            let nh = ((h as f32 * s).ceil() as u32).max(th);
            let r = resize(img, nw, nh, FilterType::Triangle);
            crop_imm(&r, (nw - tw) / 2, (nh - th) / 2, tw, th).to_image()
        }
        Fit::Fit => {
            let s = fw.min(fh);
            let nw = ((w as f32 * s).round() as u32).clamp(1, tw);
            let nh = ((h as f32 * s).round() as u32).clamp(1, th);
            let r = resize(img, nw, nh, FilterType::Triangle);
            let mut c = RgbaImage::from_pixel(tw, th, image::Rgba([0, 0, 0, 255]));
            overlay(&mut c, &r, ((tw - nw) / 2) as i64, ((th - nh) / 2) as i64);
            c
        }
    };
    let mut v = out.into_raw();
    for px in v.chunks_exact_mut(4) {
        let a = px[3] as u16;
        for c in &mut px[..3] {
            *c = (*c as u16 * a / 255) as u8;
        }
        px[3] = 255;
    }
    v
}

/// Read an image or animation (GIF, animated WebP, PNG, JPEG, BMP) and fit
/// it to the screen.
pub fn decode(path: &Path, fit: Fit) -> Result<Media, String> {
    decode_to(path, fit, W, H)
}

/// [`decode`] for a screen of any size.
pub fn decode_to(path: &Path, fit: Fit, w: u32, h: u32) -> Result<Media, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let fmt = image::guess_format(&data).map_err(|e| format!("not an image: {e}"))?;
    let e = |e: image::ImageError| e.to_string();
    let mut raw: Vec<(RgbaImage, u32)> = Vec::new();
    let mut anim = |frames: image::Frames| -> Result<(), String> {
        for f in frames.take(MAX_DECODE_FRAMES) {
            let f = f.map_err(e)?;
            let (n, d) = f.delay().numer_denom_ms();
            raw.push((f.into_buffer(), n / d.max(1)));
        }
        Ok(())
    };
    match fmt {
        ImageFormat::Gif => {
            let d = image::codecs::gif::GifDecoder::new(Cursor::new(&data)).map_err(e)?;
            anim(d.into_frames())?;
        }
        ImageFormat::WebP => {
            let d = image::codecs::webp::WebPDecoder::new(Cursor::new(&data)).map_err(e)?;
            if d.has_animation() {
                anim(d.into_frames())?;
            }
        }
        _ => {}
    }
    if raw.is_empty() {
        let img = image::load_from_memory(&data).map_err(e)?.to_rgba8();
        raw.push((img, 0));
    }
    // Browsers treat tiny GIF delays as 100 ms; so do we.
    let delays: Vec<u32> = raw
        .iter()
        .map(|(_, d)| if *d < 20 { 100 } else { *d })
        .collect();
    let delay = (delays.iter().sum::<u32>() / delays.len() as u32).min(2000) as u16;
    Ok(Media {
        frames: raw.iter().map(|(img, _)| fit_frame_to(img, fit, w, h)).collect(),
        delay_ms: if raw.len() > 1 { delay } else { 0 },
        version: next_version(),
    })
}

fn to565(px: &[u8]) -> Vec<u16> {
    px.chunks_exact(4)
        .map(|p| lcd::rgb565(p[0], p[1], p[2]))
        .collect()
}

/// What will go to the LCD: frames dropped evenly until the container fits.
pub struct LcdPrepared {
    pub name: String,
    pub path: PathBuf,
    pub fit: Fit,
    pub media: Arc<Media>,
    pub blob: Vec<u8>,
    pub frames: usize,
    pub delay: u8,
    pub eta_s: f32,
    pub note: Option<String>,
    source_frames: usize,
}

fn prepare_lcd(path: &Path, fit: Fit) -> Result<LcdPrepared, String> {
    let m = decode(path, fit)?;
    let enc: Vec<Vec<u8>> = m.frames.iter().map(|f| lcd::rle(&to565(f))).collect();
    let mut step = 1;
    let (blob, picked) = loop {
        let mut idx: Vec<usize> = (0..enc.len()).step_by(step).collect();
        if idx.len() == 1 {
            // A one-frame GIF shows "Loading" on some firmware: send two.
            idx.push(idx[0]);
        }
        let sel: Vec<Vec<u8>> = idx.iter().map(|&i| enc[i].clone()).collect();
        let blob = lcd::container(&sel, 3);
        if blob.len() <= LCD_MAX || idx.len() <= 2 {
            break (blob, idx);
        }
        step += 1;
    };
    if blob.len() > LCD_MAX {
        return Err("this image is too detailed for the panel's memory".into());
    }
    let delay = if m.frames.len() > 1 {
        (m.delay_ms as usize * step).clamp(10, 255) as u8
    } else {
        200
    };
    let note = (step > 1).then(|| {
        format!(
            "Too big for the panel: using every {} frame ({} of {}).",
            match step {
                2 => "2nd".to_string(),
                3 => "3rd".to_string(),
                n => format!("{n}th"),
            },
            picked.len(),
            m.frames.len()
        )
    });
    let pages = blob.len() / 256 + 1;
    let eta = 2.5 + 0.5 + lcd::erase_wait(blob.len()) + 1.0 + pages as f32 * 0.045 + 3.0;
    let media = Media {
        frames: picked.iter().map(|&i| m.frames[i].clone()).collect(),
        delay_ms: delay as u16,
        version: next_version(),
    };
    Ok(LcdPrepared {
        name: file_name(path),
        path: path.to_path_buf(),
        fit,
        media: Arc::new(media),
        frames: picked.len(),
        delay,
        eta_s: eta,
        note,
        source_frames: m.frames.len(),
        blob,
    })
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Saved sources (so the previews survive a restart)

#[derive(Serialize, Deserialize, Default, Clone)]
struct Saved {
    lcd: Option<SavedItem>,
    #[serde(default)]
    hub: Vec<SavedItem>,
}

#[derive(Serialize, Deserialize, Clone)]
struct SavedItem {
    file: String,
    name: String,
    fit: Fit,
}

fn saved_dir() -> PathBuf {
    crate::settings::data_dir().join("screens")
}

fn load_saved() -> Saved {
    std::fs::read(saved_dir().join("screens.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn update_saved(f: impl FnOnce(&mut Saved)) {
    if std::env::var_os("POLYCHROME_NO_SAVE").is_some() {
        return;
    }
    let mut s = load_saved();
    f(&mut s);
    let dir = saved_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(j) = serde_json::to_vec_pretty(&s) {
        let _ = std::fs::write(dir.join("screens.json"), j);
    }
    // Drop copies nothing refers to any more.
    let keep: Vec<String> = s
        .lcd
        .iter()
        .chain(s.hub.iter())
        .map(|i| i.file.clone())
        .collect();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n != "screens.json" && !keep.contains(&n) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Copy a source file into the screens folder, named by its contents.
fn keep_copy(path: &Path, name: &str, fit: Fit) -> Option<SavedItem> {
    let data = std::fs::read(path).ok()?;
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "img".into());
    let file = format!("{:08x}-{}.{ext}", hmhub::crc32(&data), data.len());
    let dir = saved_dir();
    let _ = std::fs::create_dir_all(&dir);
    let dst = dir.join(&file);
    if !dst.exists() {
        std::fs::write(&dst, &data).ok()?;
    }
    Some(SavedItem {
        file,
        name: name.to_string(),
        fit,
    })
}

// ---------------------------------------------------------------------------
// State shared with the UI

pub struct Job {
    pub what: String,
    /// 0..1, or negative while it can't be measured.
    pub pct: f32,
    pub started: Instant,
    pub eta_s: Option<f32>,
}

impl Job {
    fn new(what: impl Into<String>, eta_s: Option<f32>) -> Job {
        Job {
            what: what.into(),
            pct: 0.0,
            started: Instant::now(),
            eta_s,
        }
    }
}

pub struct LcdView {
    pub firmware: String,
    /// Built-in mode number (see [`LCD_MODES`]).
    pub mode: u8,
    pub on: bool,
    pub overlay: [bool; 8],
    /// Seconds each overlay reading stays up.
    pub interval: u8,
    pub stats: Option<Stats>,
    pub media: Option<Arc<Media>>,
    pub media_name: Option<String>,
    pub pending: Option<LcdPrepared>,
    pub job: Option<Job>,
    pub error: Option<String>,
    pub notice: Option<String>,
}

pub struct AlbumItem {
    pub name: String,
    pub path: PathBuf,
    pub fit: Fit,
    pub media: Arc<Media>,
}

pub struct HubView {
    pub port: String,
    pub info: Option<hmhub::Info>,
    pub config: Option<hmhub::Config>,
    /// (seconds since start, reading)
    pub power: VecDeque<(f32, hmhub::Power)>,
    pub album: Vec<AlbumItem>,
    /// The album above differs from what was last written.
    pub album_dirty: bool,
    pub job: Option<Job>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub log: VecDeque<String>,
}

impl HubView {
    pub fn album_frames(&self) -> usize {
        self.album.iter().map(|a| a.media.frames.len()).sum()
    }
}

#[derive(Default)]
pub struct ScreensState {
    pub lcd: Option<LcdView>,
    /// Why there is no LCD (shown nowhere unless asked; most PCs have none).
    pub lcd_absent: Option<String>,
    pub hub: Option<HubView>,
    pub hub_absent: Option<String>,
}

pub enum LcdCmd {
    Prepare(PathBuf, Fit),
    CancelPending,
    Upload,
    Mode(u8),
    Power(bool),
    Overlay([bool; 8], u8),
}

pub enum HubCmd {
    Config(hmhub::Config),
    Add(PathBuf, Fit),
    Remove(usize),
    Move(usize, bool),
    Write,
    ClearPower,
}

pub struct Screens {
    pub state: Arc<Mutex<ScreensState>>,
    pub t0: Instant,
    lcd_tx: Sender<LcdCmd>,
    hub_tx: Sender<HubCmd>,
}

impl Screens {
    pub fn spawn(demo: bool) -> Screens {
        let state = Arc::new(Mutex::new(ScreensState::default()));
        let t0 = Instant::now();
        let (lcd_tx, lcd_rx) = channel();
        let (hub_tx, hub_rx) = channel();
        let s = state.clone();
        let _ = std::thread::Builder::new()
            .name("aorus lcd".into())
            .spawn(move || lcd_thread(s, lcd_rx, demo));
        let s = state.clone();
        let _ = std::thread::Builder::new()
            .name("hm hub".into())
            .spawn(move || hub_thread(s, hub_rx, demo, t0));
        Screens {
            state,
            t0,
            lcd_tx,
            hub_tx,
        }
    }
    pub fn lcd(&self, c: LcdCmd) {
        let _ = self.lcd_tx.send(c);
    }
    pub fn hub(&self, c: HubCmd) {
        let _ = self.hub_tx.send(c);
    }
}

// ---------------------------------------------------------------------------
// AORUS LCD worker

fn demo_media() -> Media {
    let frames = (0..24)
        .map(|f| {
            let mut v = Vec::with_capacity((W * H * 4) as usize);
            for y in 0..H {
                for x in 0..W {
                    let t = f as f32 / 24.0;
                    let c = chroma_types::Rgb::hue(
                        (x as f32 / W as f32 * 0.6 + t + y as f32 / 900.0) % 1.0,
                    );
                    let k = 0.55 + 0.45 * ((y as f32 / H as f32) * std::f32::consts::PI).sin();
                    v.extend_from_slice(&[
                        (c.r as f32 * k) as u8,
                        (c.g as f32 * k) as u8,
                        (c.b as f32 * k) as u8,
                        255,
                    ]);
                }
            }
            v
        })
        .collect();
    Media {
        frames,
        delay_ms: 70,
        version: next_version(),
    }
}

fn lcd_thread(state: Arc<Mutex<ScreensState>>, rx: Receiver<LcdCmd>, demo: bool) {
    let nv = if demo {
        None
    } else {
        match lcd::Nv::open_gigabyte()
            .and_then(|nv| lcd::query(&nv, lcd::Q_FIRMWARE).map(|f| (nv, f)))
        {
            Ok(v) => Some(v),
            Err(e) => {
                state.lock().unwrap().lcd_absent = Some(e);
                return;
            }
        }
    };
    let fw = nv
        .as_ref()
        .map(|(_, f)| format!("F{}.{}", f[1] >> 4, f[1] & 15))
        .unwrap_or_else(|| "F2.0 (demo)".into());
    let nv = nv.map(|(n, _)| n);
    let saved = load_saved().lcd;
    let media = if demo {
        Some(Arc::new(demo_media()))
    } else {
        saved
            .as_ref()
            .and_then(|s| decode(&saved_dir().join(&s.file), s.fit).ok().map(Arc::new))
    };
    let mut view = LcdView {
        firmware: fw,
        mode: lcd::MODE_GIF,
        on: true,
        overlay: [true, true, true, false, false, false, false, true],
        interval: 4,
        stats: None,
        media,
        media_name: if demo {
            Some("demo.gif".into())
        } else {
            saved.map(|s| s.name)
        },
        pending: None,
        job: None,
        error: None,
        notice: None,
    };
    if let Some(nv) = &nv {
        read_lcd_state(nv, &mut view);
    }
    state.lock().unwrap().lcd = Some(view);
    let nvml = if demo { None } else { gpu_stats::Nvml::open() };
    let mut last_feed: Option<Vec<u8>> = None;
    let t0 = Instant::now();
    let set = |f: &mut dyn FnMut(&mut LcdView)| {
        if let Some(v) = state.lock().unwrap().lcd.as_mut() {
            f(v);
        }
    };
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(cmd) => {
                let r = lcd_command(&state, nv.as_ref(), cmd);
                set(&mut |v| {
                    v.job = None;
                    if let Err(e) = &r {
                        v.error = Some(e.clone());
                    }
                });
            }
        }
        let st = if demo {
            Some(gpu_stats::demo(t0.elapsed().as_secs_f32()))
        } else {
            nvml.as_ref().map(|n| n.read())
        };
        set(&mut |v| v.stats = st);
        // The panel shows whatever values it was last given: feed it.
        if let (Some(nv), Some(s)) = (nv.as_ref(), st.as_ref()) {
            let args = lcd::sensor_args(s);
            if last_feed.as_ref() != Some(&args) {
                match lcd::command(nv, 0xE3, &args) {
                    Ok(()) => last_feed = Some(args),
                    Err(e) => log::debug!("LCD sensor feed: {e}"),
                }
            }
        }
    }
}

fn read_lcd_state(nv: &lcd::Nv, v: &mut LcdView) {
    if let Ok(r) = lcd::query(nv, lcd::Q_STATE) {
        if (1..=7).contains(&r[1]) {
            v.mode = r[1] - 1;
        }
        v.on = r[2] != 2;
    }
    if let Ok(r) = lcd::query(nv, lcd::Q_OVERLAY) {
        for (i, o) in v.overlay.iter_mut().enumerate() {
            *o = r[1] & (1 << i) != 0;
        }
        if r[2] > 0 {
            v.interval = r[2];
        }
    }
}

fn lcd_command(
    state: &Arc<Mutex<ScreensState>>,
    nv: Option<&lcd::Nv>,
    cmd: LcdCmd,
) -> Result<(), String> {
    let with = |f: &mut dyn FnMut(&mut LcdView)| {
        if let Some(v) = state.lock().unwrap().lcd.as_mut() {
            f(v);
        }
    };
    with(&mut |v| {
        v.error = None;
        v.notice = None;
    });
    match cmd {
        LcdCmd::Prepare(path, fit) => {
            with(&mut |v| v.job = Some(Job::new("Preparing", None)));
            let p = prepare_lcd(&path, fit)?;
            with(&mut |v| v.pending = None);
            state
                .lock()
                .unwrap()
                .lcd
                .as_mut()
                .map(|v| v.pending = Some(p));
            Ok(())
        }
        LcdCmd::CancelPending => {
            with(&mut |v| v.pending = None);
            Ok(())
        }
        LcdCmd::Upload => {
            let Some(p) = state
                .lock()
                .unwrap()
                .lcd
                .as_mut()
                .and_then(|v| v.pending.take())
            else {
                return Ok(());
            };
            with(&mut |v| v.job = Some(Job::new(format!("Uploading {}", p.name), Some(p.eta_s))));
            if let Some(nv) = nv {
                let idle = lcd::query(nv, lcd::Q_UPLOAD)
                    .map_err(|e| format!("the panel did not answer: {e}"))?;
                if idle[1] != 0 {
                    return Err(
                        "the panel is busy with another upload; try again in a minute".into(),
                    );
                }
                let fallback = state
                    .lock()
                    .unwrap()
                    .lcd
                    .as_ref()
                    .map(|v| {
                        if v.mode == lcd::MODE_GIF {
                            lcd::MODE_CHIBI
                        } else {
                            v.mode
                        }
                    })
                    .unwrap_or(lcd::MODE_CHIBI);
                lcd::BUSY.store(true, Ordering::Relaxed);
                // Let a write OpenRGB already started finish.
                std::thread::sleep(Duration::from_millis(200));
                let mut lines = Vec::new();
                let r = lcd::upload_gif(
                    nv,
                    p.frames,
                    &p.blob,
                    p.delay,
                    fallback,
                    &mut |l| {
                        log::info!("AORUS LCD: {l}");
                        lines.push(l)
                    },
                    &mut |f| {
                        with(&mut |v| {
                            if let Some(j) = v.job.as_mut() {
                                j.pct = f;
                            }
                        })
                    },
                );
                lcd::BUSY.store(false, Ordering::Relaxed);
                r?;
                with(&mut |v| read_lcd_state(nv, v));
            } else {
                // Demo: pretend.
                for i in 0..=20 {
                    with(&mut |v| {
                        if let Some(j) = v.job.as_mut() {
                            j.pct = i as f32 / 20.0;
                        }
                    });
                    std::thread::sleep(Duration::from_millis(60));
                }
                with(&mut |v| v.mode = lcd::MODE_GIF);
            }
            if nv.is_some() {
                if let Some(item) = keep_copy(&p.path, &p.name, p.fit) {
                    update_saved(|s| s.lcd = Some(item));
                }
            }
            let msg = format!(
                "{} is on the panel ({} frame{}).",
                p.name,
                p.frames,
                if p.frames == 1 { "" } else { "s" }
            );
            with(&mut |v| {
                v.media = Some(p.media.clone());
                v.media_name = Some(p.name.clone());
                v.notice = Some(msg.clone());
            });
            let _ = p.source_frames;
            Ok(())
        }
        LcdCmd::Mode(m) => {
            if let Some(nv) = nv {
                lcd::set_mode(nv, m)?;
                std::thread::sleep(Duration::from_millis(500));
            }
            with(&mut |v| v.mode = m);
            Ok(())
        }
        LcdCmd::Power(on) => {
            if let Some(nv) = nv {
                lcd::command(nv, 0xE7, &[if on { 1 } else { 2 }])?;
            }
            with(&mut |v| v.on = on);
            Ok(())
        }
        LcdCmd::Overlay(flags, interval) => {
            if let Some(nv) = nv {
                let mut a: Vec<u8> = flags.iter().map(|f| *f as u8).collect();
                a.push(interval.max(1));
                lcd::command(nv, 0xE1, &a)?;
            }
            with(&mut |v| {
                v.overlay = flags;
                v.interval = interval.max(1);
            });
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// HM Hub worker

fn new_hub_view(port: String) -> HubView {
    let saved = load_saved().hub;
    let album = saved
        .iter()
        .filter_map(|s| {
            let path = saved_dir().join(&s.file);
            decode(&path, s.fit).ok().map(|m| AlbumItem {
                name: s.name.clone(),
                path,
                fit: s.fit,
                media: Arc::new(m),
            })
        })
        .collect();
    HubView {
        port,
        info: None,
        config: None,
        power: VecDeque::new(),
        album,
        album_dirty: false,
        job: None,
        error: None,
        notice: None,
        log: VecDeque::new(),
    }
}

fn hub_thread(state: Arc<Mutex<ScreensState>>, rx: Receiver<HubCmd>, demo: bool, t0: Instant) {
    let (etx, erx) = channel::<hmhub::Event>();
    let mut link: Option<hmhub::Link> = None;
    let mut last_find: Option<Instant> = None;
    let mut cfg_out: Option<hmhub::Config> = None;
    let mut cfg_sent = Instant::now();
    if demo {
        let mut v = new_hub_view("COM7".into());
        v.album = vec![AlbumItem {
            name: "demo.gif".into(),
            path: PathBuf::new(),
            fit: Fit::Fill,
            media: Arc::new(demo_media()),
        }];
        // Two minutes of made-up history so the graphs have something to show.
        for k in 0..480 {
            let t = k as f32 * 0.25 - 120.0;
            let load = if (t / 20.0).rem_euclid(3.0) < 1.0 {
                0.9
            } else {
                0.05
            };
            v.power.push_back((
                t,
                hmhub::Power {
                    volts: 5.08 - 0.05 * (t * 0.7).sin().abs() - load * 0.12,
                    upper_c: 0.45 + 0.25 * (t * 0.3).sin().max(0.0),
                    lower_c: 0.12 + 0.05 * (t * 1.3).cos().abs(),
                    a_port: load,
                },
            ));
        }
        let past: Vec<(f32, hmhub::Power)> = v.power.iter().step_by(4).map(|(t, p)| (-*t, *p)).collect();
        crate::readings::backfill_hub(&past);
        state.lock().unwrap().hub = Some(v);
        hmhub::demo_events(etx.clone());
    }
    loop {
        if !demo
            && link.is_none()
            && last_find
                .map(|t| t.elapsed() > Duration::from_secs(3))
                .unwrap_or(true)
        {
            last_find = Some(Instant::now());
            match hmhub::find_port() {
                None => state.lock().unwrap().hub_absent = Some("not plugged in".into()),
                Some(p) => match hmhub::Link::open(&p, etx.clone()) {
                    Ok(l) => {
                        log::info!("HM Hub on {p}");
                        let mut s = state.lock().unwrap();
                        s.hub = Some(new_hub_view(p));
                        s.hub_absent = None;
                        link = Some(l);
                    }
                    Err(e) => {
                        let mut s = state.lock().unwrap();
                        if s.hub_absent.as_deref() != Some(&e) {
                            log::warn!("HM Hub: {e}");
                        }
                        s.hub_absent = Some(e);
                    }
                },
            }
        }
        while let Ok(ev) = erx.try_recv() {
            let mut s = state.lock().unwrap();
            let gone = matches!(ev, hmhub::Event::Disconnected);
            if let Some(v) = s.hub.as_mut() {
                match ev {
                    hmhub::Event::Info(i) => v.info = Some(i),
                    hmhub::Event::Config(c) => v.config = Some(c),
                    hmhub::Event::Power(p) => {
                        // The hub sends ~35 readings a second; keep 4 (the newest
                        // replaces a sample younger than 0.25 s).
                        let t = t0.elapsed().as_secs_f32();
                        let first_in_slot = v
                            .power
                            .back()
                            .map(|(lt, _)| (t / 0.25) as i64 != (*lt / 0.25) as i64)
                            .unwrap_or(true);
                        if !first_in_slot {
                            v.power.pop_back();
                        }
                        crate::readings::record_hub(&p);
                        v.power.push_back((t, p));
                        while v.power.len() > POWER_KEEP {
                            v.power.pop_front();
                        }
                    }
                    hmhub::Event::Progress(stage, pct) => {
                        if let Some(j) = v.job.as_mut() {
                            j.what = if stage == "erase" {
                                "Erasing the hub's album".into()
                            } else {
                                "Writing the album".into()
                            };
                            j.pct = pct / 100.0;
                        }
                    }
                    hmhub::Event::UploadDone => {
                        v.job = None;
                        v.album_dirty = false;
                        v.notice = Some("Album written to the hub.".into());
                    }
                    hmhub::Event::Log(l) => {
                        v.log.push_back(l);
                        while v.log.len() > 50 {
                            v.log.pop_front();
                        }
                    }
                    hmhub::Event::Disconnected => {}
                }
            }
            if gone && !demo {
                s.hub = None;
                s.hub_absent = Some("disconnected".into());
                link = None;
            }
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(cmd) => {
                let r = hub_command(&state, link.as_mut(), cmd, &mut cfg_out, demo);
                if let Err(e) = r {
                    if let Some(v) = state.lock().unwrap().hub.as_mut() {
                        v.error = Some(e);
                        v.job = None;
                    }
                }
            }
        }
        // Settings changes (a dragged slider) go out at most 5 times a second.
        if cfg_out.is_some() && cfg_sent.elapsed() > Duration::from_millis(200) {
            let c = cfg_out.take().unwrap();
            cfg_sent = Instant::now();
            if let Some(l) = link.as_mut() {
                if let Err(e) = l.send_config(&c) {
                    if let Some(v) = state.lock().unwrap().hub.as_mut() {
                        v.error = Some(e);
                    }
                }
            }
        }
    }
}

fn hub_command(
    state: &Arc<Mutex<ScreensState>>,
    link: Option<&mut hmhub::Link>,
    cmd: HubCmd,
    cfg_out: &mut Option<hmhub::Config>,
    demo: bool,
) -> Result<(), String> {
    let with = |f: &mut dyn FnMut(&mut HubView)| {
        if let Some(v) = state.lock().unwrap().hub.as_mut() {
            f(v);
        }
    };
    with(&mut |v| {
        v.error = None;
        if !matches!(cmd, HubCmd::Config(_)) {
            v.notice = None;
        }
    });
    match cmd {
        HubCmd::Config(c) => {
            with(&mut |v| v.config = Some(c));
            *cfg_out = Some(c);
        }
        HubCmd::Add(path, fit) => {
            with(&mut |v| v.job = Some(Job::new(format!("Reading {}", file_name(&path)), None)));
            let m = decode(&path, fit);
            with(&mut |v| v.job = None);
            let m = m?;
            let max = state
                .lock()
                .unwrap()
                .hub
                .as_ref()
                .and_then(|v| v.info)
                .map(|i| i.max_frames())
                .unwrap_or(150);
            if m.frames.len() > max {
                return Err(format!(
                    "{} has {} frames; the hub holds {max}",
                    file_name(&path),
                    m.frames.len()
                ));
            }
            with(&mut |v| {
                v.album.push(AlbumItem {
                    name: file_name(&path),
                    path: path.clone(),
                    fit,
                    media: Arc::new(Media {
                        frames: m.frames.clone(),
                        delay_ms: m.delay_ms,
                        version: m.version,
                    }),
                });
                v.album_dirty = true;
            });
        }
        HubCmd::Remove(i) => with(&mut |v| {
            if i < v.album.len() {
                v.album.remove(i);
                v.album_dirty = true;
            }
        }),
        HubCmd::Move(i, up) => with(&mut |v| {
            let j = if up { i.wrapping_sub(1) } else { i + 1 };
            if i < v.album.len() && j < v.album.len() {
                v.album.swap(i, j);
                v.album_dirty = true;
            }
        }),
        HubCmd::ClearPower => with(&mut |v| v.power.clear()),
        HubCmd::Write => {
            let (flash, items) = {
                let s = state.lock().unwrap();
                let v = s.hub.as_ref().ok_or("the hub is not connected")?;
                let info = v
                    .info
                    .ok_or("still waiting for the hub to say how much memory it has")?;
                if v.job.is_some() {
                    return Err("busy; wait for the current job".into());
                }
                let entries: Vec<hmhub::Entry> = v
                    .album
                    .iter()
                    .map(|a| hmhub::Entry {
                        frames: &a.media.frames,
                        delay_ms: a.media.delay_ms.max(20),
                    })
                    .collect();
                let flash = hmhub::build_album(&entries, info.flash_size)?;
                let items: Vec<(PathBuf, String, Fit)> = v
                    .album
                    .iter()
                    .map(|a| (a.path.clone(), a.name.clone(), a.fit))
                    .collect();
                (flash, items)
            };
            let kb = flash.len() / 1024;
            with(&mut |v| v.job = Some(Job::new(format!("Sending {kb} KB"), None)));
            if demo {
                with(&mut |v| {
                    v.job = None;
                    v.album_dirty = false;
                    v.notice = Some("Album written (demo).".into());
                });
                return Ok(());
            }
            let link = link.ok_or("the hub is not connected")?;
            link.start_upload(flash)?;
            let saved: Vec<SavedItem> = items
                .iter()
                .filter_map(|(p, n, f)| keep_copy(p, n, *f))
                .collect();
            update_saved(|s| s.hub = saved);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_modes_make_full_frames() {
        let img = RgbaImage::from_pixel(100, 400, image::Rgba([255, 0, 0, 255]));
        for f in Fit::ALL {
            let v = fit_frame(&img, f);
            assert_eq!(v.len(), (W * H * 4) as usize);
        }
        // Fit leaves black bars at the sides of a tall image.
        let v = fit_frame(&img, Fit::Fit);
        assert_eq!(&v[..4], &[0, 0, 0, 255]);
        let mid = ((H / 2 * W + W / 2) * 4) as usize;
        assert_eq!(&v[mid..mid + 3], &[255, 0, 0]);
    }
}
