//! Your desktop wallpaper as an RGB device: a grid of LEDs streamed over UDP
//! to RGB Wallpaper (github.com/qiangqiang101/RGB-Wallpaper, MIT), which runs
//! as a Wallpaper Engine or Lively Wallpaper wallpaper and draws the grid.
//! It is the receiver the OpenRGB Wallpaper Engine plugin talks to; Polychrome
//! speaks the same wire format itself, so no OpenRGB plugin is needed.
//!
//! Wire format (UDP, default port 8133), as RGB Wallpaper reads it:
//! - Settings: `01`, aspect, size, idle effect, show FPS, blur, LED shape,
//!   corner radius, padding, FPS, cover stretch, CPU pause, background RGB,
//!   idle RGB, cover length, cover image URL or path (UTF-8).
//! - Colours: `00`, packet index, packet count, then RGB triplets, at most
//!   480 LEDs per packet; the receiver joins them and draws on the last one.
//!   Row-major, top-left first. Packets under 8 bytes are ignored.
//!
//! When colours stop coming the wallpaper plays its idle effect.

use super::{DeviceDesc, Driver, Led, Output, Shape};
use chroma_types::ChromaKind;
use serde::{Deserialize, Serialize};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

pub const BACKEND: &str = "Wallpaper";
pub const DEFAULT_PORT: u16 = 8133;
const MAX_LEDS_PER_PACKET: usize = 480;
/// Canvas size of the grid's longer side, in key units.
const CANVAS_SPAN: f32 = 24.0;

/// Aspect ratios in the receiver's order (landscape, then portrait).
pub const ASPECTS: [&str; 7] = ["4:3", "5:4", "16:9", "16:10", "21:9", "32:9", "4:1"];
/// Grid sizes in the receiver's order.
pub const SIZES: [&str; 4] = ["Small", "Normal", "Large", "Extra large"];
/// Idle effects (when Polychrome stops sending), in the receiver's order.
pub const IDLE: [&str; 13] = [
    "Solid colour", "Aurora", "Breathing", "Rainbow left", "Rainbow right", "Neon left", "Neon right",
    "Sunset left", "Sunset right", "Audio party", "Rainbow cycle", "Rainbow pinwheel", "Fire",
];
pub const SHAPES: [&str; 3] = ["Square", "Rounded", "Sphere"];
pub const STRETCH: [&str; 4] = ["None", "Fill", "Fit", "Fill and crop"];

