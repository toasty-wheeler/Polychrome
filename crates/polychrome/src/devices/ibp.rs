//! iBUYPOWER keyboards and mice (VID 3402): Chimera KM7 / KM10 sets, MK9,
//! MK9 Pro and MEK 4. Per-LED colour as HID feature reports, with the
//! protocol as Nexus (github.com/hello-nexus/nexus) documents it; no code
//! taken. Untested.
//!
//! Colours go red, green, blue, three bytes per LED slot.
//! - Chimera keyboards: three 33-byte reports 08 08 F8 n (n = 1..3), nine
//!   slots each from byte 6. 08 09 F9 00 hands the lights to software,
//!   08 09 F9 01 back to the keyboard.
//! - Chimera mice: one 33-byte report 08 1D 01, slots from byte 3; 08 2D 00 /
//!   08 2D 01 take and give back the lights.
//! - MK9 / MK9 Pro: one 520-byte report 06 08 00 00 01 00 7A 01, 113 slots
//!   from byte 8, six per key column.
//! - MEK 4: one 382-byte report 08 0A 7A 01, 126 slots from byte 4, six per
//!   column; at most 15 frames a second. 08 F9 01 gives the lights back.

use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const VID: u16 = 0x3402;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire {
    ChimeraKeyboard,
    ChimeraMouse,
    Mk9,
    Mek4,
}

#[derive(Clone, Copy, Debug)]
pub struct Model {
    pid: u16,
    name: &'static str,
    wire: Wire,
    /// LED slots on the wire, with their (column, row) for the layout.
    slots: &'static [(u8, u8)],
}

/// Chimera keyboards: one row of keys lit from the side, as slots go.
const CHIMERA_KB: &[(u8, u8)] = &[
    (9, 5), (8, 5), (7, 5), (6, 5), (5, 5), (4, 5), (3, 5), (2, 5), (1, 5),
    (0, 4), (0, 3), (0, 2), (0, 1),
    (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0), (7, 0),
    (8, 1), (9, 1), (10, 3), (10, 5),
];
const KM7_MOUSE: &[(u8, u8)] = &[(1, 0), (0, 2), (0, 4), (3, 4), (3, 2), (2, 0)];
const KM10_MOUSE: &[(u8, u8)] = &[(0, 0), (0, 1), (0, 2)];
/// MK9 / MEK 4: slots go six to a key column (see `Model::leds`).
const GRID: &[(u8, u8)] = &[];

pub const MODELS: [Model; 7] = [
    Model { pid: 0x0301, name: "iBUYPOWER Chimera KM7 Keyboard", wire: Wire::ChimeraKeyboard, slots: CHIMERA_KB },
    Model { pid: 0x0305, name: "iBUYPOWER Chimera KM10 Keyboard", wire: Wire::ChimeraKeyboard, slots: CHIMERA_KB },
    Model { pid: 0x0200, name: "iBUYPOWER Chimera KM7 Mouse", wire: Wire::ChimeraMouse, slots: KM7_MOUSE },
    Model { pid: 0x0201, name: "iBUYPOWER Chimera KM10 Mouse", wire: Wire::ChimeraMouse, slots: KM10_MOUSE },
    Model { pid: 0x0303, name: "iBUYPOWER MK9 Keyboard", wire: Wire::Mk9, slots: GRID },
    Model { pid: 0x0304, name: "iBUYPOWER MK9 Pro Keyboard", wire: Wire::Mk9, slots: GRID },
    Model { pid: 0x0302, name: "iBUYPOWER MEK 4 Keyboard", wire: Wire::Mek4, slots: GRID },
];

/// MK9 slots with no LED behind them.
const MK9_EMPTY: [usize; 10] = [70, 71, 75, 76, 77, 84, 85, 86, 87, 111];

impl Model {
    fn report_len(self) -> usize {
        match self.wire {
            Wire::ChimeraKeyboard | Wire::ChimeraMouse => 33,
            Wire::Mk9 => 520,
            Wire::Mek4 => 382,
        }
    }
    fn reports(self) -> usize {
        if self.wire == Wire::ChimeraKeyboard { 3 } else { 1 }
    }
    /// (slot, column, row) of every LED.
    fn leds(self) -> Vec<(usize, u8, u8)> {
        match self.wire {
            Wire::Mk9 => (0..113).filter(|s| !MK9_EMPTY.contains(s)).map(|s| (s, (s / 6) as u8, (s % 6) as u8)).collect(),
            Wire::Mek4 => (0..126).map(|s| (s, (s / 6) as u8, (s % 6) as u8)).collect(),
            _ => self.slots.iter().enumerate().map(|(s, &(c, r))| (s, c, r)).collect(),
        }
    }
    fn offset(self, slot: usize) -> usize {
        match self.wire {
            Wire::ChimeraKeyboard => slot / 9 * 33 + 6 + slot % 9 * 3,
            Wire::ChimeraMouse => 3 + slot * 3,
            Wire::Mk9 => 8 + slot * 3,
            Wire::Mek4 => 4 + slot * 3,
        }
    }
    fn take(self) -> Option<Vec<u8>> {
        let head: &[u8] = match self.wire {
            Wire::ChimeraKeyboard => &[0x08, 0x09, 0xF9, 0x00],
            Wire::ChimeraMouse => &[0x08, 0x2D, 0x00],
            _ => return None,
        };
        Some(padded(head, self.report_len()))
    }
    fn give_back(self) -> Option<Vec<u8>> {
        let head: &[u8] = match self.wire {
            Wire::ChimeraKeyboard => &[0x08, 0x09, 0xF9, 0x01],
            Wire::ChimeraMouse => &[0x08, 0x2D, 0x01],
            Wire::Mek4 => &[0x08, 0xF9, 0x01],
            Wire::Mk9 => return None,
        };
        Some(padded(head, self.report_len()))
    }
    fn kind(self) -> ChromaKind {
        if self.wire == Wire::ChimeraMouse { ChromaKind::Mouse } else { ChromaKind::Keyboard }
    }
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    v[..head.len()].copy_from_slice(head);
    v
}

