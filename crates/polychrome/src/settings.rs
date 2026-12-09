//! Persistent settings: `settings.json` next to the exe when that folder is
//! writable (portable), otherwise in %APPDATA%\Polychrome.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EffectKind {
    #[default]
    Static,
    Breathing,
    Spectrum,
    Wave,
    Wheel,
    Tidal,
    Ripple,
    Reactive,
    Starlight,
    Fire,
    AudioMeter,
    Ambient,
    /// Colour follows a temperature (cool to hot).
    Temperature,
    /// A lit band sweeping back and forth, blending two colours.
    Visor,
    /// Random bright flashes that decay.
    Lightning,
    /// A flowing plasma field across all devices.
    Plasma,
    /// Old per-LED painting; still rendered, no longer offered.
    Custom,
    Off,
}

/// What an effect's settings panel shows.
#[derive(Default)]
pub struct Params {
    /// One colour (Static) instead of an editable spectrum.
    pub single: bool,
    pub colors: Option<&'static str>,
    pub background: bool,
    pub speed: Option<&'static str>,
    pub size: Option<(&'static str, f32, f32)>,
    pub direction: Option<&'static str>,
    pub density: Option<&'static str>,
    pub spread: Option<&'static str>,
    pub reverse: Option<&'static str>,
    pub variants: &'static [&'static str],
    pub note: Option<&'static str>,
}

impl EffectKind {
    /// Offered in the effect picker (Synapse's list, minus Chroma Generate).
    pub const ALL: [EffectKind; 17] = [
        EffectKind::Static,
        EffectKind::Breathing,
        EffectKind::Spectrum,
        EffectKind::Wave,
        EffectKind::Wheel,
        EffectKind::Tidal,
        EffectKind::Ripple,
        EffectKind::Reactive,
        EffectKind::Starlight,
        EffectKind::Fire,
        EffectKind::Visor,
        EffectKind::Lightning,
        EffectKind::Plasma,
        EffectKind::AudioMeter,
        EffectKind::Ambient,
        EffectKind::Temperature,
        EffectKind::Off,
    ];
    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Static => "Static",
            EffectKind::Breathing => "Breathing",
            EffectKind::Spectrum => "Spectrum",
            EffectKind::Wave => "Wave",
            EffectKind::Wheel => "Wheel",
            EffectKind::Tidal => "Tidal",
            EffectKind::Ripple => "Ripple",
            EffectKind::Reactive => "Reactive",
            EffectKind::Starlight => "Starlight",
            EffectKind::Fire => "Fire",
            EffectKind::AudioMeter => "Audio meter",
            EffectKind::Ambient => "Ambient",
            EffectKind::Temperature => "Temperature",
            EffectKind::Visor => "Visor",
            EffectKind::Lightning => "Lightning",
            EffectKind::Plasma => "Plasma",
            EffectKind::Custom => "Per-LED",
            EffectKind::Off => "Off",
        }
    }
    pub fn params(self) -> Params {
        let p = Params::default();
        match self {
            EffectKind::Static => Params { single: true, colors: Some("Colour"), ..p },
            EffectKind::Breathing => Params {
                colors: Some("Colours (one per breath)"),
                background: true,
                speed: Some("Speed"),
                ..p
            },
            EffectKind::Spectrum => Params { colors: Some("Spectrum"), speed: Some("Speed"), ..p },
            EffectKind::Wave => Params {
                colors: Some("Spectrum"),
                speed: Some("Speed"),
                size: Some(("Wave length", 0.2, 4.0)),
                direction: Some("Direction"),
                ..p
            },
            EffectKind::Wheel => Params {
                colors: Some("Spectrum"),
                speed: Some("Speed"),
                size: Some(("Spokes", 1.0, 6.0)),
                reverse: Some("Counter-clockwise"),
                spread: Some("Spread"),
                variants: &["Whole device", "Each fan"],
                ..p
            },
            EffectKind::Tidal => Params {
                colors: Some("Spectrum"),
                speed: Some("Speed"),
                size: Some(("Ring size", 0.2, 4.0)),
                reverse: Some("Flow inwards"),
                ..p
            },
            EffectKind::Ripple => Params {
                colors: Some("Colours (one per key press)"),
                background: true,
                speed: Some("Speed"),
                size: Some(("Ring width", 0.3, 4.0)),
                note: Some("Rings spread from each key you press, across all devices."),
                ..p
            },
            EffectKind::Reactive => Params {
                colors: Some("Colours (one per key press)"),
                background: true,
                speed: Some("Fade speed"),
                size: Some(("Glow radius", 0.5, 6.0)),
                note: Some("Keys light up when pressed and fade out."),
                ..p
            },
            EffectKind::Starlight => Params {
                colors: Some("Star colours"),
                background: true,
                speed: Some("Speed"),
                density: Some("Stars"),
                ..p
            },
            EffectKind::Fire => Params {
                colors: Some("Flame colours (cold to hot)"),
                speed: Some("Speed"),
                size: Some(("Flame height", 0.3, 3.0)),
                direction: Some("Flames rise towards"),
                ..p
            },
            EffectKind::AudioMeter => Params {
                colors: Some("Meter colours (low to high)"),
                background: true,
                size: Some(("Sensitivity", 0.3, 4.0)),
                direction: Some("Fills towards"),
                note: Some("Follows whatever your speakers or headphones are playing."),
                ..p
            },
            EffectKind::Ambient => Params {
                speed: Some("Smoothing"),
                density: Some("Saturation"),
                size: Some(("Edge depth", 0.3, 3.0)),
                variants: &["Match screen", "Average colour", "Screen edges"],
                note: Some("Copies the colours on your main monitor. Screen edges is for strips behind a monitor (ambilight): each LED takes the colour near its edge of the screen. Exclusive-fullscreen games may show black; use borderless."),
                ..p
            },
            EffectKind::Visor => Params {
                colors: Some("Colours (the first two take turns leading)"),
                background: true,
                speed: Some("Speed"),
                size: Some(("Band width", 0.3, 4.0)),
                direction: Some("Sweeps along"),
                ..p
            },
            EffectKind::Lightning => Params {
                colors: Some("Flash colours"),
                background: true,
                speed: Some("Speed"),
                density: Some("Strikes"),
                variants: &["All at once", "Each LED"],
                ..p
            },
            EffectKind::Plasma => Params {
                colors: Some("Spectrum"),
                speed: Some("Speed"),
                size: Some(("Scale", 0.3, 4.0)),
                note: Some("One field flowing across every device on the grid."),
                ..p
            },
            EffectKind::Temperature => Params {
                colors: Some("Colours (cool to hot)"),
                background: true,
                direction: Some("Bar fills towards"),
                variants: &["Whole device", "Bar"],
                note: Some("The colour follows a temperature: the first colour at \"cool\", the last at \"hot\". Bar lights more LEDs as it gets hotter."),
                ..p
            },
            EffectKind::Custom => Params {
                single: true,
                colors: Some("Paint colour"),
                background: true,
                ..p
            },
            EffectKind::Off => p,
        }
    }
    /// Driven by key presses.
    pub fn uses_keys(self) -> bool {
        matches!(self, EffectKind::Ripple | EffectKind::Reactive)
    }
}

