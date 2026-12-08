//! Direct USB HID control of Razer devices, no Razer drivers or services needed.
//!
//! Razer devices take 90-byte feature reports (documented by the OpenRazer
//! project): status, transaction id, remaining packets, protocol type, data
//! size, command class, command id, 80 argument bytes, XOR checksum, reserved.

use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const RAZER_VID: u16 = 0x1532;

const REPORT_LEN: usize = 90;
const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
/// LEDs per frame report (80 argument bytes minus the row header).
const FRAME_CHUNK: usize = 25;

/// How a model's LED matrix maps onto the Chroma SDK grid.
#[derive(Clone, Copy, Debug)]
pub enum Layout {
    /// Full-size keyboard whose 6x22 matrix is the Chroma keyboard grid.
    Keyboard,
    /// Keyboard whose matrix is the Chroma grid offset by (+1 row, +1 col),
    /// e.g. 60% / 65% boards. The key at (0,0) is Esc.
    KeyboardCompact,
    /// 60% board whose matrix is the Chroma grid offset by +1 row only:
    /// column 0 is empty and Esc is at (0,1) (Huntsman Mini, per OpenRGB).
    Keyboard60,
    /// Single-row matrix; each column is one LED with a fixed Chroma cell and name.
    Leds(&'static [(&'static str, usize, usize)]),
    /// Single-row strip mapped 1:1 onto a one-row Chroma grid (mousepads, docks...).
    Strip,
    /// Plain rows x cols grid scaled onto the Chroma grid (models from the
    /// OpenRazer table without a drawn layout).
    Grid,
    /// Unknown model: one zone, set with the extended "static colour" effect.
    SingleZone,
    /// A model OpenRazer lights as whole zones (devices/razer_zones.rs):
    /// one LED per zone, each set with the model's static-colour command.
    Zones(&'static [Zone], StaticCmd),
}

/// A lighting zone of a zone-lit model (OpenRazer's LED ids). Not every
/// variant appears in the current table; all are kept so a regenerated
/// table compiles whatever OpenRazer adds.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Logo,
    Scroll,
    Backlight,
    Left,
    Right,
    /// The whole device as one zone.
    Whole,
}

impl Zone {
    pub fn led_id(self) -> u8 {
        match self {
            Zone::Scroll => 0x01,
            Zone::Logo => 0x04,
            Zone::Backlight => 0x05,
            Zone::Right => 0x10,
            Zone::Left => 0x11,
            Zone::Whole => 0x00,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Zone::Logo => "Logo",
            Zone::Scroll => "Scroll wheel",
            Zone::Backlight => "Backlight",
            Zone::Left => "Left side",
            Zone::Right => "Right side",
            Zone::Whole => "Lighting",
        }
    }

    /// Where the zone sits when drawn (a mouse seen from above).
    fn pos(self) -> (f32, f32) {
        match self {
            Zone::Scroll => (1.5, 0.0),
            Zone::Backlight => (1.5, 1.5),
            Zone::Logo => (1.5, 3.0),
            Zone::Left => (0.0, 1.5),
            Zone::Right => (3.0, 1.5),
            Zone::Whole => (0.0, 0.0),
        }
    }
}

/// How a zone-lit model takes a static colour (OpenRazer's request names).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticCmd {
    /// LED state, colour, then effect "static" (class 0x03, ids 0x00/0x01/0x02;
    /// razer_chroma_standard_set_led_*), per zone. Older mice.
    StandardLed,
    /// Extended matrix effect "static" (class 0x0F id 0x02), per zone.
    Extended,
    /// Mouse extended matrix effect "static" (class 0x03 id 0x0D), per zone.
    MouseExtended,
    /// Standard matrix effect "static" (class 0x03 id 0x0A), whole device.
    StandardMatrix,
}

/// One device of the zone table (devices/razer_zones.rs).
#[derive(Clone, Copy, Debug)]
pub struct ZoneEntry {
    pub pid: u16,
    pub name: &'static str,
    pub kind: ChromaKind,
    pub zones: &'static [Zone],
    pub cmd: StaticCmd,
    pub tid: u8,
}

/// How a device takes per-LED frames (OpenRazer's names in brackets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    /// Class 0x0F, data size 0x47 (extended matrix).
    Extended,
    /// Class 0x0F, data size = row + 5 (extended matrix, custom_frame2).
    ExtendedExact,
    /// Class 0x03 frame 0x0B (standard matrix, older devices).
    Standard,
    /// Class 0x03 frame 0x0C, one row (misc one-row devices).
    OneRow,
}

/// One device of the OpenRazer table (devices/razer_db.rs).
#[derive(Clone, Copy, Debug)]
pub struct DbEntry {
    pub pid: u16,
    pub name: &'static str,
    pub kind: ChromaKind,
    pub rows: u8,
    pub cols: u8,
    pub tid: u8,
    pub proto: Proto,
    /// Custom-frame mode is set with the standard (0x03) command.
    pub std_effect: bool,
    /// Must be put in "driver mode" before it takes frames.
    pub driver_mode: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub kind: ChromaKind,
    pub rows: u8,
    pub cols: u8,
    /// Transaction id the device answers to (0 = probe for it).
    pub tid: u8,
    pub layout: Layout,
    /// Confirmed on real hardware by this project.
    pub tested: bool,
    pub proto: Proto,
    pub std_effect: bool,
    pub driver_mode: bool,
}