/// Columns and rows of the landscape grid for an aspect and size.
const GRIDS: [[(u32, u32); 4]; 7] = [
    [(8, 6), (16, 12), (32, 24), (64, 48)],      // 4:3
    [(10, 8), (20, 16), (40, 32), (80, 64)],     // 5:4
    [(32, 18), (48, 27), (64, 36), (128, 72)],   // 16:9
    [(32, 20), (48, 30), (64, 40), (128, 80)],   // 16:10
    [(42, 18), (63, 27), (84, 36), (168, 72)],   // 21:9
    [(64, 18), (96, 27), (128, 36), (256, 72)],  // 32:9
    [(8, 2), (16, 4), (32, 8), (64, 16)],        // 4:1
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperCfg {
    pub on: bool,
    pub host: String,
    pub port: u16,
    /// Index into `ASPECTS`.
    pub aspect: u8,
    pub portrait: bool,
    /// Index into `SIZES`.
    pub size: u8,
    /// Index into `SHAPES`.
    pub shape: u8,
    pub radius: u8,
    pub padding: u8,
    pub blur: u8,
    pub background: [u8; 3],
    /// Index into `IDLE`.
    pub idle: u8,
    pub idle_color: [u8; 3],
    /// Image drawn over the grid (URL or file path); empty = none.
    pub cover: String,
    /// Index into `STRETCH`.
    pub stretch: u8,
    pub show_fps: bool,
}

impl Default for WallpaperCfg {
    fn default() -> Self {
        WallpaperCfg {
            on: false,
            host: "127.0.0.1".into(),
            port: DEFAULT_PORT,
            aspect: 2,
            portrait: false,
            size: 1,
            shape: 1,
            radius: 4,
            padding: 2,
            blur: 0,
            background: [0, 0, 0],
            idle: 1,
            idle_color: [0, 155, 222],
            cover: String::new(),
            stretch: 2,
            show_fps: false,
        }
    }
}

impl WallpaperCfg {
    /// (columns, rows) of the LED grid.
    pub fn grid(&self) -> (u32, u32) {
        let (w, h) = GRIDS[(self.aspect as usize).min(GRIDS.len() - 1)][(self.size as usize).min(3)];
        if self.portrait {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// The receiver's matrix type: landscape/portrait pairs per aspect.
    fn matrix_type(&self) -> u8 {
        (self.aspect.min(ASPECTS.len() as u8 - 1)) * 2 + self.portrait as u8
    }

    pub fn key(&self) -> String {
        format!("wallpaper:{}", self.port)
    }

    pub fn settings_packet(&self) -> Vec<u8> {
        let cover = self.cover.trim().as_bytes();
        let cover = &cover[..cover.len().min(255)];
        let mut p = vec![
            0x01,
            self.matrix_type(),
            self.size.min(3),
            self.idle.min(IDLE.len() as u8 - 1),
            self.show_fps as u8,
            self.blur,
            self.shape.min(2),
            self.radius,
            self.padding,
            60,
            self.stretch.min(3),
            0,
        ];
        p.extend_from_slice(&self.background);
        p.extend_from_slice(&self.idle_color);
        p.push(cover.len() as u8);
        p.extend_from_slice(cover);
        p
    }
}

/// Colour packets for one frame (RGB triplets, row-major).
pub fn colour_packets(rgb: &[u8]) -> Vec<Vec<u8>> {
    let chunk = MAX_LEDS_PER_PACKET * 3;
    let n = rgb.len().div_ceil(chunk).max(1);
    (0..n)
        .map(|i| {
            let part = &rgb[(i * chunk).min(rgb.len())..((i + 1) * chunk).min(rgb.len())];
            let mut p = Vec::with_capacity(3 + part.len());
            p.extend_from_slice(&[0x00, i as u8, n as u8]);
            p.extend_from_slice(part);
            p
        })
        .collect()
}

pub fn desc(cfg: &WallpaperCfg) -> DeviceDesc {
    let (w, h) = cfg.grid();
    let step = CANVAS_SPAN / w.max(h) as f32;
    let mut leds = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            leds.push(Led {
                w: step,
                shape: Shape::Dot,
                // Dots are centred at y + 0.5; shift so rows sit `step` apart.
                ..Led::at(format!("LED {},{}", x + 1, y + 1), x as f32 * step, y as f32 * step - 0.5 + step / 2.0)
            });
        }
    }
    DeviceDesc {
        key: cfg.key(),
        name: "Wallpaper".into(),
        vendor: "RGB Wallpaper".into(),
        backend: BACKEND,
        kind: ChromaKind::ChromaLink,
        leds,
        firmware: None,
        serial: None,
        notes: vec![format!(
            "{w} × {h} grid sent to RGB Wallpaper on {}:{}. Run RGB Wallpaper in Wallpaper Engine or Lively Wallpaper.",
            cfg.host, cfg.port
        )],
        hw_modes: Vec::new(),
        argb_headers: 0,
    }
}

pub struct Wallpaper {
    sock: Option<UdpSocket>,
    cfg: WallpaperCfg,
    settings_sent: Option<Instant>,
}

impl Wallpaper {
    pub fn new(cfg: &WallpaperCfg) -> Self {
        Wallpaper { sock: UdpSocket::bind(("0.0.0.0", 0)).ok(), cfg: cfg.clone(), settings_sent: None }
    }

    fn send(&self, data: &[u8]) -> Result<(), String> {
        let s = self.sock.as_ref().ok_or("no UDP socket")?;
        s.send_to(data, (self.cfg.host.as_str(), self.cfg.port)).map(|_| ()).map_err(|e| e.to_string())
    }
}

impl Driver for Wallpaper {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        // Settings now and then too, in case the wallpaper restarted.
        if self.settings_sent.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
            self.send(&self.cfg.settings_packet())?;
            self.settings_sent = Some(Instant::now());
        }
        let rgb: Vec<u8> = out.colors.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
        for p in colour_packets(&rgb) {
            self.send(&p)?;
        }
        Ok(())
    }
    fn min_interval(&self) -> Duration {
        Duration::from_millis(16)
    }
    fn keepalive(&self) -> Option<Duration> {
        // The wallpaper falls back to its idle effect when frames stop.
        Some(Duration::from_millis(500))
    }
    fn resumed(&mut self) {
        self.settings_sent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_and_packets() {
        let mut c = WallpaperCfg::default();
        assert_eq!(c.grid(), (48, 27));
        c.portrait = true;
        assert_eq!(c.grid(), (27, 48));
        assert_eq!(c.matrix_type(), 5); // 16:9 portrait
        c.portrait = false;
        let d = desc(&c);
        assert_eq!(d.leds.len(), 48 * 27);
        assert_eq!(d.leds[49].name, "LED 2,2");

        c.cover = "C:/x.png".into();
        let s = c.settings_packet();
        assert_eq!(s[0], 1);
        assert_eq!(&s[1..4], &[4, 1, 1]);
        assert_eq!(&s[12..18], &[0, 0, 0, 0, 155, 222]);
        assert_eq!(s[18] as usize, 8);
        assert_eq!(&s[19..], b"C:/x.png");

        let rgb = vec![7u8; 1296 * 3];
        let p = colour_packets(&rgb);
        assert_eq!(p.len(), 3);
        assert_eq!(&p[2][..3], &[0, 2, 3]);
        assert_eq!(p.iter().map(|p| p.len() - 3).sum::<usize>(), rgb.len());
    }
}
