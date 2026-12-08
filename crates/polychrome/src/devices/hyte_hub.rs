//! HYTE Smart Hub (3402:0904) and iBUYPOWER MiniHub (3402:0900): USB serial
//! (115200 baud) addressable-RGB hubs, with the protocol as Nexus
//! (github.com/hello-nexus/nexus) documents it; no code taken. Untested.
//!
//! Frames start FF; colours go green, red, blue.
//! - Smart Hub: four ports of up to 200 LEDs. FF CC 07 01 turns the hub's own
//!   animation off; each port is one 607-byte frame FF EE 01 port 00 00 00 +
//!   200 x 3 colour bytes.
//! - MiniHub: ports 1–3 take 50 LEDs, port 4 takes 100. FF DD 03 00 hands the
//!   lights to software (01 gives them back to the motherboard header); each
//!   port is FF EE 03 port 01 68 00 + colours, padded to 157 bytes (307 on
//!   port 4).
//!
//! Fan commands share the link; Polychrome never sends them.

use super::aura::{board_layout, HeaderCfg};
use super::comport::Com;
use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use std::time::Duration;

const VID: u16 = 0x3402;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    SmartHub,
    MiniHub,
}

impl Model {
    fn name(self) -> &'static str {
        match self {
            Model::SmartHub => "HYTE Smart Hub",
            Model::MiniHub => "iBUYPOWER MiniHub",
        }
    }
    fn vendor(self) -> &'static str {
        match self {
            Model::SmartHub => "HYTE",
            Model::MiniHub => "iBUYPOWER",
        }
    }
    fn port_max(self, port: usize) -> usize {
        match (self, port) {
            (Model::SmartHub, _) => 200,
            (Model::MiniHub, 3) => 100,
            (Model::MiniHub, _) => 50,
        }
    }
    /// Hand the lights to Polychrome.
    fn take(self) -> &'static [u8] {
        match self {
            Model::SmartHub => &[0xFF, 0xCC, 0x07, 0x01],
            Model::MiniHub => &[0xFF, 0xDD, 0x03, 0x00],
        }
    }
}

/// (key, COM port, model).
pub fn scan() -> Vec<(String, String, Model)> {
    crate::devices::panel::usb::com_ports()
        .into_iter()
        .filter(|(_, vid, _)| *vid == VID)
        .filter_map(|(port, _, pid)| {
            let m = match pid {
                0x0904 => Model::SmartHub,
                0x0900 => Model::MiniHub,
                _ => return None,
            };
            Some((format!("hyte-hub:{port}"), port, m))
        })
        .collect()
}

/// One port's frame; `port` from 0.
pub fn frame(m: Model, port: usize, colors: &[Rgb]) -> Vec<u8> {
    let max = m.port_max(port);
    let (mut f, start) = match m {
        Model::SmartHub => (vec![0xFF, 0xEE, 0x01, port as u8 + 1, 0, 0, 0], 7),
        Model::MiniHub => (vec![0xFF, 0xEE, 0x03, port as u8 + 1, 0x01, 0x68, 0], 7),
    };
    f.resize(start + max * 3, 0);
    for (i, c) in colors.iter().take(max).enumerate() {
        f[start + i * 3..start + i * 3 + 3].copy_from_slice(&[c.g, c.r, c.b]);
    }
    f
}

pub fn open(key: &str, port: &str, m: Model, cfg: Vec<HeaderCfg>) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let mut com = Com::open(port, 115_200, 50).map_err(|e| format!("{port}: {e}"))?;
    com.write_all(m.take()).map_err(|e| format!("{port}: {e}"))?;
    let mut hub = Hub { com, m, cfg: Vec::new() };
    hub.set_cfg(&cfg);
    let desc = DeviceDesc {
        key: key.to_string(),
        name: m.name().into(),
        vendor: m.vendor().into(),
        backend: "USB serial",
        kind: ChromaKind::ChromaLink,
        leds: hub.leds(),
        firmware: None,
        serial: None,
        notes: vec![
            "Untested: built from published protocol notes. Close the maker's app first.".into(),
            "Set how many LEDs are chained on each port below.".into(),
        ],
        hw_modes: Vec::new(),
        argb_headers: 4,
    };
    Ok((desc, Box::new(hub)))
}

struct Hub {
    com: Com,
    m: Model,
    cfg: Vec<HeaderCfg>,
}

impl Hub {
    fn set_cfg(&mut self, cfg: &[HeaderCfg]) {
        self.cfg = (0..4)
            .map(|p| cfg.get(p).map(|&(n, f)| ((n as usize).min(self.m.port_max(p)) as u32, f.min(8))).unwrap_or((0, 0)))
            .collect();
    }
    fn leds(&self) -> Vec<Led> {
        board_layout(0, &self.cfg)
    }
}

impl Driver for Hub {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let mut rest = out.colors;
        for p in 0..4 {
            let n = (self.cfg[p].0 as usize).min(rest.len());
            let (chunk, tail) = rest.split_at(n);
            rest = tail;
            if self.cfg[p].0 > 0 {
                self.com.write_all(&frame(self.m, p, chunk)).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }
    fn resize(&mut self, cfg: &[HeaderCfg]) -> Option<Vec<Led>> {
        self.set_cfg(cfg);
        Some(self.leds())
    }
    fn resumed(&mut self) {
        let _ = self.com.write_all(self.m.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let c = [Rgb { r: 1, g: 2, b: 3 }];
        let f = frame(Model::SmartHub, 1, &c);
        assert_eq!(f.len(), 607);
        assert_eq!(&f[..10], &[0xFF, 0xEE, 0x01, 2, 0, 0, 0, 2, 1, 3]);
        let f = frame(Model::MiniHub, 0, &c);
        assert_eq!(f.len(), 157);
        assert_eq!(&f[..10], &[0xFF, 0xEE, 0x03, 1, 0x01, 0x68, 0, 2, 1, 3]);
        assert_eq!(frame(Model::MiniHub, 3, &[]).len(), 307);
    }
}