const MOUSE_SCROLL_LOGO: &[(&str, usize, usize)] = &[("Scroll wheel", 2, 3), ("Logo", 7, 3)];
const MOUSE_LOGO: &[(&str, usize, usize)] = &[("Logo", 7, 3)];
const BASILISK_V3: &[(&str, usize, usize)] = &[
    ("Scroll wheel", 2, 3),
    ("Logo", 7, 3),
    ("Underglow 1", 1, 0),
    ("Underglow 2", 3, 0),
    ("Underglow 3", 5, 0),
    ("Underglow 4", 7, 0),
    ("Underglow 5", 8, 2),
    ("Underglow 6", 8, 4),
    ("Underglow 7", 7, 6),
    ("Underglow 8", 5, 6),
    ("Underglow 9", 3, 6),
];

macro_rules! m {
    ($pid:expr, $name:expr, $kind:ident, $rows:expr, $cols:expr, $tid:expr, $layout:expr) => {
        Model {
            pid: $pid,
            name: $name,
            kind: ChromaKind::$kind,
            rows: $rows,
            cols: $cols,
            tid: $tid,
            layout: $layout,
            tested: false,
            proto: Proto::Extended,
            std_effect: false,
            driver_mode: false,
        }
    };
}

/// Known models. Matrix sizes and transaction ids follow OpenRazer's data;
/// only entries with `tested: true` have been checked on real hardware.
pub static MODELS: &[Model] = &[
    Model {
        pid: 0x0257,
        name: "Razer Huntsman Mini",
        kind: ChromaKind::Keyboard,
        rows: 5,
        cols: 15,
        tid: 0x3F, // OpenRazer's value (was 0x1F, which also works)
        layout: Layout::Keyboard60,
        tested: true,
        proto: Proto::Extended,
        std_effect: false,
        driver_mode: false,
    },
    m!(
        0x0282,
        "Razer Huntsman Mini Analog",
        Keyboard,
        5,
        15,
        0x1F,
        Layout::Keyboard60
    ),
    m!(
        0x0227,
        "Razer Huntsman",
        Keyboard,
        6,
        22,
        0x3F,
        Layout::Keyboard
    ),
    m!(
        0x0226,
        "Razer Huntsman Elite",
        Keyboard,
        6,
        22,
        0x3F,
        Layout::Keyboard
    ),
    m!(
        0x0243,
        "Razer Huntsman Tournament Edition",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x026C,
        "Razer Huntsman V2",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x026B,
        "Razer Huntsman V2 TKL",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x0266,
        "Razer Huntsman V2 Analog",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x0241,
        "Razer BlackWidow (2019)",
        Keyboard,
        6,
        22,
        0x3F,
        Layout::Keyboard
    ),
    m!(
        0x024E,
        "Razer BlackWidow V3",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x0A24,
        "Razer BlackWidow V3 TKL",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x0258,
        "Razer BlackWidow V3 Mini",
        Keyboard,
        5,
        16,
        0x9F,
        Layout::KeyboardCompact
    ),
    m!(
        0x0287,
        "Razer BlackWidow V4",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x025D,
        "Razer Ornata V2",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x02A1,
        "Razer Ornata V3",
        Keyboard,
        6,
        22,
        0x1F,
        Layout::Keyboard
    ),
    m!(
        0x0203,
        "Razer BlackWidow Chroma",
        Keyboard,
        6,
        22,
        0xFF,
        Layout::Keyboard
    ),
    m!(
        0x0221,
        "Razer BlackWidow Chroma V2",
        Keyboard,
        6,
        22,
        0xFF,
        Layout::Keyboard
    ),
    m!(
        0x0228,
        "Razer BlackWidow Elite",
        Keyboard,
        6,
        22,
        0x3F,
        Layout::Keyboard
    ),
    m!(
        0x0084,
        "Razer DeathAdder V2",
        Mouse,
        1,
        2,
        0x3F,
        Layout::Leds(MOUSE_SCROLL_LOGO)
    ),
    m!(
        0x008C,
        "Razer DeathAdder V2 Mini",
        Mouse,
        1,
        1,
        0x3F,
        Layout::Leds(MOUSE_LOGO)
    ),
    m!(
        0x0085,
        "Razer Basilisk V2",
        Mouse,
        1,
        2,
        0x3F,
        Layout::Leds(MOUSE_SCROLL_LOGO)
    ),
    m!(
        0x0099,
        "Razer Basilisk V3",
        Mouse,
        1,
        11,
        0x1F,
        Layout::Leds(BASILISK_V3)
    ),
    m!(
        0x0078,
        "Razer Viper",
        Mouse,
        1,
        1,
        0x3F,
        Layout::Leds(MOUSE_LOGO)
    ),
    m!(
        0x007A,
        "Razer Viper Ultimate (wired)",
        Mouse,
        1,
        1,
        0x3F,
        Layout::Leds(MOUSE_LOGO)
    ),
    m!(
        0x007B,
        "Razer Viper Ultimate (wireless)",
        Mouse,
        1,
        1,
        0x3F,
        Layout::Leds(MOUSE_LOGO)
    ),
    m!(
        0x0C04,
        "Razer Firefly V2",
        Mousepad,
        1,
        19,
        0x1F,
        Layout::Strip
    ),
    m!(
        0x0C02,
        "Razer Goliathus Chroma",
        Mousepad,
        1,
        1,
        0x3F,
        Layout::Strip
    ),
    m!(
        0x0C06,
        "Razer Goliathus Chroma 3XL",
        Mousepad,
        1,
        1,
        0x1F,
        Layout::Strip
    ),
    m!(
        0x0F08,
        "Razer Base Station Chroma",
        Mousepad,
        1,
        15,
        0x3F,
        Layout::Strip
    ),
    m!(
        0x0F20,
        "Razer Base Station V2 Chroma",
        Mousepad,
        1,
        15,
        0x1F,
        Layout::Strip
    ),
];

