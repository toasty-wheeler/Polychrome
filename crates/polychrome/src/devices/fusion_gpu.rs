//! GIGABYTE RGB Fusion 2 GPU lighting (I2C 0x70 over NvAPI), driven
//! directly so single zones can be set without the "all zones" zone 5
//! that OpenRGB always writes last. Packet layout as in OpenRGB's
//! GigabyteRGBFusion2GPUController.

use super::aorus_lcd::Nv;

pub const ADDR: u8 = 0x70;
pub const MODE_STATIC: u8 = 0x01;
const REG_MODE: u8 = 0x88;
const REG_COLOR: u8 = 0x40;
const REG_COLOR_LEFT_MID: u8 = 0xB0;
const REG_COLOR_RIGHT: u8 = 0xB1;

/// Mode packet for one zone (1-based).
pub fn mode_packet(mode: u8, speed: u8, brightness: u8, zone: u8) -> [u8; 8] {
    [REG_MODE, mode, speed, brightness, 0, zone, 0, 0]
}

/// Colour packets for zones 1..=4 (zones 1 and 2 share one packet).
pub fn color_packets(mode: u8, c: &[[u8; 3]; 4]) -> Vec<[u8; 8]> {
    vec![
        [REG_COLOR_LEFT_MID, mode, c[0][0], c[0][1], c[0][2], c[1][0], c[1][1], c[1][2]],
        [REG_COLOR_RIGHT, mode, c[2][0], c[2][1], c[2][2], 0, 0, 0],
        [REG_COLOR, c[3][0], c[3][1], c[3][2], 4, 0, 0, 0],
    ]
}

/// Colour packet for any zone through the general colour register.
pub fn zone_color_packet(zone: u8, c: [u8; 3]) -> [u8; 8] {
    [REG_COLOR, c[0], c[1], c[2], zone, 0, 0, 0]
}

