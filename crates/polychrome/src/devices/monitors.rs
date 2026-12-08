//! Monitors with their own lighting that Polychrome drives itself (the
//! others go through the bundled OpenRGB).
//!
//! * Alienware AW3821DW / AW3423DW / AW3420DW and other pre-"F" Alienware
//!   monitors (VID 187C, PIDs 10xx, vendor collection FF00). 65-byte output
//!   reports padded with 0xFF, the AlienFX "v6" protocol documented by the
//!   AlienFX SDK (T-Troll, used by Project Aurora):
//!     reset:  95 00 00 00
//!     colour: 92 37 0A 00 | 51 87 D0 04 mask R G B brightness(0..64) check
//!   where mask has one bit per zone and check = R^G^B^mask^8.
//! * LG UltraGear 38GL950G (043E:9A57), "Sphere Lighting": the same framed
//!   protocol as the 27GN950. Commands are `53 43 <cmd> <args> <xor> 45 44`
//!   ("SC" .. "ED"); direct mode takes all 48 ring LEDs in one 153-byte
//!   message split over three 64-byte reports. A colour channel of 0 can
//!   hang the monitor's controller, so every channel is sent as at least 1.
//! * ASUS ROG Swift PG43UQ (0B05:1931): one logo light, set with 8-byte
//!   feature reports `03 02 A1 80 <register> <value> 00 00`; registers 20,
//!   30 and A0 enable it, 00/01/02 hold red, blue and green.
//!
//! None of these were tested on real monitors.

use super::{DeviceDesc, Driver, Hint, Led, Output, Shape};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::ffi::{CStr, CString};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    AlienFx,
    LgSphere,
    AsusLogo,
}

#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub vid: u16,
    pub pid: u16,
    pub name: &'static str,
    pub proto: Proto,
}

pub const ALIENWARE_VID: u16 = 0x187C;
pub const LG_VID: u16 = 0x043E;
pub const ASUS_VID: u16 = 0x0B05;
pub const PG43UQ_PID: u16 = 0x1931;
pub const LG_38GL950G_PID: u16 = 0x9A57;

/// Models known by name. Other Alienware monitors in the 10xx range are
/// driven too, as "Alienware monitor".
pub const MODELS: &[Model] = &[
    Model { vid: ALIENWARE_VID, pid: 0x1008, name: "Alienware AW3821DW", proto: Proto::AlienFx },
    Model { vid: ALIENWARE_VID, pid: 0x100B, name: "Alienware AW3423DW / AW3420DW", proto: Proto::AlienFx },
    Model { vid: LG_VID, pid: LG_38GL950G_PID, name: "LG UltraGear 38GL950G", proto: Proto::LgSphere },
    Model { vid: ASUS_VID, pid: PG43UQ_PID, name: "ASUS ROG Swift PG43UQ", proto: Proto::AsusLogo },
];

/// The newer "F" Alienware monitors, which use another protocol and are
/// driven through OpenRGB.
const ALIENWARE_OPENRGB: &[u16] = &[0x100E, 0x1013];

pub fn model(vid: u16, pid: u16) -> Option<Model> {
    if let Some(m) = MODELS.iter().find(|m| m.vid == vid && m.pid == pid) {
        return Some(*m);
    }
    (vid == ALIENWARE_VID && (0x1000..=0x10FF).contains(&pid) && !ALIENWARE_OPENRGB.contains(&pid))
        .then_some(Model { vid, pid, name: "Alienware monitor", proto: Proto::AlienFx })
}

pub fn drives(vid: u16, pid: u16) -> bool {
    model(vid, pid).is_some()
}

pub fn key(m: &Model) -> String {
    format!("mon:{:04X}:{:04X}", m.vid, m.pid)
}

/// Model for a `mon:VVVV:PPPP` key.
pub fn from_key(key: &str) -> Option<Model> {
    let mut f = key.strip_prefix("mon:")?.split(':');
    let vid = u16::from_str_radix(f.next()?, 16).ok()?;
    let pid = u16::from_str_radix(f.next()?, 16).ok()?;
    model(vid, pid)
}

/// The LEDs a model shows on the canvas.
pub fn leds(m: &Model) -> Vec<Led> {
    match m.proto {
        Proto::AlienFx => {
            // One bit per zone; where each zone sits differs between models.
            let names = ["Back", "Stand", "Logo", "Power button"];
            names
                .iter()
                .enumerate()
                .map(|(i, n)| Led {
                    w: if i == 3 { 0.6 } else { 1.0 },
                    shape: if i == 3 { Shape::Dot } else { Shape::Square },
                    ..Led::at(*n, i as f32 * 1.3, 0.0)
                })
                .collect()
        }
        Proto::LgSphere => {
            // A ring on the back, from the top going anticlockwise (as seen
            // from behind the monitor, the way the LEDs are numbered).
            (0..LG_LEDS)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 - i as f32 / LG_LEDS as f32 * std::f32::consts::TAU;
                    Led {
                        w: 0.4,
                        shape: Shape::Dot,
                        ..Led::at(format!("LED {}", i + 1), 3.0 + a.cos() * 3.0, 3.0 + a.sin() * 3.0)
                    }
                })
                .collect()
        }
        Proto::AsusLogo => vec![Led { shape: Shape::Logo, w: 1.5, ..Led::at("Logo", 0.0, 0.0) }],
    }
}