/// A model: the drawn layouts above, completed with the OpenRazer table
/// (matrix size, transaction id, command set). Models tested on real
/// hardware keep their own size and transaction id.
pub fn model_for(pid: u16) -> Model {
    let db = super::razer_db::DB.iter().find(|e| e.pid == pid);
    let own = MODELS.iter().copied().find(|m| m.pid == pid);
    match (own, db) {
        (Some(mut m), Some(e)) => {
            m.proto = e.proto;
            m.std_effect = e.std_effect;
            m.driver_mode = e.driver_mode;
            if !m.tested {
                m.tid = e.tid;
                m.rows = e.rows;
                m.cols = e.cols;
                // A drawn keyboard layout needs a key matrix (not lighting zones).
                if matches!(m.layout, Layout::Keyboard | Layout::KeyboardCompact | Layout::Keyboard60) && e.rows < 5 {
                    m.layout = Layout::Grid;
                }
            }
            m
        }
        (Some(m), None) => m,
        (None, Some(e)) => {
            let keyboard_matrix = e.kind == ChromaKind::Keyboard
                && (6..=9).contains(&e.rows)
                && (e.cols == 22 || e.cols == 23 || e.cols == 18)
                && !e.name.contains("Blade");
            Model {
                pid,
                name: e.name,
                kind: e.kind,
                rows: e.rows,
                cols: e.cols,
                tid: e.tid,
                layout: if keyboard_matrix { Layout::Keyboard } else { Layout::Grid },
                tested: false,
                proto: e.proto,
                std_effect: e.std_effect,
                driver_mode: e.driver_mode,
            }
        }
        (None, None) if super::razer_zones::ZONES.iter().any(|e| e.pid == pid) => {
            let e = super::razer_zones::ZONES.iter().find(|e| e.pid == pid).unwrap();
            Model {
                pid,
                name: e.name,
                kind: e.kind,
                rows: 1,
                cols: e.zones.len() as u8,
                tid: e.tid,
                layout: Layout::Zones(e.zones, e.cmd),
                tested: false,
                proto: Proto::Extended,
                std_effect: false,
                driver_mode: false,
            }
        }
        (None, None) => Model {
            pid,
            name: "Razer device",
            kind: ChromaKind::ChromaLink,
            rows: 1,
            cols: 1,
            tid: 0,
            layout: Layout::SingleZone,
            tested: false,
            proto: Proto::Extended,
            std_effect: false,
            driver_mode: false,
        },
    }
}

/// Chroma keyboard grid key names (6x22), used for labels and compact mapping.
pub const KEY_NAMES: [[&str; 22]; 6] = [
    [
        "", "Esc", "", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
        "PrtSc", "ScrLk", "Pause", "", "", "Logo", "",
    ],
    [
        "M1", "`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "Bksp", "Ins",
        "Home", "PgUp", "NumLk", "/", "*", "-",
    ],
    [
        "M2", "Tab", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "\\", "Del",
        "End", "PgDn", "7", "8", "9", "+",
    ],
    [
        "M3", "Caps", "A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "#", "Enter", "", "",
        "", "4", "5", "6", "",
    ],
    [
        "M4", "Shift", "\\", "Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "", "Shift", "",
        "Up", "", "1", "2", "3", "Enter",
    ],
    [
        "M5", "Ctrl", "Win", "Alt", "", "", "", "Space", "", "", "", "Alt", "Fn", "Menu", "Ctrl",
        "Left", "Down", "Right", "", "0", ".", "",
    ],
];

/// Keys that only exist on ISO boards (the key left of Z and the one left of
/// Enter). Drawn layouts are ANSI, so these matrix slots are left out.
fn iso_only(cr: usize, cc: usize) -> bool {
    matches!((cr, cc), (3, 13) | (4, 2))
}

fn key_width(cr: usize, cc: usize) -> f32 {
    match (cr, KEY_NAMES[cr][cc]) {
        (1, "Bksp") => 2.0,
        (2, "Tab") | (2, "\\") => 1.5,
        (3, "Caps") => 1.75,
        (3, "Enter") => 2.25,
        (4, "Shift") if cc < 5 => 2.25,
        (4, "Shift") => 2.75,
        (5, "Space") => 6.25,
        (5, _) => 1.25,
        _ => 1.0,
    }
}

