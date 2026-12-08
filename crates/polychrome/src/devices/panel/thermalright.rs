//! Thermalright "Vision" coolers and screens on the ChiZhu Tech USB display
//! (87AD:70DB: Grand Vision, Frozen Vision, Core Vision, Hyper Vision,
//! Mjolnir Vision, Stream Vision, Wonder Vision, Vision Max, TL-M10 Vision…).
//! Following thermalright-lcd-control (Apache-2.0,
//! github.com/rejeb/thermalright-lcd-control), whose screen tables come from
//! Thermalright's TRCC software:
//!
//! - handshake: a 64-byte packet (12 34 56 78 magic, 1 at byte 56) on the
//!   bulk OUT endpoint; the answer's bytes 24 (PM) and 36 (SUB) say which
//!   screen it is;
//! - frame: a 64-byte header (magic, command 2 = JPEG or 3 = RGB565
//!   big-endian, width, height, mode 2 at 0x38, payload length at 0x3C) and
//!   the payload, in 16 KiB transfers, with a zero-length packet when the
//!   total is a multiple of 512.

use super::usb::BulkLink;
use super::{jpeg, rgb565_rows, Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;
use std::time::Duration;

const VID: u16 = 0x87AD;
const PID: u16 = 0x70DB;
const MAGIC: [u8; 4] = [0x12, 0x34, 0x56, 0x78];
const CHUNK: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    ctx.usb(VID, &[PID])
        .enumerate()
        .map(|(n, d)| {
            let info = d.clone();
            let id = d.serial_number().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| n.to_string());
            Candidate {
                key: format!("panel:thermalright:{id}"),
                name: "Thermalright Vision screen".into(),
                note: "Close Thermalright's TRCC app first; only one program can drive the screen.",
                default_on: true,
                open: Arc::new(move || Ok(Box::new(Vision::open(&info)?) as Box<dyn Panel>)),
            }
        })
        .collect()
}

/// Screen code (FBL) → width, height. TRCC's table.
fn fbl_screen(fbl: u8, pm: u8) -> Option<(u32, u32)> {
    Some(match fbl {
        36 | 37 => (240, 240),
        50..=53 | 58 => (320, 240),
        54 => (360, 360),
        64 => (640, 480),
        72 | 129 => (480, 480),
        100..=102 => (320, 320),
        114 => (1600, 720),
        128 => (1280, 480),
        192 => match pm {
            68 => (1280, 480),
            69 => (1920, 440),
            _ => (1920, 462),
        },
        224 => match pm {
            10 | 16 => (960, 540),
            12 => (800, 480),
            13 | 17 => (960, 320),
            15 => (640, 172),
            _ => (854, 480),
        },
        _ => return None,
    })
}

fn pm_to_fbl(pm: u8, sub: u8) -> u8 {
    match (pm, sub) {
        (1, 48) => return 114,
        (1, 49) => return 192,
        _ => {}
    }
    match pm {
        5 | 50 => 50,
        7 | 14 => 64,
        9..=13 | 15..=17 => 224,
        32 => 100,
        63 | 64 => 114,
        65 | 66 | 68 | 69 => 192,
        p => p,
    }
}

const KNOWN_PMS: [u8; 19] = [5, 7, 9, 10, 11, 12, 13, 14, 15, 16, 17, 32, 50, 63, 64, 65, 66, 68, 69];

/// The handshake answer → (width, height, raw RGB565).
pub fn parse_handshake(resp: &[u8]) -> Result<(u32, u32, bool), String> {
    if resp.len() < 41 || resp[24] == 0 {
        return Err("the screen gave no usable handshake answer".into());
    }
    let (pm, sub) = (resp[24], resp[36]);
    let fbl = if KNOWN_PMS.contains(&pm) || (pm == 1 && (sub == 48 || sub == 49)) {
        pm_to_fbl(pm, sub)
    } else {
        72 // anything else is the 480×480 base model
    };
    let (w, h) = fbl_screen(fbl, pm).ok_or_else(|| format!("unknown screen code {fbl} (PM {pm})"))?;
    // JPEG for every model except PM 32 (320×320, raw 16-bit pixels).
    Ok((w, h, pm == 32))
}

