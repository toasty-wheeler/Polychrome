//! Logitech G19 / G19s keyboard screen (046D:C229, the keyboard's "macro
//! interface"; typing goes through the separate C228 device). Following
//! G19USB (Apache-2.0, github.com/MagicMau/G19USB):
//!
//! - a frame is a fixed 512-byte header and 320×240 16-bit pixels (RGB565,
//!   little-endian, column by column) on bulk endpoint 0x02 of interface 0;
//! - brightness is vendor request 0x0A to the interface, one byte 0–100.
//!
//! Windows gives that interface to Logitech's driver, so it needs WinUSB
//! (installed once with Zadig on "G19 Gaming Keyboard (Interface 0)").

use super::usb::BulkLink;
use super::{rgb565_columns_le, Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;
use std::time::Duration;

const VID: u16 = 0x046D;
const PID: u16 = 0xC229;
pub const W: u32 = 320;
pub const H: u32 = 240;
const EP_LCD: u8 = 0x02;
const REQ_BRIGHTNESS: u8 = 0x0A;

pub const NOTE: &str = "The G19 screen needs the WinUSB driver on its macro interface: run Zadig (zadig.akeo.ie), tick Options → List All Devices, pick \"G19 Gaming Keyboard (Interface 0)\" and install WinUSB. Typing keeps working; Logitech's software can no longer use the screen or G-keys.";

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    ctx.usb(VID, &[PID])
        .map(|d| {
            let info = d.clone();
            let id = d.serial_number().filter(|s| !s.is_empty()).unwrap_or("0").to_string();
            Candidate {
                key: format!("panel:g19:{id}"),
                name: "Logitech G19 screen".into(),
                note: NOTE,
                default_on: true,
                open: Arc::new(move || Ok(Box::new(G19::open(&info)?) as Box<dyn Panel>)),
            }
        })
        .collect()
}

/// The frame header: a fixed 16-byte preamble, then the byte values counting
/// up (G19USB's LcdHeader).
pub fn header() -> [u8; 512] {
    let mut h = [0u8; 512];
    for (i, b) in h.iter_mut().enumerate() {
        *b = i as u8;
    }
    h[..16].copy_from_slice(&[
        0x10, 0x0F, 0x00, 0x58, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3F, 0x01, 0xEF, 0x00, 0x0F,
    ]);
    h
}

/// Header + pixels, ready to send.
pub fn frame_bytes(frame: &RgbaImage) -> Vec<u8> {
    let mut v = header().to_vec();
    v.extend_from_slice(&rgb565_columns_le(frame));
    v
}

struct G19 {
    link: BulkLink,
}

impl G19 {
    fn open(info: &nusb::DeviceInfo) -> Result<G19, String> {
        Ok(G19 { link: BulkLink::open(info, Some(0), Some(EP_LCD))? })
    }
}

impl Panel for G19 {
    fn size(&self) -> (u32, u32) {
        (W, H)
    }
    fn max_fps(&self) -> f32 {
        15.0
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        self.link.write(&frame_bytes(frame), Duration::from_millis(1000), false)
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        self.link.control_out(false, REQ_BRIGHTNESS, 0, 0, &[pct.min(100)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_matches_g19usb() {
        let h = header();
        assert_eq!(&h[..4], &[0x10, 0x0F, 0x00, 0x58]);
        assert_eq!(h[16], 0x10);
        assert_eq!(h[255], 0xFF);
        assert_eq!(h[256], 0x00);
        assert_eq!(h[511], 0xFF);
    }

    #[test]
    fn frame_is_full_size() {
        let f = frame_bytes(&RgbaImage::new(W, H));
        assert_eq!(f.len(), 512 + 320 * 240 * 2); // 154112, as G19USB's LcdFullSize
    }
}