/// Left edge and width of a key, in key units (ANSI layout with the usual
/// gaps before the F-key groups, the navigation block and the numpad).
fn key_geom(cr: usize, cc: usize) -> (f32, f32) {
    let f = |v: usize, base: usize| (v - base) as f32;
    if cc == 0 {
        return (-1.5, 1.0);
    }
    if cr == 0 {
        let x = match cc {
            1 => 0.0,
            3..=6 => 2.0 + f(cc, 3),
            7..=10 => 6.5 + f(cc, 7),
            11..=14 => 11.0 + f(cc, 11),
            15..=17 => 15.25 + f(cc, 15),
            _ => 18.5 + f(cc, 18),
        };
        return (x, 1.0);
    }
    if cc >= 15 {
        let x = if cc <= 17 {
            15.25 + f(cc, 15)
        } else {
            18.5 + f(cc, 18)
        };
        return (x, 1.0);
    }
    let x = (1..cc)
        .filter(|&k| !KEY_NAMES[cr][k].is_empty() && !iso_only(cr, k))
        .map(|k| key_width(cr, k))
        .sum();
    (x, key_width(cr, cc))
}

/// Top-row keys of the boards with extra rows (Huntsman Elite / V2 Analog,
/// BlackWidow V4 / V4 Pro): media keys above the numpad where the plain
/// boards have their logo, and a sixth macro key or the command dial above
/// the macro column. Name, x and width.
fn extra_key(pid: u16, cr: usize, cc: usize) -> Option<(&'static str, f32, f32)> {
    if cr != 0 {
        return None;
    }
    match cc {
        0 if pid == 0x028D => Some(("Dial", -1.5, 1.0)),
        0 if pid == 0x0287 => Some(("M6", -1.5, 1.0)),
        18 => Some(("Previous", 18.5, 1.0)),
        19 => Some(("Play/Pause", 19.5, 1.0)),
        20 => Some(("Next", 20.5, 1.0)),
        21 => Some(("Mute", 21.5, 1.0)),
        _ => None,
    }
}

/// Matrix rows below the six key rows: underglow (and wrist rest) lights,
/// drawn as strips around the board.
fn underglow(model: &Model, off: usize) -> Vec<(Led, usize, usize)> {
    let mut v = Vec::new();
    let cols = model.cols as usize;
    let dot = |name: String, x: f32, y: f32| Led {
        name,
        chroma: None,
        x,
        y,
        w: 0.45,
        shape: super::Shape::Dot,
        ring: 0,
    };
    // Left of the macro column to right of the numpad.
    let (x0, x1) = (-2.4, 22.9);
    if model.pid == 0x0287 {
        // BlackWidow V4: row 6 is the left edge, row 7 the right (9 each).
        for (r, x, side) in [(6usize, x0, "Left"), (7, x1, "Right")] {
            for c in 0..9.min(cols) {
                v.push((dot(format!("Underglow {side} {}", c + 1), x, 0.2 + c as f32 * 0.66), r, c));
            }
        }
        return v;
    }
    for r in 6..model.rows as usize {
        for c in off..cols {
            let t = (c - off) as f32 / (cols - off - 1).max(1) as f32;
            let y = 6.55 + (r - 6) as f32 * 0.5;
            v.push((dot(format!("Underglow {}.{}", r - 5, c - off + 1), x0 + 1.2 + t * (x1 - x0 - 2.4), y), r, c));
        }
    }
    v
}

