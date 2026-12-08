//! One table tying each keyboard key to its cell on the Chroma 6x22 keyboard
//! grid and to the ids the other lighting SDKs use for it, so their per-key
//! calls land on the right key.

/// Nothing in that SDK for this key.
pub const NONE: u32 = u32::MAX;

pub struct Key {
    /// Logitech key name (a scan code, 0x100 added for extended keys).
    pub logi: u32,
    /// Slot in Logitech's 21x6 lighting bitmap.
    pub bmp: u32,
    /// Corsair `CorsairLedId`.
    pub cue: u32,
    /// USB HID usage (keyboard page).
    pub hid: u32,
    pub row: usize,
    pub col: usize,
}

const fn k(logi: u32, bmp: u32, cue: u32, hid: u32, row: usize, col: usize) -> Key {
    Key { logi, bmp, cue, hid, row, col }
}

#[rustfmt::skip]
pub static KEYS: &[Key] = &[
    // Function row
    k(0x01, 0, 1, 0x29, 0, 1),     // Esc
    k(0x3B, 1, 2, 0x3A, 0, 3),     // F1
    k(0x3C, 2, 3, 0x3B, 0, 4),
    k(0x3D, 3, 4, 0x3C, 0, 5),
    k(0x3E, 4, 5, 0x3D, 0, 6),
    k(0x3F, 5, 6, 0x3E, 0, 7),
    k(0x40, 6, 7, 0x3F, 0, 8),
    k(0x41, 7, 8, 0x40, 0, 9),
    k(0x42, 8, 9, 0x41, 0, 10),
    k(0x43, 9, 10, 0x42, 0, 11),
    k(0x44, 10, 11, 0x43, 0, 12),
    k(0x57, 11, 12, 0x44, 0, 13),  // F11
    k(0x58, 12, 73, 0x45, 0, 14),  // F12
    k(0x137, 13, 74, 0x46, 0, 15), // Print Screen
    k(0x46, 14, 75, 0x47, 0, 16),  // Scroll Lock
    k(0x145, 15, 76, 0x48, 0, 17), // Pause
    // Number row
    k(0x29, 21, 13, 0x35, 1, 1),   // `
    k(0x02, 22, 14, 0x1E, 1, 2),   // 1
    k(0x03, 23, 15, 0x1F, 1, 3),
    k(0x04, 24, 16, 0x20, 1, 4),
    k(0x05, 25, 17, 0x21, 1, 5),
    k(0x06, 26, 18, 0x22, 1, 6),
    k(0x07, 27, 19, 0x23, 1, 7),
    k(0x08, 28, 20, 0x24, 1, 8),
    k(0x09, 29, 21, 0x25, 1, 9),
    k(0x0A, 30, 22, 0x26, 1, 10),  // 9
    k(0x0B, 31, 23, 0x27, 1, 11),  // 0
    k(0x0C, 32, 24, 0x2D, 1, 12),  // -
    k(0x0D, 33, 85, 0x2E, 1, 13),  // =
    k(0x0E, 34, 87, 0x2A, 1, 14),  // Backspace
    k(0x152, 35, 77, 0x49, 1, 15), // Insert
    k(0x147, 36, 78, 0x4A, 1, 16), // Home
    k(0x149, 37, 79, 0x4B, 1, 17), // Page Up
    k(0x45, 38, 103, 0x53, 1, 18), // Num Lock
    k(0x135, 39, 104, 0x54, 1, 19),// Num /
    k(0x37, 40, 105, 0x55, 1, 20), // Num *
    k(0x4A, 41, 106, 0x56, 1, 21), // Num -
    // Top letter row
    k(0x0F, 42, 25, 0x2B, 2, 1),   // Tab
    k(0x10, 43, 26, 0x14, 2, 2),   // Q
    k(0x11, 44, 27, 0x1A, 2, 3),   // W
    k(0x12, 45, 28, 0x08, 2, 4),   // E
    k(0x13, 46, 29, 0x15, 2, 5),   // R
    k(0x14, 47, 30, 0x17, 2, 6),   // T
    k(0x15, 48, 31, 0x1C, 2, 7),   // Y
    k(0x16, 49, 32, 0x18, 2, 8),   // U
    k(0x17, 50, 33, 0x0C, 2, 9),   // I
    k(0x18, 51, 34, 0x12, 2, 10),  // O
    k(0x19, 52, 35, 0x13, 2, 11),  // P
    k(0x1A, 53, 36, 0x2F, 2, 12),  // [
    k(0x1B, 54, 80, 0x30, 2, 13),  // ]
    k(0x2B, 55, 81, 0x31, 2, 14),  // \
    k(0x153, 56, 88, 0x4C, 2, 15), // Delete
    k(0x14F, 57, 89, 0x4D, 2, 16), // End
    k(0x151, 58, 90, 0x4E, 2, 17), // Page Down
    k(0x47, 59, 109, 0x5F, 2, 18), // Num 7
    k(0x48, 60, 110, 0x60, 2, 19), // Num 8
    k(0x49, 61, 111, 0x61, 2, 20), // Num 9
    k(0x4E, 62, 107, 0x57, 2, 21), // Num +
    // Home row
    k(0x3A, 63, 37, 0x39, 3, 1),   // Caps Lock
    k(0x1E, 64, 38, 0x04, 3, 2),   // A
    k(0x1F, 65, 39, 0x16, 3, 3),   // S
    k(0x20, 66, 40, 0x07, 3, 4),   // D
    k(0x21, 67, 41, 0x09, 3, 5),   // F
    k(0x22, 68, 42, 0x0A, 3, 6),   // G
    k(0x23, 69, 43, 0x0B, 3, 7),   // H
    k(0x24, 70, 44, 0x0D, 3, 8),   // J
    k(0x25, 71, 45, 0x0E, 3, 9),   // K
    k(0x26, 72, 46, 0x0F, 3, 10),  // L
    k(0x27, 73, 47, 0x33, 3, 11),  // ;
    k(0x28, 74, 48, 0x34, 3, 12),  // '
    k(NONE, 75, 82, 0x32, 3, 13),  // ISO #
    k(0x1C, 76, 83, 0x28, 3, 14),  // Enter
    k(0x4B, 80, 113, 0x5C, 3, 18), // Num 4
    k(0x4C, 81, 114, 0x5D, 3, 19), // Num 5
    k(0x4D, 82, 115, 0x5E, 3, 20), // Num 6
    // Bottom letter row
    k(0x2A, 84, 49, 0xE1, 4, 1),   // Left Shift
    k(0x56, 85, 50, 0x64, 4, 2),   // ISO \
    k(0x2C, 86, 51, 0x1D, 4, 3),   // Z
    k(0x2D, 87, 52, 0x1B, 4, 4),   // X
    k(0x2E, 88, 53, 0x06, 4, 5),   // C
    k(0x2F, 89, 54, 0x19, 4, 6),   // V
    k(0x30, 90, 55, 0x05, 4, 7),   // B
    k(0x31, 91, 56, 0x11, 4, 8),   // N
    k(0x32, 92, 57, 0x10, 4, 9),   // M
    k(0x33, 93, 58, 0x36, 4, 10),  // ,
    k(0x34, 94, 59, 0x37, 4, 11),  // .
    k(0x35, 95, 60, 0x38, 4, 12),  // /
    k(0x73, 96, 84, 0x87, 4, 13),  // JIS Ro
    k(0x36, 97, 91, 0xE5, 4, 14),  // Right Shift
    k(0x148, 99, 93, 0x52, 4, 16), // Up
    k(0x4F, 101, 116, 0x59, 4, 18),// Num 1
    k(0x50, 102, 117, 0x5A, 4, 19),// Num 2
    k(0x51, 103, 118, 0x5B, 4, 20),// Num 3
    k(0x11C, 104, 108, 0x58, 4, 21),// Num Enter
    // Space row
    k(0x1D, 105, 61, 0xE0, 5, 1),  // Left Ctrl
    k(0x15B, 106, 62, 0xE3, 5, 2), // Left Windows
    k(0x38, 107, 63, 0xE2, 5, 3),  // Left Alt
    k(0x7B, 109, 64, 0x8B, 5, 4),  // JIS Muhenkan
    k(0x39, 110, 65, 0x2C, 5, 7),  // Space
    k(0x79, 113, 66, 0x8A, 5, 9),  // JIS Henkan
    k(0x70, 114, 67, 0x88, 5, 10), // JIS Kana
    k(0x138, 116, 68, 0xE6, 5, 11),// Right Alt
    k(0x15C, 117, 69, 0xE7, 5, 12),// Right Windows
    k(0x15D, 118, 70, 0x65, 5, 13),// Menu
    k(0x11D, 119, 92, 0xE4, 5, 14),// Right Ctrl
    k(0x14B, 120, 94, 0x50, 5, 15),// Left
    k(0x150, 121, 95, 0x51, 5, 16),// Down
    k(0x14D, 122, 96, 0x4F, 5, 17),// Right
    k(0x52, 123, 119, 0x62, 5, 19),// Num 0
    k(0x53, 124, 120, 0x63, 5, 20),// Num .
    // Macro keys down the left edge, and the logo
    k(0xFFF1, NONE, 121, NONE, 1, 0),
    k(0xFFF2, NONE, 122, NONE, 2, 0),
    k(0xFFF3, NONE, 123, NONE, 3, 0),
    k(0xFFF4, NONE, 124, NONE, 4, 0),
    k(0xFFF5, NONE, 125, NONE, 5, 0),
    k(0xFFFF1, NONE, 154, NONE, 0, 20), // logo
];

