//! Skydimo LED strips: monitor ambilight kits, light bars and strips.
//!
//! Protocol from Skydimo's own controller plugins (MIT licensed,
//! github.com/Skydimo-Team/Controller.SkydimoDevice):
//!
//! - Serial (CH340 bridge, 1A86:7523, 115200 baud). The host sends `Moni-A`;
//!   the strip answers `SKxxxx[,serial bytes]` and a line end. A frame is
//!   `Ada` 0x00, the LED count (big-endian u16), then R G B per LED.
//! - HID (1A86:E316). 64-byte reports: 0x01, LED offset (u16 LE), 20 LEDs as
//!   G R B (60 bytes), CRC-8 (polynomial 0x07) of the first 63 bytes. A frame
//!   ends with 0x01 FF FF, the LED count (u16 LE), zeros and the CRC.
//!
//! Most models have a fixed layout (the model id says how many LEDs run along
//! each side of the monitor); the rest are plain strips whose length and shape
//! the user sets.

use super::{DeviceDesc, Driver, Led, Output, Shape};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

pub const BACKEND: &str = "Skydimo";
pub const VID: u16 = 0x1A86;
pub const PID_SERIAL: u16 = 0x7523;
pub const PID_HID: u16 = 0xE316;
/// The emulated strip from the Chroma emulator, which takes layouts too.
pub const EMULATED_KEY: &str = "emu:ambilight";

/// Monitor frame size on the device grid (a 16:9 screen, in key units).
pub const FRAME_W: f32 = 24.0;
pub const FRAME_H: f32 = 13.5;

/// How the LEDs run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StripShape {
    /// One straight strip.
    #[default]
    Strip,
    /// Up the left side, then down the right side.
    Sides,
    /// Up the right side, across the top, down the left side (no bottom).
    Frame3,
    /// As `Frame3`, then along the bottom from left to right.
    Frame4,
}

impl StripShape {
    pub const ALL: [StripShape; 4] = [StripShape::Strip, StripShape::Sides, StripShape::Frame3, StripShape::Frame4];
    pub fn label(self) -> &'static str {
        match self {
            StripShape::Strip => "Straight strip",
            StripShape::Sides => "Two sides",
            StripShape::Frame3 => "Three sides",
            StripShape::Frame4 => "All four sides",
        }
    }
    /// The names of the strip's runs, in the order the LEDs go.
    pub fn runs(self) -> &'static [&'static str] {
        match self {
            StripShape::Strip => &["LED"],
            StripShape::Sides => &["Left", "Right"],
            StripShape::Frame3 => &["Right", "Top", "Left"],
            StripShape::Frame4 => &["Right", "Top", "Left", "Bottom"],
        }
    }
}

/// A strip's shape and how many LEDs each run has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StripLayout {
    pub shape: StripShape,
    pub runs: [u32; 4],
}

impl Default for StripLayout {
    fn default() -> Self {
        StripLayout { shape: StripShape::Strip, runs: [60, 0, 0, 0] }
    }
}

pub const MAX_LEDS: u32 = 1024;

impl StripLayout {
    pub fn total(&self) -> u32 {
        self.runs.iter().take(self.shape.runs().len()).sum()
    }
    /// Packed for `Driver::resize` (which takes a list of number pairs).
    pub fn to_cfg(&self) -> Vec<(u32, u32)> {
        let k = StripShape::ALL.iter().position(|s| *s == self.shape).unwrap_or(0) as u32;
        std::iter::once((k, 0)).chain(self.runs.iter().map(|n| (*n, 0))).collect()
    }
    pub fn from_cfg(cfg: &[(u32, u32)]) -> Option<StripLayout> {
        let shape = *StripShape::ALL.get(cfg.first()?.0 as usize)?;
        let mut runs = [0; 4];
        for (r, c) in runs.iter_mut().zip(cfg.iter().skip(1)) {
            *r = c.0.min(MAX_LEDS);
        }
        Some(StripLayout { shape, runs })
    }
}