/// LEDs of a model together with their (row, col) in the device matrix.
pub fn leds_for(model: &Model) -> Vec<(Led, usize, usize)> {
    let (_, gcols) = model.kind.grid();
    let mut leds = Vec::new();
    match model.layout {
        Layout::Keyboard | Layout::KeyboardCompact | Layout::Keyboard60 => {
            let compact = !matches!(model.layout, Layout::Keyboard);
            // Matrix column of the Chroma grid's column 1 (`/Tab/Caps...).
            let first = usize::from(matches!(model.layout, Layout::KeyboardCompact));
            // Full-size boards wider than 22 columns (BlackWidow V4) have an
            // empty first column: the Chroma grid starts one column in.
            let off = if compact { 0 } else { (model.cols as usize).saturating_sub(22) };
            let ext = !compact && model.rows > 6;
            for r in 0..(model.rows as usize).min(6) {
                for c in 0..model.cols as usize {
                    let (cr, cc) = if !compact {
                        if c < off {
                            continue;
                        }
                        (r, c - off)
                    } else if c + first < 1 {
                        continue; // empty first column
                    } else if r == 0 && c + first == 1 {
                        (0, 1)
                    } else {
                        (r + 1, c + first)
                    };
                    // Compact boards stop at the main block (no Ins/Del/arrows column).
                    if cr >= 6 || cc >= 22 || (compact && cc > 14) {
                        continue;
                    }
                    let extra = if ext { extra_key(model.pid, cr, cc) } else { None };
                    if extra.is_none() && (KEY_NAMES[cr][cc].is_empty() || iso_only(cr, cc)) {
                        continue;
                    }
                    if let Some((name, kx, kw)) = extra {
                        let led = Led {
                            name: name.into(),
                            chroma: Some(cr * 22 + cc),
                            x: kx,
                            y: 0.0,
                            w: kw,
                            shape: super::Shape::Key,
                            ring: 0,
                        };
                        leds.push((led, r, c));
                        continue;
                    }
                    let (kx, kw) = key_geom(cr, cc);
                    let ky = if compact {
                        r as f32
                    } else if cr == 0 {
                        0.0
                    } else {
                        cr as f32 + 0.25
                    };
                    let led = Led {
                        name: KEY_NAMES[cr][cc].into(),
                        chroma: Some(cr * 22 + cc),
                        x: kx,
                        y: ky,
                        w: kw,
                        shape: super::Shape::Key,
                        ring: 0,
                    };
                    leds.push((led, r, c));
                }
            }
            if ext {
                leds.extend(underglow(model, off));
            }
        }
        Layout::Leds(list) => {
            for (i, (name, cr, cc)) in list.iter().enumerate().take(model.cols as usize) {
                let led = Led {
                    name: name.to_string(),
                    chroma: Some(cr * gcols + cc),
                    x: *cc as f32 * 1.2,
                    y: *cr as f32 * 0.7,
                    w: 1.0,
                    shape: super::Shape::Dot,
                    ring: 0,
                };
                leds.push((led, 0, i));
            }
        }
        Layout::Strip => {
            for c in 0..model.cols as usize {
                let led = Led {
                    name: format!("LED {}", c + 1),
                    chroma: (c < gcols).then_some(c),
                    x: c as f32,
                    y: 0.0,
                    w: 1.0,
                    shape: super::Shape::Dot,
                    ring: 0,
                };
                leds.push((led, 0, c));
            }
        }
        Layout::Grid => {
            let (rows, cols) = (model.rows.max(1) as usize, model.cols.max(1) as usize);
            let (grows, _) = model.kind.grid();
            let keys = model.kind == ChromaKind::Keyboard && rows > 1;
            for r in 0..rows {
                for c in 0..cols {
                    // Spread the matrix over the whole Chroma grid of its kind.
                    let cr = r * grows / rows;
                    let cc = c * gcols / cols;
                    let led = Led {
                        name: if rows == 1 { format!("LED {}", c + 1) } else { format!("Row {} · {}", r + 1, c + 1) },
                        chroma: Some(cr * gcols + cc),
                        x: c as f32 * if keys { 1.0 } else { 1.2 },
                        y: r as f32 * if keys { 1.0 } else { 1.2 },
                        w: if keys { 0.9 } else { 1.0 },
                        shape: if keys { super::Shape::Key } else { super::Shape::Dot },
                        ring: 0,
                    };
                    leds.push((led, r, c));
                }
            }
        }
        Layout::Zones(zones, _) => {
            for (i, z) in zones.iter().enumerate() {
                let (x, y) = z.pos();
                let whole = *z == Zone::Whole;
                leds.push((
                    Led {
                        name: z.name().into(),
                        chroma: None,
                        x,
                        y,
                        w: if whole { 3.0 } else { 1.0 },
                        shape: if whole { super::Shape::Bar } else { super::Shape::Dot },
                        ring: 0,
                    },
                    0,
                    i,
                ));
            }
        }
        Layout::SingleZone => leds.push((
            Led {
                name: "All".into(),
                chroma: None,
                x: 0.0,
                y: 0.0,
                w: 3.0,
                shape: super::Shape::Bar,
                ring: 0,
            },
            0,
            0,
        )),
    }
    leds
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

pub fn build_report(tid: u8, class: u8, id: u8, size: u8, args: &[u8]) -> [u8; REPORT_LEN + 1] {
    let mut buf = [0u8; REPORT_LEN + 1]; // buf[0] = HID report id 0
    let r = &mut buf[1..];
    r[1] = tid;
    r[5] = size;
    r[6] = class;
    r[7] = id;
    let n = args.len().min(80);
    r[8..8 + n].copy_from_slice(&args[..n]);
    r[88] = r[2..88].iter().fold(0, |a, b| a ^ b);
    buf
}

pub struct Response {
    pub status: u8,
    pub args: [u8; 80],
}

pub struct RazerDevice {
    dev: HidDevice,
    pub model: Model,
    pub tid: u8,
    /// Matrix (row, col) of each LED, parallel to the description's LEDs.
    cells: Vec<(usize, usize)>,
    custom_mode_set: bool,
    writes: u32,
    /// Zone-lit models: the colour each zone last got.
    zone_sent: Vec<Option<Rgb>>,
    /// Zone-lit models: 0x00 (don't save) unless the device refuses it.
    zone_store: u8,
    zone_last: Option<std::time::Instant>,
}

impl RazerDevice {
    pub fn transact(&self, class: u8, id: u8, size: u8, args: &[u8]) -> Result<Response, String> {
        let req = build_report(self.tid, class, id, size, args);
        self.dev
            .send_feature_report(&req)
            .map_err(|e| e.to_string())?;
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(1));
            let mut buf = [0u8; REPORT_LEN + 1];
            let n = self
                .dev
                .get_feature_report(&mut buf)
                .map_err(|e| e.to_string())?;
            if n < REPORT_LEN {
                return Err(format!("short reply ({n} bytes)"));
            }
            let status = buf[1];
            // Other software (e.g. Razer's own service) shares this report
            // buffer; ignore replies that are not to our command.
            if status == STATUS_BUSY || buf[7] != class || buf[8] != id {
                continue;
            }
            let mut args = [0u8; 80];
            args.copy_from_slice(&buf[9..89]);
            return Ok(Response { status, args });
        }
        Err("no reply from device (busy or in use by other software)".into())
    }

    fn ok(&self, class: u8, id: u8, size: u8, args: &[u8]) -> Result<Response, String> {
        let r = self.transact(class, id, size, args)?;
        if r.status != STATUS_OK {
            return Err(format!("device returned status {:#04x}", r.status));
        }
        Ok(r)
    }

    pub fn serial(&self) -> Option<String> {
        let r = self.ok(0x00, 0x82, 0x16, &[]).ok()?;
        let s: String = r.args[..22]
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| *b as char)
            .collect();
        let s = s.trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

