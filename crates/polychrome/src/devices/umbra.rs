//! Asiahorse Umbra V2 ARGB controller (1A86:FE04), with the protocol as
//! Nexus (github.com/hello-nexus/nexus) documents it; no code taken.
//! Untested.
//!
//! 64-byte HID reports (report id 0 in front). Commands are framed
//! 52 42 len 00 cmd args… sum, the sum (low byte) of everything before it,
//! len counting header, args and sum:
//! - 01 FF reads the ten ports: from byte 6, five bytes per port, the first
//!   its LED count (set in the maker's app);
//! - FD 01 puts the controller in charge of the lights (FD 00 hands them to
//!   its ARGB input).
//! Colours stream as packets 88 total index(from 1) + 20 LEDs RGB + sum at
//! byte 63, all ports' LEDs back to back in port order.
//!
//! Fan commands share the link; Polychrome never sends them.

use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const VID: u16 = 0x1A86;
pub const PID: u16 = 0xFE04;
const PORTS: usize = 10;

fn sum(d: &[u8]) -> u8 {
    d.iter().fold(0u8, |s, b| s.wrapping_add(*b))
}

fn command(cmd: u8, args: &[u8]) -> [u8; 65] {
    let mut r = [0u8; 65];
    let f = &mut r[1..];
    let len = 5 + args.len() + 1;
    f[..5].copy_from_slice(&[0x52, 0x42, len as u8, 0, cmd]);
    f[5..5 + args.len()].copy_from_slice(args);
    f[len - 1] = sum(&f[..len - 1]);
    r
}

/// Stream packets (each with the report id in front).
fn stream(colors: &[Rgb]) -> Vec<[u8; 65]> {
    let total = colors.len().div_ceil(20);
    colors
        .chunks(20)
        .enumerate()
        .map(|(i, c)| {
            let mut r = [0u8; 65];
            let p = &mut r[1..];
            p[..3].copy_from_slice(&[0x88, total as u8, i as u8 + 1]);
            for (j, x) in c.iter().enumerate() {
                p[3 + j * 3..6 + j * 3].copy_from_slice(&[x.r, x.g, x.b]);
            }
            p[63] = sum(&p[..63]);
            r
        })
        .collect()
}

/// LED count per port from the 01 answer.
fn port_counts(reply: &[u8]) -> Option<Vec<usize>> {
    let r = if reply.first() == Some(&0) && reply.get(1) == Some(&0x52) { &reply[1..] } else { reply };
    if r.len() < 6 + PORTS * 5 || r[0] != 0x52 || r[1] != 0x42 || r[4] != 0x01 {
        return None;
    }
    Some((0..PORTS).map(|p| r[6 + p * 5] as usize).collect())
}

pub fn scan(api: &HidApi) -> Vec<(String, std::ffi::CString)> {
    let mut seen = std::collections::HashSet::new();
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .filter(|d| seen.insert(d.serial_number().unwrap_or("").to_string()))
        .map(|d| (format!("umbra:{}", d.serial_number().unwrap_or("")), d.path().to_owned()))
        .collect()
}

pub fn open(api: &HidApi, path: &std::ffi::CStr, key: &str) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    dev.write(&command(0x01, &[0xFF])).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 65];
    let mut counts = None;
    for _ in 0..5 {
        let n = dev.read_timeout(&mut buf, 1000).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if let Some(c) = port_counts(&buf[..n]) {
            counts = Some(c);
            break;
        }
    }
    let counts = counts.ok_or("the controller did not report its ports")?;
    dev.write(&command(0xFD, &[0x01])).map_err(|e| e.to_string())?;
    let mut leds = Vec::new();
    for (p, &n) in counts.iter().enumerate() {
        for i in 0..n {
            let mut l = Led::at(format!("Port {} LED {}", p + 1, i + 1), i as f32 * 0.6, p as f32 * 1.2);
            l.w = 0.5;
            l.shape = super::Shape::Dot;
            leds.push(l);
        }
    }
    let total = leds.len();
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: "Asiahorse Umbra V2".into(),
        vendor: "Asiahorse".into(),
        backend: "Asiahorse HID",
        kind: ChromaKind::ChromaLink,
        leds,
        firmware: None,
        serial: None,
        notes: vec![
            "Untested: built from published protocol notes. Close the maker's app first.".into(),
            "LED counts per port come from the controller (set them in the maker's app).".into(),
        ],
    };
    Ok((desc, Box::new(Umbra { dev, total })))
}

struct Umbra {
    dev: HidDevice,
    total: usize,
}

impl Driver for Umbra {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let mut c = out.colors[..self.total.min(out.colors.len())].to_vec();
        c.resize(self.total, Rgb::BLACK);
        for p in stream(&c) {
            self.dev.write(&p).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn min_interval(&self) -> Duration {
        // At most 900 reports a second.
        Duration::from_millis((self.total.div_ceil(20) as u64 * 1000 / 900).max(33))
    }
    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }
    fn resumed(&mut self) {
        let _ = self.dev.write(&command(0xFD, &[0x01]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let c = command(0xFD, &[0x01]);
        assert_eq!(&c[..8], &[0, 0x52, 0x42, 7, 0, 0xFD, 0x01, (0x52u16 + 0x42 + 7 + 0xFD + 1) as u8]);
        let s = stream(&[Rgb { r: 1, g: 2, b: 3 }; 25]);
        assert_eq!(s.len(), 2);
        assert_eq!(&s[1][1..7], &[0x88, 2, 2, 1, 2, 3]);
        assert_eq!(s[1][64], sum(&s[1][1..64]));
        let mut r = [0u8; 64];
        r[..5].copy_from_slice(&[0x52, 0x42, 64, 0, 0x01]);
        r[6] = 12;
        r[11] = 8;
        assert_eq!(port_counts(&r).unwrap()[..3], [12, 8, 0]);
    }
}