/// The whole frame (all reports back to back), colours in LED order.
fn frame(m: Model, colors: &[Rgb]) -> Vec<u8> {
    let len = m.report_len();
    let mut f = vec![0u8; len * m.reports()];
    match m.wire {
        Wire::ChimeraKeyboard => {
            for r in 0..3 {
                f[r * len..r * len + 4].copy_from_slice(&[0x08, 0x08, 0xF8, r as u8 + 1]);
            }
        }
        Wire::ChimeraMouse => f[..3].copy_from_slice(&[0x08, 0x1D, 0x01]),
        Wire::Mk9 => f[..8].copy_from_slice(&[0x06, 0x08, 0, 0, 0x01, 0, 0x7A, 0x01]),
        Wire::Mek4 => f[..4].copy_from_slice(&[0x08, 0x0A, 0x7A, 0x01]),
    }
    for ((slot, _, _), c) in m.leds().into_iter().zip(colors) {
        let o = m.offset(slot);
        f[o..o + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    f
}

pub fn supported(pid: u16) -> bool {
    MODELS.iter().any(|m| m.pid == pid)
}

/// (key, every HID path of the device, model index).
pub fn scan(api: &HidApi) -> Vec<(String, Vec<std::ffi::CString>, usize)> {
    let mut out: Vec<(String, Vec<std::ffi::CString>, usize)> = Vec::new();
    for d in api.device_list().filter(|d| d.vendor_id() == VID) {
        let Some(i) = MODELS.iter().position(|m| m.pid == d.product_id()) else { continue };
        let key = format!("ibp:{:04X}:{}", d.product_id(), d.serial_number().unwrap_or(""));
        match out.iter_mut().find(|(k, _, _)| *k == key) {
            Some((_, paths, _)) => paths.push(d.path().to_owned()),
            None => out.push((key, vec![d.path().to_owned()], i)),
        }
    }
    out
}

pub fn open(api: &HidApi, paths: &[std::ffi::CString], key: &str, model: usize) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let m = MODELS[model];
    // The collection that takes the frame report is the right one.
    let probe = m.take().unwrap_or_else(|| frame(m, &[])[..m.report_len()].to_vec());
    let dev = paths
        .iter()
        .filter_map(|p| api.open_path(p).ok())
        .find(|d| d.send_feature_report(&probe).is_ok())
        .ok_or("no part of the device took a lighting report")?;
    let leds: Vec<Led> = m
        .leds()
        .into_iter()
        .map(|(s, c, r)| Led::at(format!("LED {}", s + 1), c as f32, r as f32))
        .collect();
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: m.name.into(),
        vendor: "iBUYPOWER".into(),
        backend: "iBUYPOWER HID",
        kind: m.kind(),
        leds,
        firmware: None,
        serial: None,
        notes: vec!["Untested: built from published protocol notes. Close the maker's app first.".into()],
    };
    Ok((desc, Box::new(Ibp { dev, m })))
}

struct Ibp {
    dev: HidDevice,
    m: Model,
}

impl Driver for Ibp {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let f = frame(self.m, out.colors);
        for r in f.chunks(self.m.report_len()) {
            self.dev.send_feature_report(r).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn min_interval(&self) -> Duration {
        if self.m.wire == Wire::Mek4 { Duration::from_millis(67) } else { Duration::from_millis(33) }
    }
    fn resumed(&mut self) {
        if let Some(t) = self.m.take() {
            let _ = self.dev.send_feature_report(&t);
        }
    }
}

impl Drop for Ibp {
    fn drop(&mut self) {
        if let Some(g) = self.m.give_back() {
            let _ = self.dev.send_feature_report(&g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let c = [Rgb { r: 1, g: 2, b: 3 }; 30];
        let kb = MODELS[0];
        let f = frame(kb, &c);
        assert_eq!(f.len(), 99);
        assert_eq!(&f[..9], &[0x08, 0x08, 0xF8, 1, 0, 0, 1, 2, 3]);
        assert_eq!(&f[33..37], &[0x08, 0x08, 0xF8, 2]);
        assert_eq!(&f[33 + 6..33 + 9], &[1, 2, 3]); // slot 9
        let mk9 = MODELS[4];
        assert_eq!(mk9.leds().len(), 103);
        let f = frame(mk9, &c);
        assert_eq!((f.len(), f[0], f[6], f[8]), (520, 0x06, 0x7A, 1));
        let mek4 = MODELS[6];
        assert_eq!((frame(mek4, &c).len(), mek4.leds().len()), (382, 126));
        assert!(supported(0x0200) && !supported(0x0300));
    }
}
