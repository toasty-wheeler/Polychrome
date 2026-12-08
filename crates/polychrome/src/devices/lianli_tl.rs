//! Lian Li Uni Fan TL controller (0416:7372), with the protocol as Nexus
//! (github.com/hello-nexus/nexus) documents it; no code taken. Untested.
//!
//! 64-byte HID reports: 01 cmd 00 00 00 len payload…
//! - A1 (no payload) asks which fans are plugged in; the answer has three
//!   bytes per fan: 0x80 | port << 4 | fan, then its speed.
//! - A3 sets one fan's light: [port << 4 | sync, port << 4 | fan, mode,
//!   brightness 0–4, speed 0–4, up to four RGB colours from 5, direction at
//!   17, off at 18, colour count at 19]. Mode 3 is a static colour.
//!
//! The controller only runs its own effects, so each fan shows one colour
//! (sent only when it changes). Fan speed commands share the link; Polychrome
//! never sends them.

use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const VID: u16 = 0x0416;
pub const PID: u16 = 0x7372;

fn packet(cmd: u8, payload: &[u8]) -> [u8; 64] {
    let mut p = [0u8; 64];
    p[0] = 0x01;
    p[1] = cmd;
    p[5] = payload.len() as u8;
    p[6..6 + payload.len()].copy_from_slice(payload);
    p
}

/// Fans plugged in, from the A1 answer: (port, fan).
fn fans(reply: &[u8]) -> Vec<(u8, u8)> {
    if reply.len() < 6 {
        return Vec::new();
    }
    let n = reply[5] as usize / 3;
    (0..n)
        .filter_map(|i| reply.get(6 + i * 3))
        .filter(|h| **h & 0x80 != 0)
        .map(|h| ((h >> 4) & 0x03, h & 0x0F))
        .collect()
}

fn static_light(port: u8, fan: u8, c: Rgb) -> [u8; 64] {
    let mut p = [0u8; 20];
    p[0] = port << 4;
    p[1] = port << 4 | fan;
    p[2] = 3; // static
    p[3] = 4; // full brightness
    p[5..8].copy_from_slice(&[c.r, c.g, c.b]);
    p[19] = 1;
    packet(0xA3, &p)
}

pub fn scan(api: &HidApi) -> Vec<(String, std::ffi::CString)> {
    let mut seen = std::collections::HashSet::new();
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .filter(|d| seen.insert(d.serial_number().unwrap_or("").to_string()))
        .map(|d| (format!("lianli-tl:{}", d.serial_number().unwrap_or("")), d.path().to_owned()))
        .collect()
}

pub fn open(api: &HidApi, path: &std::ffi::CStr, key: &str) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    dev.write(&packet(0xA1, &[])).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 65];
    let mut found = Vec::new();
    for _ in 0..5 {
        let n = dev.read_timeout(&mut buf, 1000).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        // With or without the report id in front.
        let r = if buf[0] == 0x01 { &buf[..n] } else { continue };
        if r.get(1) == Some(&0xA1) {
            found = fans(r);
            break;
        }
    }
    if found.is_empty() {
        return Err("no TL fans reported".into());
    }
    found.sort();
    let leds = found
        .iter()
        .enumerate()
        .map(|(i, (p, f))| {
            let mut l = Led::at(format!("Port {} fan {}", p + 1, f + 1), i as f32 * 2.2, *p as f32 * 2.2);
            l.w = 2.0;
            l.shape = super::Shape::Dot;
            l
        })
        .collect();
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: "Lian Li Uni Fan TL".into(),
        vendor: "Lian Li".into(),
        backend: "Lian Li HID",
        kind: ChromaKind::ChromaLink,
        leds,
        firmware: None,
        serial: None,
        notes: vec![
            "Untested: built from published protocol notes. Close L-Connect first.".into(),
            "Each fan shows one colour at a time (the controller only runs its own effects).".into(),
        ],
    };
    let n = found.len();
    Ok((desc, Box::new(Tl { dev, fans: found, last: vec![None; n] })))
}

struct Tl {
    dev: HidDevice,
    fans: Vec<(u8, u8)>,
    last: Vec<Option<Rgb>>,
}

impl Driver for Tl {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        for (i, &(p, f)) in self.fans.iter().enumerate() {
            let c = out.colors.get(i).copied().unwrap_or(Rgb::BLACK);
            if self.last[i] != Some(c) {
                self.dev.write(&static_light(p, f, c)).map_err(|e| e.to_string())?;
                self.last[i] = Some(c);
            }
        }
        Ok(())
    }
    fn min_interval(&self) -> Duration {
        Duration::from_millis(100)
    }
    fn resumed(&mut self) {
        self.last.iter_mut().for_each(|c| *c = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets() {
        let p = static_light(2, 1, Rgb { r: 9, g: 8, b: 7 });
        assert_eq!(&p[..6], &[0x01, 0xA3, 0, 0, 0, 20]);
        assert_eq!(&p[6..14], &[0x20, 0x21, 3, 4, 0, 9, 8, 7]);
        assert_eq!(p[25], 1);
        let mut r = [0u8; 64];
        r[1] = 0xA1;
        r[5] = 6;
        r[6..12].copy_from_slice(&[0x80 | 0x10 | 2, 0x03, 0xE8, 0x00, 0, 0]);
        assert_eq!(fans(&r), vec![(1, 2)]);
    }
}