impl RazerDevice {
    /// Zone-lit models: send each zone's colour when it changes (and all of
    /// them now and then, in case other software changed the device).
    fn write_zones(&mut self, zones: &[Zone], cmd: StaticCmd, out: &Output) -> Result<(), String> {
        self.writes = self.writes.wrapping_add(1);
        if self.zone_sent.len() != zones.len() || self.writes % 300 == 0 {
            self.zone_sent = vec![None; zones.len()];
        }
        // Saving to the device's memory (the fallback) is kept to 2 a second.
        if self.zone_store != 0x00 && self.zone_last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return Ok(());
        }
        for (i, z) in zones.iter().enumerate() {
            let c = out.colors.get(i).copied().unwrap_or_default();
            if self.zone_sent[i] == Some(c) {
                continue;
            }
            for (class, id, size, args) in zone_reports(cmd, *z, c, self.zone_store) {
                match self.ok(class, id, size, &args) {
                    Ok(_) => {}
                    Err(e) if self.zone_store == 0x00 && cmd != StaticCmd::StandardMatrix => {
                        log::info!("{}: no-save colour refused ({e}); saving colours instead", self.model.name);
                        self.zone_store = 0x01;
                        self.zone_sent = vec![None; zones.len()];
                        return Ok(());
                    }
                    Err(e) => return Err(e),
                }
            }
            self.zone_sent[i] = Some(c);
            self.zone_last = Some(std::time::Instant::now());
        }
        Ok(())
    }
}

/// The reports that set one zone to a static colour: (class, id, size, args).
/// `store` is OpenRazer's storage byte (0x00 don't save, 0x01 save).
pub fn zone_reports(cmd: StaticCmd, zone: Zone, c: Rgb, store: u8) -> Vec<(u8, u8, u8, Vec<u8>)> {
    let led = zone.led_id();
    match cmd {
        StaticCmd::StandardLed => vec![
            (0x03, 0x00, 0x03, vec![store, led, 0x01]),
            (0x03, 0x01, 0x05, vec![store, led, c.r, c.g, c.b]),
            (0x03, 0x02, 0x03, vec![store, led, 0x00]),
        ],
        StaticCmd::Extended => vec![(0x0F, 0x02, 0x09, vec![store, led, 0x01, 0x00, 0x00, 0x01, c.r, c.g, c.b])],
        StaticCmd::MouseExtended => vec![(0x03, 0x0D, 0x06, vec![store, led, 0x06, c.r, c.g, c.b])],
        StaticCmd::StandardMatrix => vec![(0x03, 0x0A, 0x04, vec![0x06, c.r, c.g, c.b])],
    }
}

impl Driver for RazerDevice {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        if let Layout::Zones(zones, cmd) = self.model.layout {
            return self.write_zones(zones, cmd, out);
        }
        if let Layout::SingleZone = self.model.layout {
            let c = out.colors.first().copied().unwrap_or_default();
            // Extended matrix effect: static, all LEDs.
            self.ok(
                0x0F,
                0x02,
                0x09,
                &[0x00, 0x00, 0x01, 0x00, 0x00, 0x01, c.r, c.g, c.b],
            )?;
            return Ok(());
        }
        let rows = self.model.rows as usize;
        let cols = self.model.cols as usize;
        let mut matrix = vec![Rgb::BLACK; rows * cols];
        for (c, (r, col)) in out.colors.iter().zip(&self.cells) {
            matrix[r * cols + col] = *c;
        }
        if self.model.driver_mode && !self.custom_mode_set {
            // Docks and charging pads only take frames in "driver mode".
            self.ok(0x00, 0x04, 0x02, &[0x03, 0x00])?;
        }
        for r in 0..rows {
            let row = &matrix[r * cols..(r + 1) * cols];
            // One report holds 80 argument bytes: at most 25 LEDs after the header.
            for (k, chunk) in row.chunks(FRAME_CHUNK).enumerate() {
                let start = k * FRAME_CHUNK;
                let stop = start + chunk.len() - 1;
                let rgb = chunk.iter().flat_map(|p| [p.r, p.g, p.b]);
                let (r8, s8, e8) = (r as u8, start as u8, stop as u8);
                match self.model.proto {
                    Proto::Extended | Proto::ExtendedExact => {
                        let args: Vec<u8> = [0, 0, r8, s8, e8].into_iter().chain(rgb).collect();
                        let size = if self.model.proto == Proto::Extended { 0x47 } else { args.len() as u8 };
                        self.ok(0x0F, 0x03, size, &args)?;
                    }
                    Proto::Standard => {
                        let args: Vec<u8> = [0xFF, r8, s8, e8].into_iter().chain(rgb).collect();
                        self.ok(0x03, 0x0B, 0x46, &args)?;
                    }
                    Proto::OneRow => {
                        let args: Vec<u8> = [s8, e8].into_iter().chain(rgb).collect();
                        self.ok(0x03, 0x0C, 0x32, &args)?;
                    }
                }
            }
        }
        self.writes = self.writes.wrapping_add(1);
        if self.model.std_effect {
            // Older devices show a frame once the custom effect is (re)selected,
            // as OpenRazer does after every frame.
            self.ok(0x03, 0x0A, 0x02, &[0x05, 0x00])?;
            self.custom_mode_set = true;
        } else if !self.custom_mode_set || self.writes % 150 == 0 {
            // Switch to custom-frame mode once, and again now and then in case
            // other software changed the effect.
            self.ok(0x0F, 0x02, 0x0C, &[0x00, 0x00, 0x08])?;
            self.custom_mode_set = true;
        }
        Ok(())
    }
}

