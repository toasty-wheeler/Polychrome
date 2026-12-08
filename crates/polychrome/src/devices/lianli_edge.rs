//! Edge lights of the Lian Li HydroShift II OLED Curved (its board,
//! 0416:8051, WinUSB), as Nexus (github.com/hello-nexus/nexus) documents it;
//! no code taken. Untested.
//!
//! 35 LEDs in 64-byte bulk packets on 0x01: 11 start 00 00 + up to 15 LEDs
//! RGB; the board answers each on 0x81. The board also runs the pump and the
//! screen's motors; Polychrome never sends those commands.

use super::{DeviceDesc, Driver, Output};
use crate::devices::panel::usb::BulkLink;
use chroma_types::{ChromaKind, Rgb};
use std::time::Duration;

pub const VID: u16 = 0x0416;
pub const PID: u16 = 0x8051;
const LEDS: usize = 35;
const TIMEOUT: Duration = Duration::from_millis(500);

fn packets(colors: &[Rgb]) -> Vec<[u8; 64]> {
    (0..LEDS)
        .step_by(15)
        .map(|start| {
            let mut p = [0u8; 64];
            p[0] = 0x11;
            p[1] = start as u8;
            for i in 0..15.min(LEDS - start) {
                let c = colors.get(start + i).copied().unwrap_or(Rgb::BLACK);
                p[4 + i * 3..7 + i * 3].copy_from_slice(&[c.r, c.g, c.b]);
            }
            p
        })
        .collect()
}

pub fn scan() -> Vec<(String, nusb::DeviceInfo)> {
    crate::devices::panel::usb::list()
        .into_iter()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .map(|d| (format!("lianli-edge:{}", d.serial_number().unwrap_or("")), d))
        .collect()
}

pub fn open(info: &nusb::DeviceInfo, key: &str) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let link = BulkLink::open(info, None, Some(0x01))?;
    // Along the curved glass's edge.
    let leds = (0..LEDS)
        .map(|i| {
            let mut l = super::Led::at(format!("Edge {}", i + 1), i as f32 * 0.5, 0.0);
            l.w = 0.45;
            l.shape = super::Shape::Dot;
            l
        })
        .collect();
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: "Lian Li HydroShift II OLED Curved edge lights".into(),
        vendor: "Lian Li".into(),
        backend: "Lian Li USB",
        kind: ChromaKind::ChromaLink,
        leds,
        firmware: None,
        serial: None,
        notes: vec!["Untested: built from published protocol notes. Close L-Connect first.".into()],
    };
    Ok((desc, Box::new(Edge { link })))
}

struct Edge {
    link: BulkLink,
}

impl Driver for Edge {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        for p in packets(out.colors) {
            self.link.write(&p, TIMEOUT, false)?;
            let _ = self.link.read(64, Duration::from_millis(100));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks() {
        let p = packets(&[Rgb { r: 1, g: 2, b: 3 }; LEDS]);
        assert_eq!(p.len(), 3);
        assert_eq!(&p[2][..7], &[0x11, 30, 0, 0, 1, 2, 3]);
        assert_eq!(p[2][4 + 5 * 3], 0); // only 5 LEDs in the last chunk
    }
}
