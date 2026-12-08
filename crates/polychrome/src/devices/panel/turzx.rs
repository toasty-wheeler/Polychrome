//! Turzx / Turing smart screens and "UsbMonitor" screens, revision A
//! (USB serial 1A86:5722: 3.5", 5" and 7"). Written from the protocol as
//! turing-smart-screen-python documents it (no code taken):
//!
//! - every command is 6 bytes packing x, y, end x, end y (10 bits each…)
//!   and the command number;
//! - "hello" (six times 69) is answered with six bytes naming the size
//!   (1 = 3.5", 2 = 5", 3 = 7"; the original Turing 3.5" says nothing);
//! - a picture is command 197 with its rectangle, then the pixels as 16-bit
//!   little-endian, row by row.
//!
//! The link is slow (a full 3.5" frame takes about half a second), so these
//! screens update a couple of times a second at most.

#[cfg(windows)]
use super::super::comport::Com;
use super::{rgb565_rows, Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;

const VID: u16 = 0x1A86;
const PID: u16 = 0x5722;
const HELLO: u8 = 69;
const SET_BRIGHTNESS: u8 = 110;
const SET_ORIENTATION: u8 = 121;
const DISPLAY_BITMAP: u8 = 197;
const LANDSCAPE: u8 = 2;

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    ctx.com
        .iter()
        .filter(|(_, v, p)| *v == VID && *p == PID)
        .map(|(port, _, _)| {
            let port = port.clone();
            Candidate {
                key: format!("panel:turzx:{port}"),
                name: format!("Turzx screen ({port})"),
                note: "Close the screen's own app (UsbMonitor / Turing) first.",
                default_on: true,
                open: Arc::new(move || open(&port)),
            }
        })
        .collect()
}

#[cfg(windows)]
fn open(port: &str) -> Result<Box<dyn Panel>, String> {
    Ok(Box::new(Turzx::open(port)?))
}

#[cfg(not(windows))]
fn open(_port: &str) -> Result<Box<dyn Panel>, String> {
    Err("serial screens need Windows".into())
}

/// The 6-byte command.
pub fn command(cmd: u8, x: u16, y: u16, ex: u16, ey: u16) -> [u8; 6] {
    [
        (x >> 2) as u8,
        (((x & 3) << 6) + (y >> 4)) as u8,
        (((y & 15) << 4) + (ex >> 6)) as u8,
        (((ex & 63) << 2) + (ey >> 8)) as u8,
        (ey & 255) as u8,
        cmd,
    ]
}

/// Native (portrait) size from the hello answer.
pub fn size_from_hello(r: &[u8]) -> (u32, u32) {
    match r {
        [2, 2, 2, 2, 2, 2] => (480, 800),
        [3, 3, 3, 3, 3, 3] => (600, 1024),
        _ => (320, 480),
    }
}

#[cfg(windows)]
struct Turzx {
    com: Com,
    w: u32,
    h: u32,
}

#[cfg(windows)]
impl Turzx {
    fn open(port: &str) -> Result<Turzx, String> {
        let mut com = Com::open(port, 115_200, 500).map_err(|e| format!("{port}: {e}"))?;
        com.write_all(&[HELLO; 6]).map_err(|e| e.to_string())?;
        let mut r = [0u8; 6];
        let mut got = 0;
        let t0 = std::time::Instant::now();
        while got < 6 && t0.elapsed().as_millis() < 600 {
            match com.read(&mut r[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(_) => break,
            }
        }
        let (pw, ph) = size_from_hello(&r[..got]);
        // Landscape: the long side across.
        let (w, h) = (ph, pw);
        let mut o = [0u8; 16];
        o[..6].copy_from_slice(&command(SET_ORIENTATION, 0, 0, 0, 0));
        o[6] = LANDSCAPE + 100;
        o[7..9].copy_from_slice(&(w as u16).to_be_bytes());
        o[9..11].copy_from_slice(&(h as u16).to_be_bytes());
        com.write_all(&o).map_err(|e| e.to_string())?;
        Ok(Turzx { com, w, h })
    }
}

#[cfg(windows)]
impl Panel for Turzx {
    fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    fn max_fps(&self) -> f32 {
        2.0
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let (w, h) = (self.w as u16, self.h as u16);
        self.com
            .write_all(&command(DISPLAY_BITMAP, 0, 0, w - 1, h - 1))
            .map_err(|e| e.to_string())?;
        let px = rgb565_rows(frame, false);
        for chunk in px.chunks(self.w as usize * 8) {
            self.com.write_all(chunk).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        // 0 is brightest, 255 darkest.
        let level = 255 - (pct.min(100) as u16 * 255 / 100);
        self.com
            .write_all(&command(SET_BRIGHTNESS, level, 0, 0, 0))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_rectangle() {
        // Full 480×320 landscape frame.
        assert_eq!(command(DISPLAY_BITMAP, 0, 0, 479, 319), [0, 0, 7, 125, 63, 197]);
        assert_eq!(size_from_hello(&[1; 6]), (320, 480));
        assert_eq!(size_from_hello(&[3; 6]), (600, 1024));
        assert_eq!(size_from_hello(&[]), (320, 480));
    }
}