/// Static colour on single zones, each through 0x40.
pub fn set_static_zones(nv: &Nv, zones: &[(u8, [u8; 3])], log: &mut dyn FnMut(String)) -> Result<(), String> {
    for &(z, c) in zones {
        for p in [mode_packet(MODE_STATIC, 0, 0x63, z), zone_color_packet(z, c)] {
            log(format!("z{z}: {p:02X?}"));
            let mut r = nv.write(ADDR, &p);
            for _ in 0..4 {
                if r.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                r = nv.write(ADDR, &p);
            }
            r?;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    Ok(())
}

/// Raw mode packets: (zone, byte 4, byte 6, byte 7).
pub fn set_mode_raw(nv: &Nv, mode: u8, speed: u8, zones: &[(u8, u8, u8, u8)], log: &mut dyn FnMut(String)) -> Result<(), String> {
    for &(z, b4, b6, b7) in zones {
        let p = [REG_MODE, mode, speed, 0x63, b4, z, b6, b7];
        log(format!("z{z}: {p:02X?}"));
        nv.write(ADDR, &p)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// A hardware mode on single zones: (zone, byte 4 flag).
pub fn set_mode_zones(nv: &Nv, mode: u8, speed: u8, zones: &[(u8, u8)], log: &mut dyn FnMut(String)) -> Result<(), String> {
    for &(z, flag) in zones {
        let p = [REG_MODE, mode, speed, 0x63, flag, z, 0, 0];
        log(format!("z{z}: {p:02X?}"));
        nv.write(ADDR, &p)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// Static colours on zones 1..=4 only.
pub fn set_static(nv: &Nv, c: &[[u8; 3]; 4], log: &mut dyn FnMut(String)) -> Result<(), String> {
    for z in 1..=4u8 {
        let p = mode_packet(MODE_STATIC, 0, 0x63, z);
        log(format!("mode z{z}: {p:02X?}"));
        nv.write(ADDR, &p)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for p in color_packets(MODE_STATIC, c) {
        log(format!("color: {p:02X?}"));
        nv.write(ADDR, &p)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// `--fusion-test [log]`: zones 1-4 red, green, blue, yellow; zone 5 untouched.
pub fn test_cli(variant: Option<&str>) -> i32 {
    let out: Option<&str> = None;
    let mut lines = Vec::new();
    let r = (|| -> Result<(), String> {
        let nv = Nv::open_gigabyte()?;
        lines.push(format!("GPU {:08X} subsystem {:08X}", nv.device, nv.subsystem));
        let mut log = |s: String| lines.push(s);
        if variant == Some("modevar") {
            // Zone 2 static with one spare byte of the mode packet changed per step;
            // every colour has green, which the right half is missing.
            let wr = |p: [u8; 8], log: &mut dyn FnMut(String)| -> Result<(), String> {
                log(format!("{p:02X?}"));
                let mut r = nv.write(ADDR, &p);
                for _ in 0..4 {
                    if r.is_ok() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    r = nv.write(ADDR, &p);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                r
            };
            // (byte 4 flag, byte 6, byte 7, colour)
            let steps: [(u8, u8, u8, [u8; 3]); 8] = [
                (0x01, 0, 0, [0, 255, 0]),
                (0x02, 0, 0, [255, 255, 0]),
                (0x08, 0, 0, [0, 255, 255]),
                (0x00, 1, 0, [255, 255, 255]),
                (0x00, 0, 1, [128, 255, 0]),
                (0x00, 2, 0, [0, 255, 128]),
                (0x00, 0, 2, [255, 128, 0]),
                (0x10, 0, 0, [128, 200, 255]),
            ];
            for (i, &(b4, b6, b7, c)) in steps.iter().enumerate() {
                log(format!("step {}", i + 1));
                wr([0x88, MODE_STATIC, 0, 0x63, b4, 2, b6, b7], &mut log)?;
                wr(zone_color_packet(2, c), &mut log)?;
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            Ok(())
        } else         if variant == Some("cycle6") {
            // Top white, then zones 6..=12 one by one in their own colour, twice.
            set_static_zones(&nv, &[(TOP_ZONE, [255, 255, 255])], &mut log)?;
            let cols: [(u8, [u8; 3]); 7] = [(6, [255, 0, 0]), (7, [0, 255, 0]), (8, [0, 0, 255]), (9, [255, 200, 0]), (10, [0, 255, 255]), (11, [255, 0, 255]), (12, [255, 90, 0])];
            for _ in 0..2 {
                for &(z, c) in &cols {
                    set_static_zones(&nv, &[(z, c)], &mut log)?;
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
            }
            Ok(())
        } else         if variant == Some("top") {
            // Put the top bar back on a colour cycle (the card's usual default).
            set_mode_zones(&nv, 0x03, 2, &[(TOP_ZONE, 0)], &mut log)
        } else         if let Some(v) = variant.and_then(|v| v.strip_prefix("raw:")) {
            // "raw:<zone for mode packet>:b0,b1,...,b7" (hex)
            let (z, rest) = v.split_once(':').unwrap_or(("2", v));
            let z: u8 = z.parse().unwrap_or(2);
            let b: Vec<u8> = rest.split(',').filter_map(|x| u8::from_str_radix(x, 16).ok()).collect();
            let mut p = [0u8; 8];
            p[..b.len().min(8)].copy_from_slice(&b[..b.len().min(8)]);
            for q in [mode_packet(MODE_STATIC, 0, 0x63, z), p] {
                log(format!("{q:02X?}"));
                nv.write(ADDR, &q)?;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Ok(())
        } else         if let Some(v) = variant.and_then(|v| v.strip_prefix("raw40:")) {
            // "raw40:b1,b2,...,b7" after a static mode packet for the zone in b4
            let b: Vec<u8> = v.split(',').filter_map(|x| u8::from_str_radix(x.trim_start_matches("0x"), 16).ok()).collect();
            let p = [0x40, b[0], b[1], b[2], b[3], b[4], b[5], b[6]];
            let m = mode_packet(MODE_STATIC, 0, 0x63, b[3]);
            for q in [m, p] {
                log(format!("{q:02X?}"));
                nv.write(ADDR, &q)?;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Ok(())
        } else         if variant == Some("z2blue") {
            set_static_zones(&nv, &[(2, [0, 0, 255])], &mut log)
        } else         if variant == Some("z67") {
            set_static_zones(&nv, &[(6, [0, 255, 0]), (7, [0, 0, 255])], &mut log)
        } else         if variant == Some("z5first") {
            set_static_zones(&nv, &[(5, [0, 255, 0]), (1, [255, 0, 0]), (2, [255, 255, 255]), (3, [0, 0, 255]), (4, [255, 200, 0])], &mut log)
        } else         if variant == Some("z26") {
            set_static_zones(&nv, &[(2, [255, 255, 255]), (6, [0, 255, 0])], &mut log)
        } else         if let Some(v) = variant.and_then(|v| v.strip_prefix("z6:")) {
            // "z6:<gap ms>:<r>,<g>,<b>"
            let mut it = v.split(':');
            let gap: u64 = it.next().and_then(|g| g.parse().ok()).unwrap_or(20);
            let c: Vec<u8> = it.next().unwrap_or("0,255,0").split(',').filter_map(|x| x.parse().ok()).collect();
            let c = [c[0], c[1], c[2]];
            for p in [mode_packet(MODE_STATIC, 0, 0x63, 6), zone_color_packet(6, c)] {
                log(format!("z6: {p:02X?} (gap {gap} ms)"));
                nv.write(ADDR, &p)?;
                std::thread::sleep(std::time::Duration::from_millis(gap));
            }
            Ok(())
        } else         if variant == Some("dir3") {
            set_mode_raw(&nv, 0x07, 2, &[(2, 0, 0, 0), (6, 0, 1, 0), (4, 0, 1, 0), (3, 0, 0, 0)], &mut log)
        } else         if variant == Some("dir2") {
            set_mode_raw(&nv, 0x07, 2, &[(2, 0, 1, 0), (6, 0, 0, 0), (4, 0, 0, 0), (3, 0, 0, 0)], &mut log)
        } else         if variant == Some("dir") {
            set_mode_raw(&nv, 0x07, 2, &[(1, 0, 0, 0), (2, 0, 1, 0), (6, 0, 0, 1), (4, 2, 0, 0), (3, 0x80, 0, 0)], &mut log)
        } else         if let Some(v) = variant.and_then(|v| v.strip_prefix("wave")) {
            // "wave" or "wave:<flag for zone 6>"
            let f6 = v.strip_prefix(':').and_then(|f| f.parse().ok()).unwrap_or(1);
            set_mode_zones(&nv, 0x07, 2, &[(1, 0), (2, 0), (3, 0), (4, 0), (6, f6)], &mut log)
        } else if variant == Some("scan2") {
            set_static_zones(&nv, &[(9, [0, 255, 255]), (10, [255, 90, 0]), (11, [120, 255, 0]), (12, [120, 0, 255])], &mut log)
        } else if variant == Some("scan") {
            set_static_zones(&nv, &[(2, [255, 255, 255]), (6, [255, 0, 255]), (7, [0, 255, 255]), (8, [255, 90, 0])], &mut log)
        } else if variant == Some("40") {
            set_static_zones(&nv, &[(1, [255, 0, 0]), (2, [0, 255, 0]), (3, [0, 0, 255]), (4, [255, 200, 0])], &mut log)
        } else {
            set_static(&nv, &[[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 200, 0]], &mut log)
        }
    })();
    lines.push(format!("result: {r:?}"));
    let text = lines.join("\n");
    match out {
        Some(p) => {
            let _ = std::fs::write(p, &text);
        }
        None => println!("{text}"),
    }
    if r.is_ok() { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(mode_packet(1, 0, 0x63, 3), [0x88, 1, 0, 0x63, 0, 3, 0, 0]);
        let p = color_packets(1, &[[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12]]);
        assert_eq!(p[0], [0xB0, 1, 1, 2, 3, 4, 5, 6]);
        assert_eq!(p[1], [0xB1, 1, 7, 8, 9, 0, 0, 0]);
        assert_eq!(p[2], [0x40, 10, 11, 12, 4, 0, 0, 0]);
    }
}

// ---------------------------------------------------------------------------
// Native driver
// ---------------------------------------------------------------------------

use super::{DeviceDesc, Driver, Hint, HwMode, Led, Output, Shape};
use chroma_types::Rgb;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Set while Polychrome drives the card itself, so OpenRGB's copy is skipped.
pub static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Boards whose zones are mapped: (PCI device id, subsystem id).
const KNOWN: &[(u32, u32)] = &[(0x2482_10DE, 0x408E_1458)]; // AORUS RTX 3070 Ti MASTER 8G

/// Zone number and what it lights, in LED order. Zone 5 lights everything
/// at once, so it is never used. The top bar (zone 2) is left alone: in
/// static mode its right half drops the green channel (white shows pink),
/// so it keeps whatever effect the card runs by default.
const ZONES: &[(u8, &str)] = &[(1, "Back"), (3, "Front by LCD"), (4, "Front strip")];

/// Top bar zone, only touched by `--fusion-test`.
pub const TOP_ZONE: u8 = 2;

/// Built-in effects: (name, mode byte, colours min..max).
const MODES: &[(&str, u8, u32, u32)] = &[
    ("Wave", 0x07, 0, 0),
    ("Color Cycle", 0x03, 0, 0),
    ("Breathing", 0x02, 1, 1),
    ("Flashing", 0x04, 1, 1),
    ("Dual Flash", 0x08, 1, 1),
    ("Gradient", 0x05, 1, 1),
    ("Color Shift", 0x06, 1, 8),
    ("Tricolor", 0x0B, 1, 3),
];

pub fn zone_leds() -> Vec<Led> {
    use crate::devices::openrgb::{CARD_H, CARD_W};
    let bar = |name: &str, x0: f32, x1: f32, y: f32| Led { w: x1 - x0, shape: Shape::Bar, ..Led::at(name, x0, y - 0.5) };
    vec![
        bar(ZONES[0].1, 9.2, CARD_W - 0.4, CARD_H + 0.75),
        bar(ZONES[1].1, 10.4, CARD_W - 0.6, CARD_H - 0.55),
        bar(ZONES[2].1, 1.0, 10.0, CARD_H - 0.55),
    ]
}

/// What the card should show; the newest one wins.
#[derive(Clone, PartialEq)]
enum Want {
    Direct(Vec<Rgb>),
    Hw { mode: String, speed: f32, colors: Vec<Rgb>, reverse: Vec<bool>, brightness: f32 },
    /// Everything off for sleep, the top bar too.
    Off,
}

#[derive(Default)]
struct Shared {
    want: Option<Want>,
    error: Option<String>,
}

/// Gap between packets: the card's controller refuses writes that come
/// while it is still handling the previous one.
const GAP: Duration = Duration::from_millis(8);

/// Owns the bus and writes at the card's pace, off the engine thread.
struct Worker {
    nv: Nv,
    last: std::time::Instant,
    /// Per zone in per-LED mode: static mode set, and the colour it shows
    /// (None = unknown, send it).
    direct: Vec<(bool, Option<Rgb>)>,
    hw_sent: Option<Want>,
    /// Put the top bar on a colour cycle before the next write (at start and
    /// after sleep, when the card can come back with it dark).
    top_cycle: bool,
}

impl Worker {
    fn send(&mut self, p: [u8; 8]) -> Result<(), String> {
        let mut tries = 0;
        loop {
            let since = self.last.elapsed();
            if since < GAP {
                std::thread::sleep(GAP - since);
            }
            let r = self.nv.write(ADDR, &p);
            self.last = std::time::Instant::now();
            tries += 1;
            match r {
                Ok(()) => return Ok(()),
                Err(e) if tries >= 3 => return Err(format!("{e} on packet {p:02X?}")),
                Err(e) => log::debug!("RGB Fusion GPU: {e} on {p:02X?}, retrying"),
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn apply(&mut self, w: &Want) -> Result<(), String> {
        if *w == Want::Off {
            self.hw_sent = None;
            self.direct.clear();
            self.top_cycle = true;
            for z in ZONES.iter().map(|z| z.0).chain([TOP_ZONE]) {
                self.send(mode_packet(MODE_STATIC, 0, 0x63, z))?;
                self.send(zone_color_packet(z, [0, 0, 0]))?;
            }
            return Ok(());
        }
        if self.top_cycle {
            self.send(mode_packet(0x03, 2, 0x63, TOP_ZONE))?;
            self.top_cycle = false;
        }
        match w {
            Want::Off => Ok(()),
            Want::Direct(colors) => {
                self.hw_sent = None;
                self.write_direct(colors)
            }
            Want::Hw { mode, speed, colors, reverse, brightness } => {
                if self.hw_sent.as_ref() == Some(w) {
                    return Ok(());
                }
                self.direct.clear();
                self.write_hw(mode, *speed, colors, reverse, *brightness)?;
                self.hw_sent = Some(w.clone());
                Ok(())
            }
        }
    }

    fn write_direct(&mut self, colors: &[Rgb]) -> Result<(), String> {
        self.direct.resize(ZONES.len(), (false, None));
        let mut err = None;
        for (i, &(z, _)) in ZONES.iter().enumerate() {
            let c = colors.get(i).copied().unwrap_or(Rgb::BLACK);
            let st = self.direct[i];
            if st.0 && st.1 == Some(c) {
                continue;
            }
            // Mode then colour for every change, as OpenRGB does: some zones
            // (6) ignore a colour that does not follow its mode packet.
            let r = self.send(mode_packet(MODE_STATIC, 0, 0x63, z));
            let r = r.and_then(|_| self.send(zone_color_packet(z, [c.r, c.g, c.b])));
            match r {
                Ok(()) => self.direct[i] = (true, Some(c)),
                Err(e) => {
                    self.direct[i].1 = None;
                    err = Some(e);
                }
            }
        }
        err.map_or(Ok(()), Err)
    }

    fn write_hw(&mut self, mode: &str, speed: f32, colors: &[Rgb], reverse: &[bool], brightness: f32) -> Result<(), String> {
        let Some(&(_, m, _, max)) = MODES.iter().find(|x| x.0 == mode) else {
            return Err(format!("no effect \"{mode}\""));
        };
        let speed = (speed.clamp(0.0, 1.0) * 5.0).round() as u8;
        let bright = (brightness.clamp(0.0, 1.0) * 99.0).round() as u8;
        let mut cols: Vec<[u8; 3]> = colors.iter().map(|c| [c.r, c.g, c.b]).collect();
        if cols.is_empty() {
            cols.push([255, 0, 0]);
        }
        cols.truncate(max.max(1) as usize);
        let flag = match m {
            0x05 | 0x0B => 0x08,
            0x06 => cols.len() as u8,
            _ => 0,
        };
        for (i, &(z, _)) in ZONES.iter().enumerate() {
            let dir = u8::from(reverse.get(i).copied().unwrap_or(false));
            self.send([0x88, m, speed, bright, flag, z, dir, 0])?;
            match m {
                0x03 | 0x07 => {}
                0x06 | 0x0B => {
                    let bank = 0xB0 + (z - 1) * 4;
                    for n in 0..4u8 {
                        let a = cols.get(2 * n as usize).copied().unwrap_or([0; 3]);
                        let b = cols.get(2 * n as usize + 1).copied().unwrap_or([0; 3]);
                        self.send([bank + n, m, a[0], a[1], a[2], b[0], b[1], b[2]])?;
                    }
                }
                _ => self.send(zone_color_packet(z, cols[0]))?,
            }
        }
        Ok(())
    }
}

pub struct FusionGpu {
    shared: Arc<(Mutex<Shared>, Condvar)>,
}

impl Driver for FusionGpu {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let want = match &out.hint {
            Hint::Hardware { mode, speed, colors, reverse } => Want::Hw {
                mode: mode.clone(),
                speed: *speed,
                colors: colors.clone(),
                reverse: reverse.clone(),
                brightness: out.brightness,
            },
            _ => Want::Direct(out.colors.to_vec()),
        };
        let (m, cv) = &*self.shared;
        let mut s = m.lock().unwrap();
        s.want = Some(want);
        cv.notify_one();
        match s.error.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn min_interval(&self) -> Duration {
        Duration::from_millis(50)
    }

    fn keepalive(&self) -> Option<Duration> {
        None
    }

    fn sleep(&mut self, _out: &Output) -> Result<(), String> {
        let (m, cv) = &*self.shared;
        m.lock().unwrap().want = Some(Want::Off);
        cv.notify_one();
        Ok(())
    }
}

fn run_worker(mut w: Worker, shared: Arc<(Mutex<Shared>, Condvar)>) {
    let (m, cv) = &*shared;
    loop {
        let want = {
            let mut s = m.lock().unwrap();
            while s.want.is_none() {
                s = cv.wait(s).unwrap();
            }
            s.want.take().unwrap()
        };
        while super::aorus_lcd::BUSY.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Err(e) = w.apply(&want) {
            let mut s = m.lock().unwrap();
            s.error = Some(e);
            // Try again with the newest state unless something newer came.
            if s.want.is_none() {
                s.want = Some(want);
            }
            drop(s);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The card, if it is one whose zones are known.
pub fn open() -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let nv = Nv::open_gigabyte()?;
    if !KNOWN.contains(&(nv.device, nv.subsystem)) {
        return Err(format!("zones of card {:08X}/{:08X} are not mapped", nv.device, nv.subsystem));
    }
    let desc = DeviceDesc {
        hw_modes: MODES
            .iter()
            .map(|&(name, _, lo, hi)| HwMode { name: name.into(), has_speed: true, colors_min: lo, colors_max: hi, per_led: false, has_direction: true })
            .collect(),
        argb_headers: 0,
        key: format!("fusion-gpu:{:08X}", nv.subsystem),
        name: "Gigabyte AORUS GeForce RTX 3070 Ti MASTER".into(),
        vendor: "Gigabyte".into(),
        backend: "RGB Fusion GPU",
        kind: super::openrgb::chroma_kind(2),
        leds: zone_leds(),
        firmware: None,
        serial: None,
        notes: vec!["Three lighting zones driven over the card's I2C bus. Built-in effects can run each zone in its own direction.".into(),
            "The top bar keeps the card's own default effect: Polychrome can't set a static colour on its right half.".into()],
    };
    ACTIVE.store(true, Ordering::Relaxed);
    let shared = Arc::new((Mutex::new(Shared::default()), Condvar::new()));
    let w = Worker { nv, last: std::time::Instant::now(), direct: Vec::new(), hw_sent: None, top_cycle: true };
    let s2 = shared.clone();
    std::thread::Builder::new().name("fusion-gpu".into()).spawn(move || run_worker(w, s2)).map_err(|e| e.to_string())?;
    Ok((desc, Box::new(FusionGpu { shared })))
}
