//! Shared pieces between the Polychrome app and the `RzChromaSDK` bridge DLL:
//! the Chroma SDK device categories and their LED grids, conversion of SDK
//! effects into flat colour frames, and the small binary protocol the bridge
//! DLL uses to forward frames to the app.
//!
//! Colours are Windows `COLORREF` values (`0x00BBGGRR`) everywhere, exactly as
//! the Chroma SDK uses them.

pub mod cue3;
pub mod keys;
pub mod logi;

use std::io::{self, Read, Write};

/// TCP port (loopback only) the app listens on for the bridge DLL.
pub const BRIDGE_PORT: u16 = 54236;
/// Port of the Chroma SDK REST API that games/web pages call.
pub const REST_PORT: u16 = 54235;

/// The six device categories of the Chroma SDK.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChromaKind {
    Keyboard = 0,
    Mouse = 1,
    Mousepad = 2,
    Headset = 3,
    Keypad = 4,
    ChromaLink = 5,
}

impl ChromaKind {
    pub const ALL: [ChromaKind; 6] = [
        ChromaKind::Keyboard,
        ChromaKind::Mouse,
        ChromaKind::Mousepad,
        ChromaKind::Headset,
        ChromaKind::Keypad,
        ChromaKind::ChromaLink,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    /// (rows, columns) of the SDK grid for this category.
    pub fn grid(self) -> (usize, usize) {
        match self {
            ChromaKind::Keyboard => (6, 22),
            ChromaKind::Mouse => (9, 7),
            ChromaKind::Mousepad => (1, 20),
            ChromaKind::Headset => (1, 5),
            ChromaKind::Keypad => (4, 5),
            ChromaKind::ChromaLink => (1, 5),
        }
    }

    pub fn len(self) -> usize {
        let (r, c) = self.grid();
        r * c
    }

    /// Path segment used by the REST API.
    pub fn rest_name(self) -> &'static str {
        match self {
            ChromaKind::Keyboard => "keyboard",
            ChromaKind::Mouse => "mouse",
            ChromaKind::Mousepad => "mousepad",
            ChromaKind::Headset => "headset",
            ChromaKind::Keypad => "keypad",
            ChromaKind::ChromaLink => "chromalink",
        }
    }

    pub fn from_rest_name(s: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|k| k.rest_name().eq_ignore_ascii_case(s))
    }

    pub fn label(self) -> &'static str {
        match self {
            ChromaKind::Keyboard => "Keyboard",
            ChromaKind::Mouse => "Mouse",
            ChromaKind::Mousepad => "Mousepad",
            ChromaKind::Headset => "Headset",
            ChromaKind::Keypad => "Keypad",
            ChromaKind::ChromaLink => "Chroma Link",
        }
    }
}

/// Flag in the high byte of a `CUSTOM_KEY` key-layer colour meaning "use me".
pub const KEY_FLAG: u32 = 0x0100_0000;

/// A whole-device frame in SDK grid order (row-major), or a release of the
/// device back to the user's own lighting (`CHROMA_NONE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Colors(Vec<u32>),
    Release,
}

pub fn solid(kind: ChromaKind, color: u32) -> Frame {
    Frame::Colors(vec![color & 0xFF_FFFF; kind.len()])
}

/// Copy `src` (row-major `src_rows` x `src_cols`) into a grid of `kind`,
/// top-left aligned, cropping or padding with black.
pub fn fit_grid(kind: ChromaKind, src: &[u32], src_rows: usize, src_cols: usize) -> Vec<u32> {
    let (rows, cols) = kind.grid();
    let mut out = vec![0u32; rows * cols];
    for r in 0..rows.min(src_rows) {
        for c in 0..cols.min(src_cols) {
            if let Some(v) = src.get(r * src_cols + c) {
                out[r * cols + c] = v & 0xFF_FFFF;
            }
        }
    }
    out
}

/// Apply a `CUSTOM_KEY` key layer: wherever a key value has [`KEY_FLAG`] set
/// it replaces the base colour.
pub fn overlay_keys(base: &mut [u32], keys: &[u32]) {
    for (b, k) in base.iter_mut().zip(keys) {
        if k & KEY_FLAG != 0 {
            *b = k & 0xFF_FFFF;
        }
    }
}

/// Legacy mouse `RZLED` index -> (row, col) on the 9x7 mouse grid.
pub fn mouse_rzled_cell(led: usize) -> Option<(usize, usize)> {
    Some(match led {
        1 => (2, 3),              // scroll wheel
        2 => (7, 3),              // logo
        3 => (4, 3),              // backlight
        4..=10 => (led - 3, 0),   // left side 1..7
        11..=17 => (led - 10, 6), // right side 1..7
        18..=22 => (8, led - 17), // bottom 1..5
        _ => return None,
    })
}

