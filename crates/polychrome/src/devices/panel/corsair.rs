//! Corsair LCDs: Elite Capellix LCD and its LCD caps, Nautilus LCD cap,
//! iCUE LINK LCD, XC7 Elite LCD and XD5/XD6 Elite LCD. Written from the
//! protocol as OpenLinkHub documents it (no code taken):
//!
//! - a 480×480 JPEG goes out in 1024-byte output reports: 02 05, a flag,
//!   "last chunk" (1 on the final report), the chunk number, 0, the
//!   chunk length (16-bit little-endian), then up to 1016 bytes;
//! - brightness is feature report 03 0B <0–100> 01;
//! - 03 1E 01 01 and 03 1D 00 01 hand the screen back to its firmware.

use super::{jpeg_max, open_hid_accepting, Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;

const VID: u16 = 0x1B1C;
const REPORT: usize = 1024;
const HEADER: usize = 8;
const CHUNK: usize = REPORT - HEADER;

const MODELS: [(u16, &str); 7] = [
    (0x0C39, "Corsair Elite Capellix LCD"),
    (0x0C33, "Corsair LCD cap (Elite Capellix)"),
    (0x0C57, "Corsair Nautilus LCD cap"),
    (0x0C4E, "Corsair iCUE LINK LCD"),
    (0x0C42, "Corsair XC7 Elite LCD"),
    (0x0C43, "Corsair XD5/XD6 Elite LCD"),
    (0x0C55, "Corsair LCD"),
];

/// iCUE LINK screens set byte 2 of every report.
fn link_flag(pid: u16) -> u8 {
    matches!(pid, 0x0C4E | 0x0C43) as u8
}

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (pid, name) in MODELS {
        let mut seen = std::collections::HashSet::new();
        for d in ctx.hid(VID, &[pid]) {
            let serial = d.serial_number().unwrap_or("").to_string();
            if !seen.insert(serial.clone()) {
                continue;
            }
            let paths: Vec<_> = ctx
                .hid(VID, &[pid])
                .filter(|x| x.serial_number().unwrap_or("") == serial)
                .map(|x| x.path().to_owned())
                .collect();
            out.push(Candidate {
                key: format!("panel:corsair:{pid:04x}:{serial}"),
                name: name.into(),
                note: "Close iCUE first; only one program can drive the screen.",
                default_on: true,
                open: Arc::new(move || Ok(Box::new(Lcd::open(&paths, pid)?) as Box<dyn Panel>)),
            });
        }
    }
    out
}

/// The reports carrying one JPEG.
pub fn reports(jpeg: &[u8], flag: u8) -> Vec<[u8; REPORT]> {
    let chunks: Vec<&[u8]> = jpeg.chunks(CHUNK).collect();
    let n = chunks.len();
    chunks
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut r = [0u8; REPORT];
            r[0] = 0x02;
            r[1] = 0x05;
            r[2] = flag;
            r[3] = (i + 1 == n) as u8;
            r[4] = i as u8;
            r[6..8].copy_from_slice(&(c.len() as u16).to_le_bytes());
            r[HEADER..HEADER + c.len()].copy_from_slice(c);
            r
        })
        .collect()
}

struct Lcd {
    dev: hidapi::HidDevice,
    flag: u8,
}

impl Lcd {
    fn open(paths: &[std::ffi::CString], pid: u16) -> Result<Lcd, String> {
        let dev = open_hid_accepting(paths, |d| d.send_feature_report(&[0x03, 0x0B, 80, 0x01]).is_ok())?;
        Ok(Lcd { dev, flag: link_flag(pid) })
    }
}

impl Panel for Lcd {
    fn size(&self) -> (u32, u32) {
        (480, 480)
    }
    fn max_fps(&self) -> f32 {
        15.0
    }
    fn round(&self) -> bool {
        true
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        // The chunk number is one byte: keep the JPEG under 255 chunks.
        let j = jpeg_max(frame, 90, 250 * CHUNK)?;
        for r in reports(&j, self.flag) {
            self.dev.write(&r).map_err(|e| format!("write: {e}"))?;
        }
        Ok(())
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        self.dev
            .send_feature_report(&[0x03, 0x0B, pct.min(100), 0x01])
            .map_err(|e| e.to_string())
    }
    fn release(&mut self) {
        let _ = self.dev.send_feature_report(&[0x03, 0x1E, 0x01, 0x01]);
        let _ = self.dev.send_feature_report(&[0x03, 0x1D, 0x00, 0x01]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_framing() {
        let data = vec![7u8; CHUNK + 10];
        let r = reports(&data, 1);
        assert_eq!(r.len(), 2);
        assert_eq!(&r[0][..8], &[0x02, 0x05, 1, 0, 0, 0, 0xF8, 0x03]); // 1016 bytes
        assert_eq!(&r[1][..8], &[0x02, 0x05, 1, 1, 1, 0, 10, 0]);
        // Exactly one full chunk is still marked last.
        assert_eq!(reports(&vec![1u8; CHUNK], 0)[0][3], 1);
    }
}

/// Every Corsair LCD model name (all 480 x 480, round).
pub fn models() -> impl Iterator<Item = &'static str> {
    MODELS.iter().map(|m| m.1)
}
