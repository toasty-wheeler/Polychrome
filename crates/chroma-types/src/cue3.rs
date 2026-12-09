//! Corsair CUE SDK 2.x/3.x: the devices Polychrome shows a game and how the
//! LED colours it sets land on the Chroma grids. Shared by the stand-in DLL
//! and the iCUE pipe server.

use crate::keys::{self, rgb};
use crate::{ChromaKind, Frame};
use std::collections::HashMap;

pub const CDT_MOUSE: i32 = 1;
pub const CDT_KEYBOARD: i32 = 2;
pub const CDT_HEADSET: i32 = 3;
pub const CDT_MOUSEMAT: i32 = 4;

pub const MOUSE_LEDS: [i32; 4] = [148, 149, 150, 151];
pub const HEADSET_LEDS: [i32; 2] = [152, 153];
/// Mousepad zones 1-15.
pub const PAD_FIRST: i32 = 155;

/// One device as the SDK describes it.
pub struct Device {
    pub ty: i32,
    pub model: &'static str,
    pub id: &'static str,
    pub physical_layout: i32,
    pub logical_layout: i32,
}

pub const DEVICES: [Device; 4] = [
    Device { ty: CDT_KEYBOARD, model: "Polychrome Keyboard", id: "polychrome-kb", physical_layout: 1, logical_layout: 1 },
    Device { ty: CDT_MOUSE, model: "Polychrome Mouse", id: "polychrome-mouse", physical_layout: 9, logical_layout: 0 },
    Device { ty: CDT_MOUSEMAT, model: "Polychrome Mousepad", id: "polychrome-pad", physical_layout: 0, logical_layout: 0 },
    Device { ty: CDT_HEADSET, model: "Polychrome Headset", id: "polychrome-headset", physical_layout: 0, logical_layout: 0 },
];

/// An LED and its rectangle (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Led {
    pub id: i32,
    pub top: f64,
    pub left: f64,
    pub height: f64,
    pub width: f64,
}

/// LEDs of device `dev` (index into [`DEVICES`]).
pub fn leds_of(dev: usize) -> Vec<Led> {
    let p = |id: i32, top: f64, left: f64| Led { id, top, left, height: 18.0, width: 18.0 };
    match dev {
        0 => keys::KEYS
            .iter()
            .filter(|k| k.cue != keys::NONE)
            .map(|k| p(k.cue as i32, k.row as f64 * 19.0, k.col as f64 * 19.0))
            .collect(),
        1 => vec![p(148, 70.0, 20.0), p(149, 10.0, 20.0), p(150, 40.0, 0.0), p(151, 40.0, 40.0)],
        2 => (0..15).map(|i| p(PAD_FIRST + i, 0.0, i as f64 * 20.0)).collect(),
        3 => vec![p(152, 0.0, 0.0), p(153, 0.0, 120.0)],
        _ => Vec::new(),
    }
}

/// Chroma frames for the LED colours a game has set (LED id -> RGB), one per
/// device it touched.
pub fn frames(colors: &HashMap<i32, (u8, u8, u8)>) -> Vec<(ChromaKind, Frame)> {
    let get = |id: i32| colors.get(&id).map(|&(r, g, b)| rgb(r, g, b));
    let mut out = Vec::new();
    // Keyboard
    let mut kb = vec![0u32; ChromaKind::Keyboard.len()];
    let mut any = false;
    for k in keys::KEYS.iter().filter(|k| k.cue != keys::NONE) {
        if let Some(c) = get(k.cue as i32) {
            kb[k.row * 22 + k.col] = c;
            any = true;
        }
    }
    if any {
        out.push((ChromaKind::Keyboard, Frame::Colors(kb)));
    }
    // Mouse: B1 logo + backlight, B2 scroll wheel, B3/B4 the sides.
    if MOUSE_LEDS.iter().any(|id| colors.contains_key(id)) {
        let mut m = vec![0u32; ChromaKind::Mouse.len()];
        let mut put = |r: usize, c: usize, v: Option<u32>| {
            if let Some(v) = v {
                m[r * 7 + c] = v;
            }
        };
        put(7, 3, get(148));
        put(4, 3, get(148));
        put(2, 3, get(149));
        for r in 1..8 {
            put(r, 0, get(150));
            put(r, 6, get(151));
        }
        out.push((ChromaKind::Mouse, Frame::Colors(m)));
    }
    // Mousepad: 15 zones stretched over 20 LEDs.
    if (PAD_FIRST..PAD_FIRST + 15).any(|id| colors.contains_key(&id)) {
        let p = (0..20).map(|i| get(PAD_FIRST + (i * 15 / 20) as i32).unwrap_or(0)).collect();
        out.push((ChromaKind::Mousepad, Frame::Colors(p)));
    }
    // Headset: left cup on the first LEDs, right cup on the rest.
    if HEADSET_LEDS.iter().any(|id| colors.contains_key(id)) {
        let (l, r) = (get(152).unwrap_or(0), get(153).unwrap_or(0));
        out.push((ChromaKind::Headset, Frame::Colors(vec![l, l, r, r, r])));
    }
    out
}

/// LED id of a letter key ('a'..'z'), like Corsair's own lookup.
pub fn led_for_letter(ch: u8) -> Option<i32> {
    let ch = ch.to_ascii_uppercase();
    if !ch.is_ascii_uppercase() {
        return None;
    }
    // HID usage 0x04 is 'A'.
    keys::by_hid(0x04 + (ch - b'A') as u32).map(|k| k.cue as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_and_frames() {
        assert_eq!(led_for_letter(b'a'), Some(38));
        let mut c = HashMap::new();
        c.insert(38, (255, 0, 0));
        c.insert(149, (0, 0, 255));
        let f = frames(&c);
        let kb = f.iter().find(|(k, _)| *k == ChromaKind::Keyboard).unwrap();
        let mut want = vec![0; 132];
        want[3 * 22 + 2] = rgb(255, 0, 0);
        assert_eq!(kb.1, Frame::Colors(want));
        assert!(f.iter().any(|(k, _)| *k == ChromaKind::Mouse));
        assert_eq!(leds_of(0).len(), keys::KEYS.iter().filter(|k| k.cue != keys::NONE).count());
    }
}