pub type Color = [u8; 3];

/// One ARGB header: how many LEDs, and how many fans they form (0 = strip).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub leds: u32,
    pub fans: u32,
    /// The product picked for this header (devices::argb_products), with
    /// how many are chained; `leds` / `fans` follow from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Header {
    pub fn new(leds: u32, fans: u32) -> Self {
        Header { leds, fans, product: None, count: 0 }
    }
}

/// Headers an Aura controller can have.
pub const MAX_HEADERS: usize = 8;

/// An effect laid behind the devices on the canvas. A device whose LEDs sit
/// mostly inside its box plays it: each LED takes the colour under it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Background {
    pub on: bool,
    pub fx: Fx,
    /// World box: x, y, width, height (key units). Zero width = not placed yet.
    pub rect: [f32; 4],
    /// Locked: the box can't be moved or resized; devices still drag over it.
    pub locked: bool,
}

impl Default for Background {
    fn default() -> Self {
        Background {
            on: false,
            fx: Fx { effect: EffectKind::Wave, ..Fx::default() },
            rect: [0.0; 4],
            locked: false,
        }
    }
}

impl Background {
    /// (x0, y0, x1, y1), when it is on and placed.
    pub fn frame(&self) -> Option<(f32, f32, f32, f32)> {
        let [x, y, w, h] = self.rect;
        (self.on && w > 0.0 && h > 0.0).then_some((x, y, x + w, y + h))
    }