/// A Razer device found on the bus (one entry per physical device).
pub struct Found {
    pub pid: u16,
    pub key: String,
    /// HID collection paths of this device, best candidates first.
    pub paths: Vec<std::ffi::CString>,
}

/// Group HID collections by physical device. Identical models are told apart
/// by the USB instance part of the path (`...#7&28ebafb7&0&0000#...`) of
/// their control collection; with one device of a model the key is VID:PID.
/// Whether Polychrome knows this Razer model from OpenRazer's data (per-LED
/// table, zone table, Kraken headsets) or its own table, so it can light it
/// properly. See docs/razer.md for why these never go to OpenRGB.
pub fn supported(pid: u16) -> bool {
    super::razer_db::DB.iter().any(|e| e.pid == pid)
        || MODELS.iter().any(|m| m.pid == pid)
        || super::razer_zones::ZONES.iter().any(|e| e.pid == pid)
        || super::razer_headset::model(pid).is_some()
}

/// Razer devices to drive natively: the models Polychrome knows, plus
/// unknown ones the bundled OpenRGB doesn't support either (tried with
/// default settings). Unknown models OpenRGB supports are left to it.
pub fn scan(api: &HidApi) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let mut entries: Vec<_> = api
        .device_list()
        .filter(|d| d.vendor_id() == RAZER_VID)
        .filter(|d| supported(d.product_id()) || !super::openrgb_knows(RAZER_VID, d.product_id()))
        .collect();
    // Razer's control channel is normally a generic-desktop collection that
    // accepts feature reports (the mouse-usage one on keyboards); try it first.
    entries.sort_by_key(|d| {
        (
            !(d.usage_page() == 1 && d.usage() == 2),
            d.interface_number().max(0),
            d.usage(),
        )
    });
    for d in entries {
        let key = format!("razer:{:04X}", d.product_id());
        let path = d.path().to_owned();
        match out.iter_mut().find(|f| f.key == key) {
            Some(f) => f.paths.push(path),
            None => out.push(Found {
                pid: d.product_id(),
                key,
                paths: vec![path],
            }),
        }
    }
    out
}