/// Models with a fixed layout, from Skydimo's own table.
const MODELS: &[(&str, StripShape, &[u32])] = &[
    ("SK0121", StripShape::Frame3, &[13, 25, 13]),
    ("SK0124", StripShape::Frame3, &[14, 26, 14]),
    ("SK0127", StripShape::Frame3, &[17, 31, 17]),
    ("SK0132", StripShape::Frame3, &[20, 37, 20]),
    ("SK0134", StripShape::Frame3, &[15, 41, 15]),
    ("SK0149", StripShape::Frame3, &[19, 69, 19]),
    ("SK0201", StripShape::Sides, &[20, 20]),
    ("SK0202", StripShape::Sides, &[30, 30]),
    ("SK0204", StripShape::Sides, &[25, 25]),
    ("SK0402", StripShape::Strip, &[72]),
    ("SK0403", StripShape::Strip, &[96]),
    ("SK0404", StripShape::Strip, &[144]),
    ("SK0801", StripShape::Strip, &[2]),
    ("SK0802", StripShape::Strip, &[18]),
    ("SK0803", StripShape::Strip, &[10]),
    ("SK0901", StripShape::Strip, &[14]),
    ("SK0E01", StripShape::Strip, &[16]),
    ("SK0F01", StripShape::Sides, &[29, 29]),
    ("SK0F02", StripShape::Sides, &[25, 25]),
    ("SK0H01", StripShape::Strip, &[2]),
    ("SK0H02", StripShape::Strip, &[4]),
    ("SK0K01", StripShape::Strip, &[120]),
    ("SK0K02", StripShape::Strip, &[15]),
    ("SK0L21", StripShape::Frame4, &[13, 25, 13, 25]),
    ("SK0L24", StripShape::Frame4, &[14, 26, 14, 26]),
    ("SK0L27", StripShape::Frame4, &[17, 31, 17, 31]),
    ("SK0L32", StripShape::Frame4, &[20, 37, 20, 37]),
    ("SK0L34", StripShape::Frame4, &[15, 41, 15, 41]),
    ("SKB124", StripShape::Frame4, &[18, 34, 18, 34]),
    ("SKB127", StripShape::Frame4, &[20, 41, 20, 41]),
    ("SKB132", StripShape::Frame4, &[25, 44, 25, 44]),
    ("SKB134", StripShape::Frame4, &[21, 50, 21, 50]),
    ("SK0M01", StripShape::Strip, &[24]),
    ("SK0N01", StripShape::Strip, &[256]),
    ("SK0N02", StripShape::Strip, &[1024]),
    ("SK0N03", StripShape::Strip, &[253]),
    ("SK0S01", StripShape::Strip, &[32]),
    ("SKA124", StripShape::Frame3, &[18, 34, 18]),
    ("SKA127", StripShape::Frame3, &[20, 41, 20]),
    ("SKA132", StripShape::Frame3, &[25, 45, 25]),
    ("SKA134", StripShape::Frame3, &[21, 51, 21]),
];

/// The model id in a device name ("Skydimo SK0L27" -> "SK0L27").
fn model_id(name: &str) -> String {
    let s = match name.find("Skydimo ") {
        Some(i) => &name[i + 8..],
        None => name,
    };
    s.trim().to_ascii_uppercase()
}

/// Every model with a fixed layout (for virtual devices).
pub fn models() -> impl Iterator<Item = (&'static str, StripLayout)> {
    MODELS.iter().map(|(id, shape, runs)| {
        let mut r = [0; 4];
        r[..runs.len()].copy_from_slice(runs);
        (*id, StripLayout { shape: *shape, runs: r })
    })
}

/// The fixed layout of a model, if it has one.
pub fn fixed_layout(name: &str) -> Option<StripLayout> {
    let id = model_id(name);
    let (_, shape, runs) = MODELS.iter().find(|(m, _, _)| *m == id)?;
    let mut r = [0; 4];
    r[..runs.len()].copy_from_slice(runs);
    Some(StripLayout { shape: *shape, runs: r })
}

/// Whether the device takes a user-set layout (an unknown model or the emulated strip).
pub fn takes_layout(desc: &DeviceDesc) -> bool {
    desc.key == EMULATED_KEY || (desc.backend == BACKEND && fixed_layout(&desc.name).is_none())
}

/// The layout a strip that takes one is drawn with: the saved one, else
/// the default (a 60-LED strip; the emulated kit starts as a 27" frame).
pub fn layout_for(desc: &DeviceDesc, saved: Option<&StripLayout>) -> StripLayout {
    match saved {
        Some(l) => l.clone(),
        None if desc.key == EMULATED_KEY => preview_layout(),
        None => StripLayout::default(),
    }
}