pub fn frame_header(raw: bool, w: u32, h: u32, len: usize) -> [u8; 64] {
    let mut hd = [0u8; 64];
    hd[..4].copy_from_slice(&MAGIC);
    hd[4..8].copy_from_slice(&(if raw { 3u32 } else { 2 }).to_le_bytes());
    hd[8..12].copy_from_slice(&w.to_le_bytes());
    hd[12..16].copy_from_slice(&h.to_le_bytes());
    hd[0x38..0x3C].copy_from_slice(&2u32.to_le_bytes());
    hd[0x3C..0x40].copy_from_slice(&(len as u32).to_le_bytes());
    hd
}

struct Vision {
    link: BulkLink,
    w: u32,
    h: u32,
    raw: bool,
}

impl Vision {
    fn open(info: &nusb::DeviceInfo) -> Result<Vision, String> {
        let mut link = BulkLink::open(info, None, None)?;
        let mut hello = [0u8; 64];
        hello[..4].copy_from_slice(&MAGIC);
        hello[56] = 1;
        link.write(&hello, TIMEOUT, false)?;
        let resp = link.read(1024, TIMEOUT)?;
        let (w, h, raw) = parse_handshake(&resp)?;
        log::info!("Thermalright screen: {w}x{h} ({})", if raw { "RGB565" } else { "JPEG" });
        Ok(Vision { link, w, h, raw })
    }

    fn send(&mut self, payload: &[u8]) -> Result<(), String> {
        let mut f = frame_header(self.raw, self.w, self.h, payload.len()).to_vec();
        f.extend_from_slice(payload);
        self.link.write_chunked(&f, CHUNK, TIMEOUT, false)?;
        if f.len() % 512 == 0 {
            self.link.write(&[], TIMEOUT, false)?;
        }
        Ok(())
    }
}

impl Panel for Vision {
    fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    fn max_fps(&self) -> f32 {
        20.0
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let payload = if self.raw { rgb565_rows(frame, true) } else { jpeg(frame, 85)? };
        self.send(&payload)
    }
    fn release(&mut self) {
        // End of stream: a header with no payload.
        let _ = self.send(&[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(pm: u8, sub: u8) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[24] = pm;
        r[36] = sub;
        r
    }

    #[test]
    fn handshake_models() {
        assert_eq!(parse_handshake(&answer(32, 0)), Ok((320, 320, true)));
        assert_eq!(parse_handshake(&answer(7, 0)), Ok((640, 480, false)));
        assert_eq!(parse_handshake(&answer(65, 0)), Ok((1920, 462, false)));
        assert_eq!(parse_handshake(&answer(1, 49)), Ok((1920, 462, false)));
        assert_eq!(parse_handshake(&answer(99, 0)), Ok((480, 480, false)));
        assert!(parse_handshake(&answer(0, 0)).is_err());
    }

    #[test]
    fn header_layout() {
        let h = frame_header(false, 480, 480, 1000);
        assert_eq!(&h[..8], &[0x12, 0x34, 0x56, 0x78, 2, 0, 0, 0]);
        assert_eq!(&h[8..16], &[0xE0, 1, 0, 0, 0xE0, 1, 0, 0]);
        assert_eq!(&h[0x38..0x40], &[2, 0, 0, 0, 0xE8, 3, 0, 0]);
    }
}

/// Every screen size TRCC's table knows (virtual screens).
pub fn sizes() -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = Vec::new();
    for fbl in 0..=255u8 {
        for pm in 0..=255u8 {
            if let Some(s) = fbl_screen(fbl, pm) {
                if !v.contains(&s) {
                    v.push(s);
                }
            }
        }
    }
    v
}