pub fn by_logi(name: u32) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.logi == name && name != NONE)
}

pub fn by_bmp(slot: u32) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.bmp == slot && slot != NONE)
}

#[cfg(test)]
pub fn by_cue(id: u32) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.cue == id && id != NONE)
}

pub fn by_hid(usage: u32) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.hid == usage && usage != NONE)
}

/// DirectInput scan code (0x80 set for extended keys) to the Logitech key name.
pub fn dik_to_logi(code: u32) -> u32 {
    if code & 0x80 != 0 {
        0x100 | (code & 0x7F)
    } else {
        code
    }
}

/// COLORREF from 0-255 channels.
pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

pub fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        let mut cells = std::collections::HashSet::new();
        for k in KEYS {
            assert!(k.row < 6 && k.col < 22);
            assert!(cells.insert((k.row, k.col)), "two keys on {},{}", k.row, k.col);
            if k.bmp != NONE {
                assert!(k.bmp < 21 * 6);
            }
        }
        for f in [|k: &Key| k.logi, |k: &Key| k.bmp, |k: &Key| k.cue, |k: &Key| k.hid] {
            let mut seen = std::collections::HashSet::new();
            for k in KEYS {
                let v = f(k);
                assert!(v == NONE || seen.insert(v), "duplicate id {v:#x}");
            }
        }
        assert_eq!(by_logi(dik_to_logi(0xC8)).map(|k| (k.row, k.col)), Some((4, 16)));
        assert_eq!(by_cue(38).map(|k| (k.row, k.col)), Some((3, 2)));
    }
}
