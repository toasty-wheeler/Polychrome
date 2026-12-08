//! Razer Kraken headsets with colour lighting (Kraken 7.1 Chroma, 7.1 V2,
//! Tournament Edition, Ultimate, Kitty V2), as OpenRazer drives them
//! (razerkraken_driver; facts only, no OpenRazer code).
//!
//! These don't take Razer's usual 90-byte reports. They take 37-byte output
//! reports (id 4) on interface 3 that write bytes into the headset's memory:
//! 04, destination (0x40 = RAM), length, address (big-endian), data. A live
//! colour is three bytes at the "custom" address followed by the effect byte
//! 0x01 ("on/static") at the model's LED-mode address. RAM, so nothing is
//! saved and frequent writes are fine.
//!
//! The original Kraken 7.1 (0501/0506) only switches its light on and off;
//! it is left to OpenRGB.

use super::razer::Found;
use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};

pub struct Model {
    pub pid: u16,
    pub name: &'static str,
    /// Where the effect byte goes ("Rainie" 0x1008, "Kylie" 0x172D).
    pub mode_addr: u16,
}

pub const MODELS: &[Model] = &[
    Model { pid: 0x0504, name: "Razer Kraken 7.1 Chroma", mode_addr: 0x1008 },
    Model { pid: 0x0510, name: "Razer Kraken 7.1 V2", mode_addr: 0x172D },
    Model { pid: 0x0520, name: "Razer Kraken Tournament Edition", mode_addr: 0x172D },
    Model { pid: 0x0527, name: "Razer Kraken Ultimate", mode_addr: 0x172D },
    Model { pid: 0x0560, name: "Razer Kraken Kitty V2", mode_addr: 0x172D },
];

/// Where a live colour goes (both families).
const CUSTOM_ADDR: u16 = 0x1189;
const REPORT_ID: u8 = 0x04;
const RAM: u8 = 0x40;
const EFFECT_STATIC: u8 = 0x01;

pub fn model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// One memory write: 04, destination, length, address high, address low, data.
pub fn report(addr: u16, data: &[u8]) -> [u8; 37] {
    let mut r = [0u8; 37];
    r[0] = REPORT_ID;
    r[1] = RAM;
    r[2] = data.len() as u8;
    r[3..5].copy_from_slice(&addr.to_be_bytes());
    r[5..5 + data.len()].copy_from_slice(data);
    r
}

struct Headset {
    dev: HidDevice,
    mode_addr: u16,
    sent: Option<Rgb>,
    writes: u32,
}

impl Driver for Headset {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let c = out.colors.first().copied().unwrap_or_default();
        self.writes = self.writes.wrapping_add(1);
        if self.sent == Some(c) && self.writes % 300 != 0 {
            return Ok(());
        }
        for r in [report(CUSTOM_ADDR, &[c.r, c.g, c.b]), report(self.mode_addr, &[EFFECT_STATIC])] {
            self.dev.write(&r).map_err(|e| e.to_string())?;
        }
        self.sent = Some(c);
        Ok(())
    }
}

pub fn open(api: &HidApi, found: &Found) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let m = model(found.pid).ok_or("not a Kraken headset")?;
    // The memory-access reports go to interface 3; try it first.
    let mut paths: Vec<(i32, &std::ffi::CString)> = found
        .paths
        .iter()
        .map(|p| {
            let iface = api
                .device_list()
                .find(|d| d.path() == p.as_c_str())
                .map(|d| d.interface_number())
                .unwrap_or(-1);
            (iface, p)
        })
        .collect();
    paths.sort_by_key(|(i, _)| *i != 3);
    let mut last = "no usable HID interface".to_string();
    for (_, p) in paths {
        let dev = match api.open_path(p) {
            Ok(d) => d,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        // A wrong collection refuses the 37-byte report.
        if let Err(e) = dev.write(&report(m.mode_addr, &[EFFECT_STATIC])) {
            last = e.to_string();
            continue;
        }
        let desc = DeviceDesc {
            hw_modes: Vec::new(),
            argb_headers: 0,
            key: found.key.clone(),
            name: m.name.into(),
            vendor: "Razer".into(),
            backend: "Razer HID",
            kind: ChromaKind::Headset,
            leds: vec![Led { w: 2.0, ..Led::at("Ear cups", 0.0, 0.0) }],
            firmware: None,
            serial: dev.get_serial_number_string().ok().flatten().filter(|s| !s.is_empty()),
            notes: vec!["Kraken headset lit the way OpenRazer does it (one colour for both ear cups). Not tested with Polychrome yet.".into()],
        };
        return Ok((desc, Box::new(Headset { dev, mode_addr: m.mode_addr, sent: None, writes: 0 })));
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_write_report() {
        let r = report(CUSTOM_ADDR, &[0x10, 0x20, 0x30]);
        assert_eq!(&r[..8], &[0x04, 0x40, 0x03, 0x11, 0x89, 0x10, 0x20, 0x30]);
        let e = report(0x172D, &[EFFECT_STATIC]);
        assert_eq!(&e[..6], &[0x04, 0x40, 0x01, 0x17, 0x2D, 0x01]);
        assert_eq!(r.len(), 37);
    }
}