pub fn scan(api: &HidApi) -> Vec<(String, CString, Model)> {
    let mut out: Vec<(String, CString, Model)> = Vec::new();
    for d in api.device_list() {
        let Some(m) = model(d.vendor_id(), d.product_id()) else { continue };
        let ok = match m.proto {
            Proto::AlienFx => d.usage_page() == 0xFF00,
            Proto::LgSphere => matches!(d.usage_page(), 0xFF00 | 0xFF01),
            Proto::AsusLogo => matches!(d.interface_number(), -1 | 0),
        };
        let k = key(&m);
        if ok && !out.iter().any(|(x, _, _)| *x == k) {
            out.push((k, d.path().to_owned(), m));
        }
    }
    out
}

pub fn open(api: &HidApi, path: &CStr, m: Model) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    let serial = dev.get_serial_number_string().ok().flatten().filter(|s| !s.trim().is_empty());
    let (backend, driver): (&'static str, Box<dyn Driver>) = match m.proto {
        Proto::AlienFx => {
            let mut d = AlienFx { dev, last: [None; 4] };
            d.send(&alienfx_reset())?;
            ("AlienFX", Box::new(d))
        }
        Proto::LgSphere => ("LG UltraGear", Box::new(LgSphere { dev, ready: false })),
        Proto::AsusLogo => ("ASUS Aura monitor", Box::new(AsusLogo { dev, ready: false, last: None })),
    };
    let desc = DeviceDesc {
        key: key(&m),
        name: m.name.into(),
        vendor: m.name.split_whitespace().next().unwrap_or("").into(),
        backend,
        kind: ChromaKind::ChromaLink,
        leds: leds(&m),
        firmware: None,
        serial,
        notes: vec![UNTESTED.into()],
        hw_modes: Vec::new(),
        argb_headers: 0,
    };
    Ok((desc, driver))
}

pub const UNTESTED: &str = "Untested: written from published protocol notes, not tried on this monitor yet. The monitor's USB upstream cable must be plugged into the PC.";

// ---- Alienware (AlienFX v6) ----

const AFX_LEN: usize = 65;
const AFX_BRIGHTNESS: u8 = 0x64;

fn alienfx_reset() -> [u8; AFX_LEN] {
    let mut b = [0xFFu8; AFX_LEN];
    b[..5].copy_from_slice(&[0, 0x95, 0, 0, 0]);
    b
}

pub fn alienfx_color(mask: u8, c: Rgb) -> [u8; AFX_LEN] {
    let mut b = [0xFFu8; AFX_LEN];
    let check = c.r ^ c.g ^ c.b ^ mask ^ 8;
    b[..15].copy_from_slice(&[
        0, 0x92, 0x37, 0x0A, 0x00, 0x51, 0x87, 0xD0, 0x04, mask, c.r, c.g, c.b, AFX_BRIGHTNESS, check,
    ]);
    b
}

struct AlienFx {
    dev: HidDevice,
    last: [Option<Rgb>; 4],
}

impl AlienFx {
    fn send(&mut self, b: &[u8]) -> Result<(), String> {
        self.dev.write(b).map(|_| ()).map_err(|e| e.to_string())
    }
}

impl Driver for AlienFx {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        // Zones with the same colour share one report (the mask takes several bits).
        let mut todo: Vec<(u8, Rgb)> = Vec::new();
        for i in 0..4 {
            let c = out.colors.get(i).copied().unwrap_or_default();
            if self.last[i] == Some(c) {
                continue;
            }
            match todo.iter_mut().find(|(_, x)| *x == c) {
                Some((m, _)) => *m |= 1 << i,
                None => todo.push((1 << i, c)),
            }
        }
        for (mask, c) in todo {
            self.send(&alienfx_color(mask, c))?;
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    self.last[i] = Some(c);
                }
            }
        }
        Ok(())
    }

    fn min_interval(&self) -> Duration {
        Duration::from_millis(80)
    }

    fn keepalive(&self) -> Option<Duration> {
        None
    }

    fn resumed(&mut self) {
        self.last = [None; 4];
        let _ = self.send(&alienfx_reset());
    }
}

// ---- LG UltraGear (Sphere Lighting) ----

pub const LG_LEDS: usize = 48;

fn xor(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, x| a ^ x)
}

/// A short framed command as one 65-byte report.
pub fn lg_command(cmd: u8, args: &[u8]) -> [u8; 65] {
    let mut body = vec![0x53, 0x43, cmd];
    body.extend_from_slice(args);
    body.push(xor(&body));
    body.extend_from_slice(&[0x45, 0x44]);
    let mut r = [0u8; 65];
    r[1..1 + body.len()].copy_from_slice(&body);
    r
}