/// The LEDs of a layout, placed around a monitor of FRAME_W x FRAME_H as seen
/// from the front. Strips are one row.
pub fn leds(l: &StripLayout) -> Vec<Led> {
    let dot = |name: String, cx: f32, cy: f32| Led {
        shape: Shape::Dot,
        w: 0.45,
        ..Led::at(name, cx - 0.225, cy - 0.5)
    };
    let (w, h) = (FRAME_W, FRAME_H);
    let mut v = Vec::new();
    let names = l.shape.runs();
    for (run, name) in names.iter().enumerate() {
        let n = l.runs[run] as usize;
        for i in 0..n {
            let f = (i as f32 + 0.5) / n as f32;
            let (x, y) = match (l.shape, *name) {
                (StripShape::Strip, _) => (i as f32 * 0.6, 0.0),
                (StripShape::Sides, "Left") => (0.0, h * (1.0 - f)),
                (StripShape::Sides, _) => (w, h * f),
                (_, "Right") => (w, h * (1.0 - f)),
                (_, "Top") => (w * (1.0 - f), 0.0),
                (_, "Left") => (0.0, h * f),
                _ => (w * f, h),
            };
            v.push(dot(format!("{name} {}", i + 1), x, y));
        }
    }
    v
}

/// Whether LEDs form a monitor frame (drawn with a screen behind them).
pub fn is_frame(desc: &DeviceDesc) -> bool {
    !desc.leds.is_empty()
        && desc.leds.iter().all(|l| ["Left ", "Right ", "Top ", "Bottom "].iter().any(|p| l.name.starts_with(p)))
}

// ---------------------------------------------------------------------------
// Protocol

/// Serial frame: "Ada", 0, LED count (big-endian), RGB.
pub fn serial_frame(colors: &[Rgb]) -> Vec<u8> {
    let n = colors.len().min(u16::MAX as usize);
    let mut b = Vec::with_capacity(6 + n * 3);
    b.extend_from_slice(&[b'A', b'd', b'a', 0, (n >> 8) as u8, n as u8]);
    for c in &colors[..n] {
        b.extend_from_slice(&[c.r, c.g, c.b]);
    }
    b
}

/// CRC-8, polynomial 0x07, initial 0.
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &d in data {
        crc ^= d;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

/// HID reports for one frame: 20 LEDs (GRB) per report, then the end report.
pub fn hid_reports(colors: &[Rgb]) -> Vec<[u8; 64]> {
    let mut out = Vec::new();
    for (k, chunk) in colors.chunks(20).enumerate() {
        let off = k * 20;
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[1] = off as u8;
        r[2] = (off >> 8) as u8;
        for (i, c) in chunk.iter().enumerate() {
            r[3 + i * 3..6 + i * 3].copy_from_slice(&[c.g, c.r, c.b]);
        }
        r[63] = crc8(&r[..63]);
        out.push(r);
    }
    let n = colors.len();
    let mut e = [0u8; 64];
    e[..5].copy_from_slice(&[0x01, 0xFF, 0xFF, n as u8, (n >> 8) as u8]);
    e[63] = crc8(&e[..63]);
    out.push(e);
    out
}

/// Parse the answer to `Moni-A`: the model id and serial (hex).
pub fn parse_hello(resp: &[u8]) -> Option<(String, String)> {
    let end = resp.iter().rposition(|b| *b != b'\r' && *b != b'\n')? + 1;
    let resp = &resp[..end];
    if resp.len() < 6 || !resp[..2].eq_ignore_ascii_case(b"SK") {
        return None;
    }
    let model = String::from_utf8_lossy(&resp[..6]).to_ascii_uppercase();
    let serial = match resp.iter().position(|b| *b == b',') {
        Some(c) if c < 6 => return None,
        Some(c) => resp[c + 1..].iter().map(|b| format!("{b:02X}")).collect(),
        None => "000000".to_string(),
    };
    Some((model, serial))
}

// ---------------------------------------------------------------------------
// Finding strips

/// COM ports of CH340 bridges (Skydimo's serial strips use them; so do many
/// other gadgets, which is why each port is asked only once while plugged in).
fn ch340_ports() -> Vec<String> {
    let path = format!(r"SYSTEM\CurrentControlSet\Enum\USB\VID_{VID:04X}&PID_{PID_SERIAL:04X}");
    let Ok(k) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(path) else {
        return Vec::new();
    };
    let present = super::comport::present();
    k.enum_keys()
        .flatten()
        .filter_map(|inst| k.open_subkey(format!(r"{inst}\Device Parameters")).ok()?.get_value::<String, _>("PortName").ok())
        .filter(|p| present.contains(p))
        .collect()
}

/// Ports that answered something other than a Skydimo hello.
static NOT_SKYDIMO: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Serial strips to try: (key, COM port).
pub fn scan_serial() -> Vec<(String, String)> {
    let ports = ch340_ports();
    let mut g = NOT_SKYDIMO.lock().unwrap();
    let not = g.get_or_insert_with(HashSet::new);
    not.retain(|p| ports.contains(p));
    ports.into_iter().filter(|p| !not.contains(p)).map(|p| (format!("skydimo:{p}"), p)).collect()
}

/// HID strips: (key, path, name).
pub fn scan_hid(api: &HidApi) -> Vec<(String, std::ffi::CString, String)> {
    let mut seen = HashSet::new();
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID_HID)
        .filter(|d| seen.insert(d.serial_number().unwrap_or("").to_string() + &d.path().to_string_lossy()))
        .take(8)
        .map(|d| {
            let man = d.manufacturer_string().unwrap_or("").trim();
            let prod = d.product_string().unwrap_or("").trim();
            let name = match (man.is_empty(), prod.is_empty()) {
                (false, false) => format!("{man} {prod}"),
                (true, false) => prod.to_string(),
                (false, true) => man.to_string(),
                _ => "Skydimo LED strip".to_string(),
            };
            let serial = d.serial_number().filter(|s| !s.is_empty()).map(str::to_string);
            let key = match serial {
                Some(s) => format!("skydimo:hid:{s}"),
                None => format!("skydimo:hid:{}", d.path().to_string_lossy()),
            };
            (key, d.path().to_owned(), name)
        })
        .collect()
}