/// Expand a legacy mouse `Color[RZLED_LAST]` array into a 9x7 grid.
pub fn mouse_from_rzled(colors: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; ChromaKind::Mouse.len()];
    for (i, c) in colors.iter().enumerate() {
        if let Some((r, col)) = mouse_rzled_cell(i) {
            out[r * 7 + col] = c & 0xFF_FFFF;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Colour helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }
    pub fn from_colorref(c: u32) -> Self {
        Rgb {
            r: c as u8,
            g: (c >> 8) as u8,
            b: (c >> 16) as u8,
        }
    }
    pub fn to_colorref(self) -> u32 {
        self.r as u32 | (self.g as u32) << 8 | (self.b as u32) << 16
    }
    pub fn scale(self, f: f32) -> Rgb {
        let f = f.clamp(0.0, 1.0);
        Rgb {
            r: (self.r as f32 * f).round() as u8,
            g: (self.g as f32 * f).round() as u8,
            b: (self.b as f32 * f).round() as u8,
        }
    }
    pub fn lerp(self, o: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb {
            r: m(self.r, o.r),
            g: m(self.g, o.g),
            b: m(self.b, o.b),
        }
    }
    /// Hue in 0..1, full saturation/value.
    pub fn hue(h: f32) -> Rgb {
        let h = h.rem_euclid(1.0) * 6.0;
        let x = 1.0 - (h % 2.0 - 1.0).abs();
        let (r, g, b) = match h as u32 {
            0 => (1.0, x, 0.0),
            1 => (x, 1.0, 0.0),
            2 => (0.0, 1.0, x),
            3 => (0.0, x, 1.0),
            4 => (x, 0.0, 1.0),
            _ => (1.0, 0.0, x),
        };
        Rgb::new((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
    }
    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

// ---------------------------------------------------------------------------
// Bridge wire protocol (DLL -> app), little endian:
//   [u8 type][u32 payload_len][payload]
// ---------------------------------------------------------------------------

pub const MSG_HELLO: u8 = 1; // payload: UTF-8 app title
pub const MSG_FRAME: u8 = 2; // payload: u8 kind, then len*u32 COLORREF
pub const MSG_RELEASE: u8 = 3; // payload: u8 kind
pub const MSG_BYE: u8 = 4; // no payload

const MAX_PAYLOAD: u32 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeMsg {
    Hello(String),
    Frame(ChromaKind, Vec<u32>),
    Release(ChromaKind),
    Bye,
}

impl BridgeMsg {
    pub fn encode(&self) -> Vec<u8> {
        let (t, payload): (u8, Vec<u8>) = match self {
            BridgeMsg::Hello(s) => (MSG_HELLO, s.as_bytes().to_vec()),
            BridgeMsg::Frame(k, colors) => {
                let mut p = Vec::with_capacity(1 + colors.len() * 4);
                p.push(*k as u8);
                for c in colors {
                    p.extend_from_slice(&c.to_le_bytes());
                }
                (MSG_FRAME, p)
            }
            BridgeMsg::Release(k) => (MSG_RELEASE, vec![*k as u8]),
            BridgeMsg::Bye => (MSG_BYE, Vec::new()),
        };
        let mut out = Vec::with_capacity(5 + payload.len());
        out.push(t);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(&self.encode())
    }

    pub fn read_from(r: &mut impl Read) -> io::Result<BridgeMsg> {
        let mut head = [0u8; 5];
        r.read_exact(&mut head)?;
        let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
        if len > MAX_PAYLOAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "payload too large",
            ));
        }
        let mut p = vec![0u8; len as usize];
        r.read_exact(&mut p)?;
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "bad bridge message");
        Ok(match head[0] {
            MSG_HELLO => BridgeMsg::Hello(String::from_utf8_lossy(&p).into_owned()),
            MSG_FRAME => {
                let kind = ChromaKind::from_u8(*p.first().ok_or_else(bad)?).ok_or_else(bad)?;
                let colors = p[1..]
                    .chunks_exact(4)
                    .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
                BridgeMsg::Frame(kind, colors)
            }
            MSG_RELEASE => BridgeMsg::Release(
                ChromaKind::from_u8(*p.first().ok_or_else(bad)?).ok_or_else(bad)?,
            ),
            MSG_BYE => BridgeMsg::Bye,
            _ => return Err(bad()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let msgs = [
            BridgeMsg::Hello("Game ü".into()),
            BridgeMsg::Frame(ChromaKind::Mouse, (0..63).collect()),
            BridgeMsg::Release(ChromaKind::Headset),
            BridgeMsg::Bye,
        ];
        let mut buf = Vec::new();
        for m in &msgs {
            m.write_to(&mut buf).unwrap();
        }
        let mut cur = io::Cursor::new(buf);
        for m in &msgs {
            assert_eq!(&BridgeMsg::read_from(&mut cur).unwrap(), m);
        }
    }

    #[test]
    fn keys_overlay() {
        let mut base = vec![0x0000FF; 3];
        overlay_keys(&mut base, &[0, KEY_FLAG | 0x00FF00, 0x00FF00]);
        assert_eq!(base, vec![0x0000FF, 0x00FF00, 0x0000FF]);
    }

    #[test]
    fn mouse_legacy() {
        let mut leds = vec![0u32; 30];
        leds[2] = 0x123456; // logo
        let g = mouse_from_rzled(&leds);
        assert_eq!(g[7 * 7 + 3], 0x123456);
    }

    #[test]
    fn colorref() {
        let c = Rgb::new(1, 2, 3);
        assert_eq!(c.to_colorref(), 0x030201);
        assert_eq!(Rgb::from_colorref(0x030201), c);
    }
}
