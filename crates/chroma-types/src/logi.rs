//! Logitech LED SDK lighting state, shared by the wrapper DLL (games call the
//! LogiLed* functions in it directly) and the G HUB stand-in (games load
//! Logitech's own signed DLL, which sends the same calls to Polychrome over
//! a WebSocket). Every call updates the state and returns the frames to show:
//! per-key data goes to the keyboard, whole-device colours to the rest.

use crate::keys::{self, rgb};
use crate::{ChromaKind, Frame};
use std::collections::{HashMap, HashSet};

pub const DEV_MONO: i32 = 1;
pub const DEV_RGB: i32 = 2;
pub const DEV_PERKEY: i32 = 4;
pub const DEV_ALL: i32 = 7;
pub const BITMAP_BYTES: usize = 21 * 6 * 4;

/// Logitech's own device numbers for `LogiLedSetLightingForTargetZone`.
pub const ZONE_KEYBOARD: i32 = 0;
pub const ZONE_MOUSE: i32 = 3;
pub const ZONE_MOUSEMAT: i32 = 4;
pub const ZONE_HEADSET: i32 = 8;
pub const ZONE_SPEAKER: i32 = 0xE;

#[derive(Clone, Default)]
struct Lights {
    /// Keyboard grid, `None` until the game first sets it.
    kb: Option<Vec<u32>>,
    /// Whole-device colour of the other devices.
    rest: Option<u32>,
    zones: HashMap<ChromaKind, u32>,
}

pub struct LogiState {
    now: Lights,
    saved: Option<Lights>,
    saved_keys: HashMap<u32, u32>,
    excluded: HashSet<u32>,
    pub target: i32,
}

impl Default for LogiState {
    fn default() -> Self {
        Self {
            now: Lights::default(),
            saved: None,
            saved_keys: HashMap::new(),
            excluded: HashSet::new(),
            target: DEV_ALL,
        }
    }
}

pub type Frames = Vec<(ChromaKind, Frame)>;

/// 0-100 percent to 0-255.
pub fn pct(v: i32) -> u8 {
    keys::clamp8(v.clamp(0, 100) * 255 / 100)
}

pub fn pct_color(r: i32, g: i32, b: i32) -> u32 {
    rgb(pct(r), pct(g), pct(b))
}

impl LogiState {
    fn kb(&mut self) -> &mut Vec<u32> {
        let base = self.now.rest.unwrap_or(0);
        self.now.kb.get_or_insert_with(|| vec![base; ChromaKind::Keyboard.len()])
    }

    fn put_key(&mut self, k: &keys::Key, c: u32) {
        let i = k.row * 22 + k.col;
        self.kb()[i] = c;
    }

    /// What the devices should show now.
    pub fn frames(&self) -> Frames {
        let mut out = Vec::new();
        if let Some(kb) = &self.now.kb {
            out.push((ChromaKind::Keyboard, Frame::Colors(kb.clone())));
        }
        for kind in [
            ChromaKind::Mouse,
            ChromaKind::Mousepad,
            ChromaKind::Headset,
            ChromaKind::Keypad,
            ChromaKind::ChromaLink,
        ] {
            if let Some(c) = self.now.zones.get(&kind).copied().or(self.now.rest) {
                out.push((kind, Frame::Colors(vec![c; kind.len()])));
            }
        }
        out
    }

    pub fn reset(&mut self) {
        self.now = Lights::default();
    }

    pub fn save(&mut self) {
        self.saved = Some(self.now.clone());
    }

    pub fn restore(&mut self) -> bool {
        match self.saved.clone() {
            Some(l) => {
                self.now = l;
                true
            }
            None => false,
        }
    }

    /// One colour for every device in the current target.
    pub fn set_all(&mut self, c: u32) {
        if self.target & DEV_PERKEY != 0 {
            self.now.kb = Some(vec![c; ChromaKind::Keyboard.len()]);
        }
        if self.target & (DEV_MONO | DEV_RGB) != 0 {
            self.now.rest = Some(c);
            self.now.zones.clear();
        }
    }

    /// `pixel(slot)` gives the colour of bitmap slot 0..126.
    pub fn set_bitmap(&mut self, pixel: impl Fn(usize) -> Option<u32>) {
        for slot in 0..(21 * 6) as u32 {
            let Some(k) = keys::by_bmp(slot) else { continue };
            if self.excluded.contains(&k.logi) {
                continue;
            }
            if let Some(c) = pixel(slot as usize) {
                self.put_key(k, c);
            }
        }
    }

    /// The 21x6 BGRA bitmap a game hands the SDK.
    pub fn set_bitmap_bgra(&mut self, b: &[u8]) {
        if b.len() < BITMAP_BYTES {
            return;
        }
        self.set_bitmap(|slot| {
            let p = slot * 4;
            Some(rgb(b[p + 2], b[p + 1], b[p]))
        });
    }

    /// By Logitech key name (scan code, 0x100 added for extended keys).
    pub fn set_key(&mut self, name: u32, c: u32) -> bool {
        match keys::by_logi(name) {
            Some(k) => {
                self.put_key(k, c);
                true
            }
            None => false,
        }
    }

    pub fn save_key(&mut self, name: u32) -> bool {
        let Some(k) = keys::by_logi(name) else { return false };
        let c = self.kb()[k.row * 22 + k.col];
        self.saved_keys.insert(name, c);
        true
    }

    pub fn restore_key(&mut self, name: u32) -> bool {
        let Some(k) = keys::by_logi(name) else { return false };
        if let Some(c) = self.saved_keys.get(&name).copied() {
            self.put_key(k, c);
        }
        true
    }

    pub fn exclude(&mut self, names: &[u32]) {
        self.excluded.clear();
        self.excluded.extend(names);
    }

    /// Zones of a device type: keyboards are split into five column bands
    /// (G213-style, zone 0 is the whole board), other devices take the
    /// colour as a whole.
    pub fn set_zone(&mut self, device: i32, zone: i32, c: u32) -> bool {
        let kind = match device {
            ZONE_KEYBOARD => {
                let kb = self.kb();
                for row in 0..6 {
                    for col in 0..22 {
                        if zone <= 0 || zone > 5 || (col * 5 / 22) as i32 == zone - 1 {
                            kb[row * 22 + col] = c;
                        }
                    }
                }
                return true;
            }
            ZONE_MOUSE => ChromaKind::Mouse,
            ZONE_MOUSEMAT => ChromaKind::Mousepad,
            ZONE_HEADSET => ChromaKind::Headset,
            ZONE_SPEAKER => ChromaKind::ChromaLink,
            _ => return false,
        };
        self.now.zones.insert(kind, c);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_and_keys_land() {
        let mut s = LogiState::default();
        let mut bmp = vec![0u8; BITMAP_BYTES];
        // Slot 64 is A: B, G, R, A
        bmp[64 * 4..64 * 4 + 4].copy_from_slice(&[0x30, 0x20, 0x10, 0xFF]);
        s.set_bitmap_bgra(&bmp);
        assert_eq!(s.now.kb.as_ref().unwrap()[3 * 22 + 2], rgb(0x10, 0x20, 0x30));
        assert!(s.set_key(keys::dik_to_logi(0xC8), rgb(255, 0, 0))); // DIK_UP
        assert_eq!(s.now.kb.as_ref().unwrap()[4 * 22 + 16], rgb(255, 0, 0));
        s.target = DEV_RGB;
        s.set_all(rgb(0, 0, 9));
        let f = s.frames();
        assert!(f.iter().any(|(k, _)| *k == ChromaKind::Mouse));
    }
}