fn desc(key: &str, name: String, serial: Option<String>, layout: &StripLayout, fixed: bool, link: &str) -> DeviceDesc {
    let mut notes = vec![format!("Connected over {link}.")];
    if !fixed {
        notes.push("Set how the strip runs and how many LEDs it has under Strip layout.".into());
    }
    DeviceDesc {
        key: key.into(),
        name: if name.to_ascii_lowercase().starts_with("skydimo") { name } else { format!("Skydimo {name}") },
        vendor: "Skydimo".into(),
        backend: BACKEND,
        kind: ChromaKind::ChromaLink,
        leds: leds(layout),
        firmware: None,
        serial,
        notes,
        hw_modes: Vec::new(),
        argb_headers: 0,
    }
}

fn start_layout(name: &str, saved: Option<&StripLayout>) -> (StripLayout, bool) {
    match fixed_layout(name) {
        Some(l) => (l, true),
        None => (saved.cloned().unwrap_or_default(), false),
    }
}

/// Open a serial strip: ask who it is, then take it over.
pub fn open_serial(key: &str, port: &str, saved: Option<&StripLayout>) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let mut com = super::comport::Com::open(port, 115_200, 50).map_err(|e| format!("{port}: {e}"))?;
    let mut junk = [0u8; 256];
    while com.read(&mut junk).map(|n| n > 0).unwrap_or(false) {}
    com.write_all(b"Moni-A").map_err(|e| format!("{port}: {e}"))?;
    let mut resp = Vec::new();
    for _ in 0..10 {
        let mut buf = [0u8; 64];
        let n = com.read(&mut buf).unwrap_or(0);
        resp.extend_from_slice(&buf[..n]);
        if resp.len() >= 63 || resp.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
            break;
        }
    }
    let Some((model, serial)) = parse_hello(&resp) else {
        NOT_SKYDIMO.lock().unwrap().get_or_insert_with(HashSet::new).insert(port.to_string());
        return Err(format!("{port}: not a Skydimo strip"));
    };
    let name = format!("Skydimo {model}");
    let (layout, fixed) = start_layout(&name, saved);
    let d = desc(key, name, Some(serial), &layout, fixed, &format!("USB serial ({port})"));
    Ok((d, Box::new(Strip { link: Link::Serial(com), fixed, n: 0 })))
}

pub fn open_hid(api: &HidApi, key: &str, path: &std::ffi::CStr, name: &str, saved: Option<&StripLayout>) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    let serial = dev.get_serial_number_string().ok().flatten().filter(|s| !s.is_empty()).map(|s| match s.parse::<u64>() {
        Ok(v) => format!("{v:X}"),
        Err(_) => s,
    });
    let (layout, fixed) = start_layout(name, saved);
    let d = desc(key, name.to_string(), serial, &layout, fixed, "USB (HID)");
    Ok((d, Box::new(Strip { link: Link::Hid(dev), fixed, n: 0 })))
}

enum Link {
    Serial(super::comport::Com),
    Hid(HidDevice),
}