    /// Whether a device with LEDs at `centres` (world) plays the background:
    /// more than half of them inside the box.
    pub fn covers(&self, centres: &[(f32, f32)]) -> bool {
        let Some((x0, y0, x1, y1)) = self.frame() else { return false };
        let inside = centres.iter().filter(|(x, y)| *x >= x0 && *x <= x1 && *y >= y0 && *y <= y1).count();
        !centres.is_empty() && inside * 2 > centres.len()
    }
}

/// A device's own effect, run by its firmware.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HwFx {
    pub mode: String,
    /// 0 = slowest, 1 = fastest.
    pub speed: f32,
    pub colors: Vec<Color>,
    /// LEDs (zones) running the effect the other way.
    pub reversed: Vec<String>,
}

pub const RAINBOW: &[Color] = &[
    [255, 0, 0],
    [255, 200, 0],
    [0, 255, 60],
    [0, 220, 255],
    [40, 60, 255],
    [220, 0, 255],
];
pub const FIRE: &[Color] = &[
    [0, 0, 0],
    [180, 10, 0],
    [255, 70, 0],
    [255, 170, 0],
    [255, 240, 140],
];
pub const METER: &[Color] = &[[0, 255, 60], [255, 220, 0], [255, 0, 0]];
pub const VISOR: &[Color] = &[[255, 0, 0], [0, 0, 255]];
pub const LIGHTNING: &[Color] = &[[235, 240, 255], [150, 170, 255], [200, 140, 255]];

/// Named colour sets for the spectrum editor.
pub const PRESETS: &[(&str, &[Color])] = &[
    ("Rainbow", RAINBOW),
    ("Fire", FIRE),
    ("Meter", METER),
    ("Ocean", &[[0, 40, 255], [0, 160, 255], [0, 255, 200], [0, 90, 160]]),
    ("Sunset", &[[255, 40, 0], [255, 0, 90], [140, 0, 255], [255, 140, 0]]),
    ("Aurora", &[[0, 255, 120], [0, 200, 255], [120, 0, 255], [0, 255, 200]]),
    ("Neon", &[[255, 0, 200], [0, 255, 255], [255, 255, 0]]),
    ("Ice", &[[255, 255, 255], [120, 200, 255], [0, 90, 255]]),
    ("Candy", &[[255, 120, 200], [160, 120, 255], [120, 230, 255], [255, 200, 120]]),
    ("Toxic", &[[120, 255, 0], [0, 255, 60], [220, 255, 0]]),
];

/// One effect and all its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fx {
    pub effect: EffectKind,
    /// The single colour (Static, and settings from before spectrums).
    pub color: Color,
    /// Background / unlit colour.
    pub color2: Color,
    /// The user's spectrum; empty means the effect's default.
    pub colors: Vec<Color>,
    pub speed: f32,
    /// Effect-specific scale (wave length, ring width, ...), 1 = default.
    pub size: f32,
    /// Degrees, 0 = right, 90 = down.
    pub direction: f32,
    /// 0..1 (stars, saturation).
    pub density: f32,
    pub reverse: bool,
    pub variant: u8,
    /// Share of the spectrum visible at once (Wheel), 0.05..1.
    pub spread: f32,
    /// Temperature effect: the sensor id ("" = the CPU) and the range
    /// mapped onto the colours, in °C.
    pub temp_sensor: String,
    pub temp_lo: f32,
    pub temp_hi: f32,
}

impl Default for Fx {
    fn default() -> Self {
        Fx {
            effect: EffectKind::Spectrum,
            color: [0, 200, 255],
            color2: [0, 0, 0],
            colors: Vec::new(),
            speed: 1.0,
            size: 1.0,
            direction: 0.0,
            density: 0.35,
            reverse: false,
            variant: 0,
            spread: 1.0,
            temp_sensor: String::new(),
            temp_lo: 40.0,
            temp_hi: 85.0,
        }
    }
}

impl Fx {
    /// The colours the effect uses.
    pub fn palette(&self) -> Vec<Color> {
        if !self.colors.is_empty() {
            return self.colors.clone();
        }
        match self.effect {
            EffectKind::Static
            | EffectKind::Breathing
            | EffectKind::Starlight
            | EffectKind::Reactive
            | EffectKind::Custom => vec![self.color],
            EffectKind::Fire => FIRE.to_vec(),
            EffectKind::AudioMeter | EffectKind::Temperature => METER.to_vec(),
            EffectKind::Visor => VISOR.to_vec(),
            EffectKind::Lightning => LIGHTNING.to_vec(),
            _ => RAINBOW.to_vec(),
        }
    }