fn lg_power(on: bool) -> [u8; 65] {
    lg_command(0xCF, &[0x02, 0x02, if on { 0x01 } else { 0x02 }, 0x00])
}

fn lg_direct_mode() -> [u8; 65] {
    lg_command(0xCA, &[0x02, 0x02, 0x03, 0x08])
}

/// All 48 colours, as the three reports that carry them.
pub fn lg_frame(colors: &[Rgb]) -> [[u8; 65]; 3] {
    let mut body = vec![0x53, 0x43, 0xC1, 0x02, 0x91, 0x00];
    for i in 0..LG_LEDS {
        let c = colors.get(i).copied().unwrap_or_default();
        body.extend([c.r.max(1), c.g.max(1), c.b.max(1)]);
    }
    body.push(xor(&body));
    body.extend_from_slice(&[0x45, 0x44]);
    let mut out = [[0u8; 65]; 3];
    for (i, chunk) in body.chunks(64).enumerate() {
        out[i][1..1 + chunk.len()].copy_from_slice(chunk);
    }
    out
}

struct LgSphere {
    dev: HidDevice,
    ready: bool,
}

impl LgSphere {
    fn send(&self, b: &[u8]) -> Result<(), String> {
        self.dev.write(b).map(|_| ()).map_err(|e| e.to_string())
    }
}

impl Driver for LgSphere {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        if out.hint == Hint::Off {
            self.ready = false;
            return self.send(&lg_power(false));
        }
        if !self.ready {
            self.send(&lg_power(true))?;
            self.send(&lg_direct_mode())?;
            self.ready = true;
        }
        for r in lg_frame(out.colors) {
            self.send(&r)?;
        }
        Ok(())
    }

    fn min_interval(&self) -> Duration {
        Duration::from_millis(50)
    }

    fn resumed(&mut self) {
        self.ready = false;
    }
}

// ---- ASUS ROG Swift PG43UQ ----

pub fn asus_reg(reg: u8, value: u8) -> [u8; 8] {
    [0x03, 0x02, 0xA1, 0x80, reg, value, 0x00, 0x00]
}

struct AsusLogo {
    dev: HidDevice,
    ready: bool,
    last: Option<Rgb>,
}

impl AsusLogo {
    fn set(&self, reg: u8, value: u8) -> Result<(), String> {
        self.dev.send_feature_report(&asus_reg(reg, value)).map_err(|e| e.to_string())
    }
}

impl Driver for AsusLogo {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let c = out.colors.first().copied().unwrap_or_default();
        if !self.ready {
            for reg in [0x20, 0x30, 0xA0] {
                self.set(reg, 1)?;
            }
            self.ready = true;
        }
        if self.last == Some(c) {
            return Ok(());
        }
        // Red, blue, green: the registers are in that order.
        self.set(0x00, c.r)?;
        self.set(0x01, c.b)?;
        self.set(0x02, c.g)?;
        self.last = Some(c);
        Ok(())
    }

    fn min_interval(&self) -> Duration {
        Duration::from_millis(50)
    }

    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(5))
    }

    fn resumed(&mut self) {
        self.ready = false;
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lg_direct_mode_matches_capture() {
        // The direct-mode command as published for the 38GL950G.
        let r = lg_direct_mode();
        assert_eq!(&r[..11], &[0x00, 0x53, 0x43, 0xCA, 0x02, 0x02, 0x03, 0x08, 0xD1, 0x45, 0x44]);
    }

    #[test]
    fn lg_frame_layout() {
        let f = lg_frame(&vec![Rgb::new(0, 128, 255); LG_LEDS]);
        assert_eq!(&f[0][..10], &[0, 0x53, 0x43, 0xC1, 0x02, 0x91, 0x00, 1, 128, 255]);
        // 6 header + 144 colour + checksum + "ED" = 153 bytes: the last report
        // holds bytes 128..153.
        assert_eq!(&f[2][1 + 23..1 + 25], &[0x45, 0x44]);
        assert!(f[2][26..].iter().all(|b| *b == 0));
    }

    #[test]
    fn alienfx_packet() {
        let p = alienfx_color(0b0101, Rgb::new(0x10, 0x20, 0x30));
        assert_eq!(&p[..9], &[0, 0x92, 0x37, 0x0A, 0x00, 0x51, 0x87, 0xD0, 0x04]);
        assert_eq!(p[9], 5);
        assert_eq!(p[14], 0x10 ^ 0x20 ^ 0x30 ^ 5 ^ 8);
        assert!(p[15..].iter().all(|b| *b == 0xFF));
    }

    #[test]
    fn models_and_keys() {
        assert_eq!(model(0x187C, 0x1008).unwrap().name, "Alienware AW3821DW");
        assert!(model(0x187C, 0x100E).is_none(), "AW3423DWF is OpenRGB's");
        assert!(model(0x187C, 0x0550).is_none(), "laptops aren't monitors");
        assert_eq!(model(0x187C, 0x1010).unwrap().name, "Alienware monitor");
        for m in MODELS {
            assert_eq!(from_key(&key(m)).unwrap().pid, m.pid);
            assert!(!leds(m).is_empty());
        }
    }
}