/// Open the device: try each collection until one answers a firmware query.
pub fn open(api: &HidApi, found: &Found) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    if super::razer_headset::model(found.pid).is_some() {
        return super::razer_headset::open(api, found);
    }
    let model = model_for(found.pid);
    // The known transaction id first, then the others devices use.
    let mut tids: Vec<u8> = vec![model.tid];
    tids.extend([0x1F, 0x3F, 0xFF, 0x9F, 0x80].into_iter().filter(|&t| t != model.tid));
    tids.retain(|&t| t != 0);
    let mut last_err = String::from("no usable HID interface");
    // Razer's own service talks to the same collection; a first attempt can
    // collide with it, so go round a few times before giving up.
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
        for path in &found.paths {
            let Ok(dev) = api.open_path(path) else {
                continue;
            };
            let leds = leds_for(&model);
            let mut rd = RazerDevice {
                dev,
                model,
                tid: tids[0],
                cells: leds.iter().map(|(_, r, c)| (*r, *c)).collect(),
                custom_mode_set: false,
                writes: 0,
                zone_sent: Vec::new(),
                zone_store: 0x00,
                zone_last: None,
            };
            for &tid in &tids {
                rd.tid = tid;
                match rd.transact(0x00, 0x81, 0x02, &[]) {
                    Ok(r) if r.status == STATUS_OK => {
                        log::info!("{}: answers on transaction id {:#04X}", model.name, tid);
                        let mut notes = Vec::new();
                        if !model.tested {
                            notes.push("This model's layout comes from OpenRazer data and has not been tested with Polychrome yet.".into());
                        }
                        if let Layout::Zones(..) = model.layout {
                            notes.push("Lit as whole zones, as OpenRazer does for this model (it has no per-LED control).".into());
                        }
                        if let Layout::SingleZone = model.layout {
                            notes.push(format!("Unknown Razer model (PID {:04X}): controlled as a single colour zone.", found.pid));
                        }
                        let desc = DeviceDesc {
                            hw_modes: Vec::new(),
                            argb_headers: 0,
                            key: found.key.clone(),
                            name: if let Layout::SingleZone = model.layout {
                                format!("Razer device {:04X}", found.pid)
                            } else {
                                model.name.into()
                            },
                            vendor: "Razer".into(),
                            backend: "Razer HID",
                            kind: model.kind,
                            leds: leds.into_iter().map(|(l, _, _)| l).collect(),
                            firmware: Some(format!("v{}.{}", r.args[0], r.args[1])),
                            serial: rd.serial(),
                            notes,
                        };
                        return Ok((desc, Box::new(rd)));
                    }
                    Ok(r) => last_err = format!("status {:#04x}", r.status),
                    Err(e) => last_err = e,
                }
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_block_rows_are_15_units_wide() {
        for cr in 1..=5 {
            let end = (1..=14)
                .filter(|&cc| !KEY_NAMES[cr][cc].is_empty() && !iso_only(cr, cc))
                .map(|cc| {
                    let (x, w) = key_geom(cr, cc);
                    x + w
                })
                .fold(0.0_f32, f32::max);
            assert_eq!(end, 15.0, "row {cr}");
        }
    }

    #[test]
    fn zone_table_is_sane() {
        assert!(super::super::razer_zones::ZONES.len() >= 20);
        for e in super::super::razer_zones::ZONES {
            assert!(!e.zones.is_empty(), "{}", e.name);
            assert!(super::super::razer_db::DB.iter().all(|d| d.pid != e.pid), "{} is also per-LED", e.name);
            let m = model_for(e.pid);
            assert!(matches!(m.layout, Layout::Zones(..)), "{}", e.name);
            assert_eq!(leds_for(&m).len(), e.zones.len(), "{}", e.name);
            assert!(supported(e.pid));
        }
        // Cobra: logo only, extended command, transaction id 0x1F.
        let cobra = model_for(0x00A3);
        assert_eq!((cobra.tid, leds_for(&cobra).len()), (0x1F, 1));
        assert!(supported(0x0527)); // Kraken Ultimate (headset driver)
        assert!(!supported(0x0549)); // Kraken V3: not in OpenRazer
    }

    #[test]
    fn zone_commands() {
        let c = Rgb { r: 1, g: 2, b: 3 };
        assert_eq!(
            zone_reports(StaticCmd::Extended, Zone::Logo, c, 0),
            vec![(0x0F, 0x02, 0x09, vec![0, 0x04, 0x01, 0, 0, 0x01, 1, 2, 3])]
        );
        assert_eq!(
            zone_reports(StaticCmd::StandardLed, Zone::Scroll, c, 1),
            vec![
                (0x03, 0x00, 0x03, vec![1, 0x01, 0x01]),
                (0x03, 0x01, 0x05, vec![1, 0x01, 1, 2, 3]),
                (0x03, 0x02, 0x03, vec![1, 0x01, 0x00]),
            ]
        );
        assert_eq!(zone_reports(StaticCmd::MouseExtended, Zone::Backlight, c, 0), vec![(0x03, 0x0D, 0x06, vec![0, 0x05, 0x06, 1, 2, 3])]);
        assert_eq!(zone_reports(StaticCmd::StandardMatrix, Zone::Whole, c, 0), vec![(0x03, 0x0A, 0x04, vec![0x06, 1, 2, 3])]);
    }

    #[test]
    fn checksum() {
        let r = build_report(0x1F, 0x00, 0x82, 0x16, &[]);
        assert_eq!(r[89], 0x00 ^ 0x16 ^ 0x00 ^ 0x82);
    }

    #[test]
    fn openrazer_table_is_sane() {
        let db = super::super::razer_db::DB;
        assert!(db.len() > 150);
        let mut pids: Vec<u16> = db.iter().map(|e| e.pid).collect();
        pids.sort();
        pids.dedup();
        assert_eq!(pids.len(), db.len(), "duplicate PIDs");
        assert!(db.iter().all(|e| e.rows > 0 && e.cols > 0 && e.tid != 0));
    }

    #[test]
    fn models_take_the_table() {
        // Tested on hardware: own transaction id kept.
        let mini = model_for(0x0257);
        assert_eq!((mini.tid, mini.proto), (0x3F, Proto::Extended));
        // Older board: standard command set.
        let bw = model_for(0x0203);
        assert_eq!(bw.proto, Proto::Standard);
        assert!(bw.std_effect);
        // Not drawn by hand: a grid with one LED per matrix cell.
        let e = super::super::razer_db::DB.iter().find(|e| !MODELS.iter().any(|m| m.pid == e.pid) && e.kind == ChromaKind::Mouse && e.cols > 1).unwrap();
        let m = model_for(e.pid);
        assert!(matches!(m.layout, Layout::Grid));
        assert_eq!(leds_for(&m).len(), e.rows as usize * e.cols as usize);
        // Every LED lands on the Chroma grid of its kind.
        for e in super::super::razer_db::DB {
            let m = model_for(e.pid);
            let n = m.kind.len();
            assert!(leds_for(&m).iter().all(|(l, _, _)| l.chroma.map_or(true, |c| c < n)), "{}", e.name);
        }
    }

    #[test]
    fn huntsman_mini_layout() {
        let leds = leds_for(&model_for(0x0257));
        let esc = leds.iter().find(|(l, _, _)| l.name == "Esc").unwrap();
        assert_eq!((esc.1, esc.2), (0, 1));
        assert_eq!(esc.0.chroma, Some(1));
        let q = leds.iter().find(|(l, _, _)| l.name == "Q").unwrap();
        assert_eq!((q.1, q.2), (1, 2));
        let bksp = leds.iter().find(|(l, _, _)| l.name == "Bksp").unwrap();
        assert_eq!((bksp.1, bksp.2), (0, 14));
        assert_eq!(q.0.chroma, Some(2 * 22 + 2));
        assert!(leds.len() >= 60 && leds.len() <= 75, "{}", leds.len());
    }
}