    /// Switch effect. A spectrum that was just the old effect's default is
    /// replaced by the new effect's default.
    pub fn set_effect(&mut self, e: EffectKind) {
        if e == self.effect {
            return;
        }
        let first = self.palette()[0];
        let defaults = [RAINBOW, FIRE, METER, VISOR, LIGHTNING];
        let was_default = self.colors.is_empty()
            || defaults.iter().any(|d| self.colors == d.to_vec())
            || self.colors.len() == 1;
        self.effect = e;
        if matches!(e, EffectKind::Fire | EffectKind::AudioMeter | EffectKind::Temperature)
            && !(180.0..360.0).contains(&self.direction)
        {
            self.direction = 270.0;
        }
        if was_default {
            self.colors.clear();
            self.color = first;
        }
        if e.params().single {
            self.colors = vec![self.palette()[0]];
        }
    }
}

/// A group of LEDs with its own effect, drawn over the device's effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Zone {
    pub name: String,
    pub leds: Vec<String>,
    pub fx: Fx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GameMode {
    /// Games never touch this device.
    Off,
    /// The device's own Chroma category; if no game drives it, mirror the
    /// keyboard frame (most games only light keyboards).
    #[default]
    Auto,
    /// Always mirror what games show on the keyboard.
    MirrorKeyboard,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSettings {
    /// When false Polychrome leaves the device alone entirely.
    pub enabled: bool,
    pub games: GameMode,
    #[serde(flatten)]
    pub fx: Fx,
    /// LED groups with their own effects (later zones win).
    pub zones: Vec<Zone>,
    pub brightness: f32,
    /// Per-LED colours for the "Per-LED" effect, by LED name.
    pub custom: BTreeMap<String, [u8; 3]>,
    /// LEDs per addressable header (Aura).
    pub zone_leds: u32,
    /// Per ARGB header: LED count and shape (Aura). Missing headers use
    /// `zone_leds` as a strip.
    pub headers: Vec<Header>,
    /// A built-in device effect (OpenRGB mode) instead of Polychrome's own.
    pub hw: Option<HwFx>,
    /// Where the device sits on the layout canvas (assigned on first sight).
    pub place: Option<crate::layout::Placement>,
    /// User-moved LED centres in device-local units, by LED name.
    pub led_pos: BTreeMap<String, [f32; 2]>,
    /// How a Skydimo strip without a fixed layout runs (None = 60-LED strip).
    pub strip: Option<crate::devices::skydimo::StripLayout>,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        DeviceSettings {
            enabled: true,
            games: GameMode::Auto,
            fx: Fx::default(),
            zones: Vec::new(),
            brightness: 1.0,
            custom: BTreeMap::new(),
            zone_leds: crate::devices::aura::DEFAULT_HEADER_LEDS,
            headers: Vec::new(),
            hw: None,
            place: None,
            led_pos: BTreeMap::new(),
            strip: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub devices: BTreeMap<String, DeviceSettings>,
    pub close_to_tray: bool,
    pub openrgb: bool,
    pub openrgb_port: u16,
    /// Set once the bundled OpenRGB was moved off 6742, which Polychrome's own
    /// OpenRGB SDK server now answers.
    #[serde(default)] // missing in old files: false, not Settings::default()
    pub openrgb_port_moved: bool,
    /// Folders where the game bridge DLL was installed.
    pub bridge_installs: Vec<String>,
    /// Master brightness for everything.
    pub master_brightness: f32,
    /// Colour lists the user saved, by name.
    pub saved_spectra: Vec<(String, Vec<Color>)>,
    /// No longer used (the virtual device list was in the side panel); kept so
    /// older settings files still load.
    pub emulator: bool,
    /// Virtual devices on the grid (ids from `devices::demo`: `VIRTUAL`, `hardware`).
    pub emulated: Vec<String>,
    /// Fan curves and links.
    pub fans: crate::fans::FanSettings,
    /// The drifting colour glow behind the window (off: a plain dark background).
    pub animated_backdrop: bool,
    /// The background effect on the Devices canvas: devices placed over it
    /// play the colour under each LED.
    pub background: Background,
    /// The desktop wallpaper as an RGB grid (RGB Wallpaper over UDP).
    pub wallpaper: crate::devices::wallpaper::WallpaperCfg,
    /// Answer games on iCUE's pipes (CUE SDK 2/3) while iCUE isn't running.
    pub icue_pipes: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            devices: BTreeMap::new(),
            close_to_tray: true,
            animated_backdrop: false,
            openrgb: true,
            openrgb_port: crate::devices::openrgb::PORT,
            openrgb_port_moved: true,
            bridge_installs: Vec::new(),
            master_brightness: 1.0,
            saved_spectra: Vec::new(),
            emulator: false,
            emulated: Vec::new(),
            fans: Default::default(),
            background: Background::default(),
            wallpaper: Default::default(),
            icue_pipes: true,
        }
    }
}