pub struct Strip {
    link: Link,
    fixed: bool,
    /// LEDs in the last frame (for the black frame on close).
    n: usize,
}

impl Driver for Strip {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        self.n = out.colors.len();
        match &mut self.link {
            Link::Serial(c) => c.write_all(&serial_frame(out.colors)).map_err(|e| e.to_string()),
            Link::Hid(d) => {
                for r in hid_reports(out.colors) {
                    d.write(&r).map_err(|e| e.to_string())?;
                }
                Ok(())
            }
        }
    }
    fn min_interval(&self) -> Duration {
        // 115200 baud moves ~11 kB/s: a 150-LED frame takes ~40 ms.
        Duration::from_millis(16)
    }
    fn keepalive(&self) -> Option<Duration> {
        // The strips go dark a few seconds after the last frame.
        Some(Duration::from_millis(1000))
    }
    fn resize(&mut self, cfg: &[super::aura::HeaderCfg]) -> Option<Vec<Led>> {
        if self.fixed {
            return None;
        }
        Some(leds(&StripLayout::from_cfg(cfg)?))
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        // Leave the strip dark rather than frozen on the last frame.
        let _ = match &mut self.link {
            Link::Serial(c) => c.write_all(&serial_frame(&vec![Rgb::BLACK; self.n])),
            Link::Hid(d) => hid_reports(&vec![Rgb::BLACK; self.n]).iter().try_for_each(|r| d.write(r).map(|_| ())).map_err(|e| std::io::Error::other(e.to_string())),
        };
    }
}

/// The emulated strip's driver: no hardware, but it takes layouts.
pub struct Preview;

impl Driver for Preview {
    fn write(&mut self, _out: &Output) -> Result<(), String> {
        Ok(())
    }
    fn resize(&mut self, cfg: &[super::aura::HeaderCfg]) -> Option<Vec<Led>> {
        Some(leds(&StripLayout::from_cfg(cfg)?))
    }
}

/// The emulated ambilight: a 27" four-sided kit.
pub fn preview_layout() -> StripLayout {
    fixed_layout("SK0L27").unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_frames() {
        let f = serial_frame(&[Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)]);
        assert_eq!(f, vec![b'A', b'd', b'a', 0, 0, 2, 1, 2, 3, 4, 5, 6]);
        assert_eq!(&serial_frame(&vec![Rgb::BLACK; 300])[4..6], &[1, 44]);
    }

    #[test]
    fn hid_reports_are_grb_with_crc() {
        let c: Vec<Rgb> = (0..25).map(|i| Rgb::new(i, 100, 200)).collect();
        let r = hid_reports(&c);
        assert_eq!(r.len(), 3);
        assert_eq!(&r[0][..6], &[1, 0, 0, 100, 0, 200]);
        assert_eq!(&r[1][..6], &[1, 20, 0, 100, 20, 200]);
        assert_eq!(&r[2][..5], &[1, 0xFF, 0xFF, 25, 0]);
        for x in &r {
            assert_eq!(x[63], crc8(&x[..63]));
        }
        // CRC-8/SMBUS check value.
        assert_eq!(crc8(b"123456789"), 0xF4);
    }

    #[test]
    fn hello() {
        assert_eq!(parse_hello(b"SK0L27\r\n"), Some(("SK0L27".into(), "000000".into())));
        assert_eq!(parse_hello(b"sk0127,\x01\xAB\n"), Some(("SK0127".into(), "01AB".into())));
        assert_eq!(parse_hello(b"OK\r\n"), None);
        assert_eq!(parse_hello(b""), None);
    }

    #[test]
    fn layouts() {
        let l = fixed_layout("Skydimo SK0L27").unwrap();
        assert_eq!(l.total(), 96);
        let v = leds(&l);
        assert_eq!(v.len(), 96);
        // Starts at the bottom of the right side, ends at the right of the bottom.
        let c = |l: &Led| (l.x + l.w / 2.0, l.y + 0.5);
        let (x, y) = c(&v[0]);
        assert!(x == FRAME_W && y > FRAME_H * 0.9);
        let (x, y) = c(&v[95]);
        assert!(x > FRAME_W * 0.9 && y == FRAME_H);
        assert_eq!(StripLayout::from_cfg(&l.to_cfg()), Some(l));
        assert!(fixed_layout("Skydimo SK0410").is_none());
        let sides = leds(&fixed_layout("SK0201").unwrap());
        assert_eq!(sides[0].name, "Left 1");
        assert!(c(&sides[0]).1 > c(&sides[19]).1, "left side runs upwards");
    }
}
