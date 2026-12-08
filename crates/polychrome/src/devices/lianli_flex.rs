//! Lian Li wired Flex receivers (VID 43A8): TL LCD Flex fans (0102),
//! SL-INF LCD Flex fans (0104) and P28 V2 fans (0105). Protocol as Nexus
//! (github.com/hello-nexus/nexus) documents it; no code taken. Untested.
//!
//! 64-byte bulk frames on endpoint 0x01 (answers on 0x81), command first:
//! - 12 asks for the receiver's state: byte 20 is the fan count (minus 10
//!   when 10 or more);
//! - 14 00 hands the lights from the motherboard ARGB input back to USB;
//! - 11 start count commit + up to 20 LEDs RGB: a live frame, shown when the
//!   last packet's commit byte is 2.
//! LEDs per fan: TL 26, SL-INF 44, P28 9 (the ninth repeats the eighth).
//!
//! The fan screens (1CBE:A018 / A019) and fan speed (13) are left alone.

use super::{DeviceDesc, Driver, Output};
use crate::devices::panel::usb::BulkLink;
use chroma_types::{ChromaKind, Rgb};
use std::time::Duration;

pub const VID: u16 = 0x43A8;
const TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Tl,
    SlInf,
    P28,
}

impl Family {
    fn of(pid: u16) -> Option<Family> {
        match pid {
            0x0102 => Some(Family::Tl),
            0x0104 => Some(Family::SlInf),
            0x0105 => Some(Family::P28),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Family::Tl => "Lian Li TL LCD Flex fans",
            Family::SlInf => "Lian Li SL-INF LCD Flex fans",
            Family::P28 => "Lian Li P28 V2 fans",
        }
    }
    /// LEDs per fan on the wire.
    fn wire(self) -> usize {
        match self {
            Family::Tl => 26,
            Family::SlInf => 44,
            Family::P28 => 9,
        }
    }
    /// LEDs per fan shown (the P28's last wire LED repeats the one before).
    fn shown(self) -> usize {
        if self == Family::P28 { 8 } else { self.wire() }
    }
}

pub fn supported(pid: u16) -> bool {
    Family::of(pid).is_some()
}

/// The live packets for one frame of wire LEDs.
fn live(rgb: &[Rgb]) -> Vec<[u8; 64]> {
    let n = rgb.chunks(20).count();
    rgb.chunks(20)
        .enumerate()
        .map(|(i, c)| {
            let mut f = [0u8; 64];
            f[0] = 0x11;
            f[1] = (i * 20) as u8;
            f[2] = c.len() as u8;
            f[3] = if i + 1 == n { 2 } else { 0 };
            for (j, x) in c.iter().enumerate() {
                f[4 + j * 3..7 + j * 3].copy_from_slice(&[x.r, x.g, x.b]);
            }
            f
        })
        .collect()
}

/// Shown colours to wire LEDs (P28: repeat each fan's last LED).
fn to_wire(fam: Family, fans: usize, colors: &[Rgb]) -> Vec<Rgb> {
    let mut out = Vec::with_capacity(fans * fam.wire());
    for f in 0..fans {
        for i in 0..fam.shown() {
            out.push(colors.get(f * fam.shown() + i).copied().unwrap_or(Rgb::BLACK));
        }
        if fam == Family::P28 {
            let last = *out.last().unwrap();
            out.push(last);
        }
    }
    out
}

/// (key, device, pid).
pub fn scan() -> Vec<(String, nusb::DeviceInfo, u16)> {
    crate::devices::panel::usb::list()
        .into_iter()
        .filter(|d| d.vendor_id() == VID && supported(d.product_id()))
        .map(|d| {
            let key = format!("lianli-flex:{:04X}:{}", d.product_id(), d.serial_number().unwrap_or(""));
            let pid = d.product_id();
            (key, d, pid)
        })
        .collect()
}

pub fn open(info: &nusb::DeviceInfo, key: &str, pid: u16) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let fam = Family::of(pid).ok_or("not a Flex receiver")?;
    let mut link = BulkLink::open(info, None, Some(0x01))?;
    let mut q = [0u8; 64];
    q[0] = 0x12;
    link.write(&q, TIMEOUT, false)?;
    let mut fans = None;
    for _ in 0..4 {
        let r = link.read(64, TIMEOUT)?;
        if r.len() >= 42 && r[0] == 0x12 {
            let n = r[20] as usize;
            fans = Some(if n >= 10 { n - 10 } else { n }.min(4));
            break;
        }
    }
    let fans = fans.ok_or("the receiver did not report its fans")?;
    if fans == 0 {
        return Err("no fans on this receiver".into());
    }
    let mut off = [0u8; 64];
    off[0] = 0x14;
    link.write(&off, TIMEOUT, false)?;
    let mut leds = Vec::new();
    for f in 0..fans {
        let cx = f as f32 * 4.5 + 2.0;
        match fam {
            Family::SlInf => {
                // Wire order: centre 0–7, inner 8–17, outer 18–25, inner
                // 26–35, outer 36–43.
                let c = super::ring(&format!("Fan {} centre ", f + 1), 8, cx, 2.0, 0.6);
                let mut i = super::ring(&format!("Fan {} inner ", f + 1), 20, cx, 2.0, 1.3);
                let mut o = super::ring(&format!("Fan {} outer ", f + 1), 16, cx, 2.0, 1.9);
                let (i2, o2) = (i.split_off(10), o.split_off(8));
                leds.extend(c.into_iter().chain(i).chain(o).chain(i2).chain(o2));
            }
            _ => leds.extend(super::ring(&format!("Fan {} LED ", f + 1), fam.shown(), cx, 2.0, 1.7)),
        }
    }
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: fam.name().into(),
        vendor: "Lian Li".into(),
        backend: "Lian Li USB",
        kind: ChromaKind::ChromaLink,
        leds,
        firmware: None,
        serial: None,
        notes: vec!["Untested: built from published protocol notes. Close L-Connect first.".into()],
    };
    Ok((desc, Box::new(Flex { link, fam, fans })))
}

struct Flex {
    link: BulkLink,
    fam: Family,
    fans: usize,
}

impl Driver for Flex {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        for p in live(&to_wire(self.fam, self.fans, out.colors)) {
            self.link.write(&p, TIMEOUT, false)?;
        }
        Ok(())
    }
    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let w = to_wire(Family::P28, 2, &[Rgb { r: 5, g: 6, b: 7 }; 16]);
        assert_eq!(w.len(), 18);
        let p = live(&w);
        assert_eq!(p.len(), 1);
        assert_eq!(&p[0][..7], &[0x11, 0, 18, 2, 5, 6, 7]);
        let p = live(&vec![Rgb::BLACK; 44 * 2]);
        assert_eq!(p.len(), 5);
        assert_eq!((p[1][1], p[1][3], p[4][1], p[4][2], p[4][3]), (20, 0, 80, 8, 2));
    }
}