impl DeviceSettings {
    /// (LEDs, fans) for every possible ARGB header.
    pub fn header_cfg(&self) -> Vec<(u32, u32)> {
        (0..MAX_HEADERS)
            .map(|i| match self.headers.get(i) {
                Some(h) => (h.leds, h.fans),
                None => (self.zone_leds, 0),
            })
            .collect()
    }
}

impl Settings {
    pub fn device(&mut self, key: &str) -> &mut DeviceSettings {
        self.devices.entry(key.to_string()).or_default()
    }

    pub fn device_or_default(&self, key: &str) -> DeviceSettings {
        self.devices.get(key).cloned().unwrap_or_default()
    }

    pub fn load() -> Settings {
        let p = path();
        let Ok(text) = std::fs::read_to_string(&p) else {
            return Settings::default();
        };
        match serde_json::from_str::<Settings>(text.trim_start_matches('\u{feff}')) {
            Ok(mut s) => {
                if !s.openrgb_port_moved {
                    // Older files lack the flag (serde default false).
                    if s.openrgb_port == crate::openrgb_server::PORT {
                        s.openrgb_port = crate::devices::openrgb::PORT;
                        log::info!("bundled OpenRGB moved to port {}", s.openrgb_port);
                    }
                    s.openrgb_port_moved = true;
                    s.save();
                }
                s
            }
            Err(e) => {
                // Keep the unreadable file rather than saving defaults over it.
                let bad = p.with_extension("json.unreadable");
                let _ = std::fs::copy(&p, &bad);
                log::warn!("settings.json could not be read ({e}); a copy was kept as {}", bad.display());
                Settings::default()
            }
        }
    }

    pub fn save(&self) {
        if std::env::var_os("POLYCHROME_NO_SAVE").is_some() {
            return;
        }
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }
}

/// Folder holding settings and the log.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("POLYCHROME_DATA") {
        return PathBuf::from(d);
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        // Portable when the exe folder is writable (and not a cargo target dir).
        let probe = dir.join(".polychrome-write-test");
        let in_target = dir.components().any(|c| c.as_os_str() == "target");
        if !in_target && std::fs::write(&probe, b"").is_ok() {
            let _ = std::fs::remove_file(&probe);
            return dir;
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Polychrome")
}

fn path() -> PathBuf {
    data_dir().join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_openrgb_leaves_the_sdk_port() {
        let dir = std::env::temp_dir().join(format!("polychrome-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("POLYCHROME_DATA", &dir);
        std::fs::write(dir.join("settings.json"), r#"{"openrgb_port":6742}"#).unwrap();
        assert_eq!(Settings::load().openrgb_port, crate::devices::openrgb::PORT);
        // A port chosen after the move is kept, even 6742.
        std::fs::write(dir.join("settings.json"), r#"{"openrgb_port":6742,"openrgb_port_moved":true}"#).unwrap();
        assert_eq!(Settings::load().openrgb_port, 6742);
        std::fs::write(dir.join("settings.json"), r#"{"openrgb_port":7000}"#).unwrap();
        assert_eq!(Settings::load().openrgb_port, 7000);
        std::env::remove_var("POLYCHROME_DATA");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_settings_from_before_zones() {
        let old = r#"{"devices":{"k":{"enabled":true,"games":"Auto","effect":"Breathing","color":[1,2,3],"color2":[4,5,6],"speed":2.0,"brightness":0.5,"custom":{},"zone_leds":30,"place":null,"led_pos":{}}}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        let d = &s.devices["k"];
        assert_eq!(d.fx.effect, EffectKind::Breathing);
        assert_eq!(d.fx.palette(), vec![[1, 2, 3]]);
        assert_eq!(d.fx.color2, [4, 5, 6]);
        assert_eq!(d.fx.speed, 2.0);
        assert_eq!(d.brightness, 0.5);
        assert!(d.zones.is_empty());
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.devices["k"].fx, d.fx);
    }
}
