//! SteelSeries Apex keyboards' OLED: 128 x 40 pixels, one bit each.
//!
//! The protocol, in short (Apex Pro TKL 2023 / Gen 3 as Nexus documents it;
//! the older Apex Pro / 7 / 5 as GameSense and apex-tux use it; no code
//! taken):
//! - frames go to the HID collection on usage page 0xFFC0 as one feature
//!   report: 640 bytes of bitmap behind a short header;
//! - Apex Pro TKL 2023 / Gen 3: header 0x00 0x1F 0x81, 644 bytes in all; an
//!   output report 0x00 0x1F 0x82 hands the screen back to the keyboard;
//! - older Apex models: header 0x61, 642 bytes in all; the keyboard takes its
//!   screen back by itself after a few seconds without frames;
//! - most models pack eight pixels of a row into each byte (leftmost in the
//!   high bit); the Gen 3 packs eight rows of a column into each byte
//!   (topmost in the low bit).

use super::{Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;

const VID: u16 = 0x1038;
const USAGE_PAGE: u16 = 0xFFC0;
pub const W: u32 = 128;
pub const H: u32 = 40;
const BITMAP: usize = (W * H / 8) as usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Packing {
    Rows,
    Columns,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Proto {
    /// 0x00 0x1F 0x81 + bitmap; hand back with 0x1F 0x82.
    Tkl2023,
    /// 0x61 + bitmap.
    Classic,
}

struct Model {
    pid: u16,
    name: &'static str,
    packing: Packing,
    proto: Proto,
}

const MODELS: [Model; 7] = [
    Model { pid: 0x1628, name: "SteelSeries Apex Pro TKL (2023)", packing: Packing::Rows, proto: Proto::Tkl2023 },
    Model { pid: 0x1642, name: "SteelSeries Apex Pro TKL Gen 3", packing: Packing::Columns, proto: Proto::Tkl2023 },
    Model { pid: 0x1610, name: "SteelSeries Apex Pro", packing: Packing::Rows, proto: Proto::Classic },
    Model { pid: 0x1614, name: "SteelSeries Apex Pro TKL", packing: Packing::Rows, proto: Proto::Classic },
    Model { pid: 0x1612, name: "SteelSeries Apex 7", packing: Packing::Rows, proto: Proto::Classic },
    Model { pid: 0x1618, name: "SteelSeries Apex 7 TKL", packing: Packing::Rows, proto: Proto::Classic },
    Model { pid: 0x161C, name: "SteelSeries Apex 5", packing: Packing::Rows, proto: Proto::Classic },
];

/// Every model, for the virtual screen list.
pub fn models() -> impl Iterator<Item = &'static str> {
    MODELS.iter().map(|m| m.name)
}

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    for m in &MODELS {
        // One keyboard can show several collections on the page; keep them all
        // and let the opener pick the one that takes a frame.
        let mut by_unit: Vec<(String, Vec<std::ffi::CString>)> = Vec::new();
        for d in ctx.hid(VID, &[m.pid]).filter(|d| d.usage_page() == USAGE_PAGE) {
            let serial = d.serial_number().unwrap_or("").to_string();
            match by_unit.iter_mut().find(|(s, _)| *s == serial) {
                Some((_, paths)) => paths.push(d.path().to_owned()),
                None => by_unit.push((serial, vec![d.path().to_owned()])),
            }
        }
        for (serial, mut paths) in by_unit {
            paths.sort();
            let (packing, proto) = (m.packing, m.proto);
            out.push(Candidate {
                key: format!("panel:steelseries-{:04x}:{serial}", m.pid),
                name: format!("{} screen", m.name),
                note: "Close SteelSeries GG first; only one program can drive the screen.",
                default_on: true,
                open: Arc::new(move || Ok(Box::new(Apex::open(&paths, packing, proto)?) as Box<dyn Panel>)),
            });
        }
    }
    out
}

struct Apex {
    dev: hidapi::HidDevice,
    packing: Packing,
    proto: Proto,
}

impl Apex {
    fn open(paths: &[std::ffi::CString], packing: Packing, proto: Proto) -> Result<Apex, String> {
        let blank = report(proto, &[0; BITMAP]);
        let dev = super::open_hid_accepting(paths, |d| d.send_feature_report(&blank).is_ok())?;
        Ok(Apex { dev, packing, proto })
    }
}

impl Panel for Apex {
    fn size(&self) -> (u32, u32) {
        (W, H)
    }

    fn max_fps(&self) -> f32 {
        30.0
    }

    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let bits = pack(&mono(frame), self.packing);
        self.dev
            .send_feature_report(&report(self.proto, &bits))
            .map_err(|e| format!("frame: {e}"))
    }

    fn release(&mut self) {
        if self.proto == Proto::Tkl2023 {
            let mut r = [0u8; 65];
            r[1] = 0x1F;
            r[2] = 0x82;
            let _ = self.dev.write(&r);
        }
    }
}

fn report(proto: Proto, bits: &[u8; BITMAP]) -> Vec<u8> {
    match proto {
        Proto::Tkl2023 => {
            let mut r = vec![0u8; 644];
            r[1] = 0x1F;
            r[2] = 0x81;
            r[3..3 + BITMAP].copy_from_slice(bits);
            r
        }
        Proto::Classic => {
            let mut r = vec![0u8; 642];
            r[0] = 0x61;
            r[1..1 + BITMAP].copy_from_slice(bits);
            r
        }
    }
}

/// One bit per pixel: Floyd–Steinberg dithering, so pictures keep their
/// shading while text (already black and white) stays crisp.
fn mono(frame: &RgbaImage) -> Vec<bool> {
    let (w, h) = (W as usize, H as usize);
    let small;
    let f = if frame.dimensions() == (W, H) {
        frame
    } else {
        small = image::imageops::resize(frame, W, H, image::imageops::FilterType::Triangle);
        &small
    };
    let mut luma: Vec<f32> = f
        .pixels()
        .map(|p| (p[0] as f32 * 77.0 + p[1] as f32 * 150.0 + p[2] as f32 * 29.0) / 256.0)
        .collect();
    let mut lit = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let old = luma[i];
            let on = old >= 128.0;
            lit[i] = on;
            let err = old - if on { 255.0 } else { 0.0 };
            let mut spread = |dx: isize, dy: usize, k: f32| {
                let nx = x as isize + dx;
                if nx >= 0 && (nx as usize) < w && y + dy < h {
                    luma[(y + dy) * w + nx as usize] += err * k;
                }
            };
            spread(1, 0, 7.0 / 16.0);
            spread(-1, 1, 3.0 / 16.0);
            spread(0, 1, 5.0 / 16.0);
            spread(1, 1, 1.0 / 16.0);
        }
    }
    lit
}

fn pack(lit: &[bool], packing: Packing) -> [u8; BITMAP] {
    let mut out = [0u8; BITMAP];
    let w = W as usize;
    for (i, _) in lit.iter().enumerate().filter(|(_, on)| **on) {
        let (x, y) = (i % w, i / w);
        match packing {
            Packing::Rows => out[y * (w / 8) + x / 8] |= 0x80 >> (x % 8),
            Packing::Columns => out[y / 8 * w + x] |= 1 << (y % 8),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packings_place_pixels() {
        let mut lit = vec![false; (W * H) as usize];
        lit[0] = true; // x 0, y 0
        lit[W as usize + 9] = true; // x 9, y 1
        let rows = pack(&lit, Packing::Rows);
        assert_eq!(rows[0], 0x80);
        assert_eq!(rows[16 + 1], 0x40);
        let cols = pack(&lit, Packing::Columns);
        assert_eq!(cols[0], 0x01);
        assert_eq!(cols[9], 0x02);
    }

    #[test]
    fn reports_have_their_headers() {
        let b = [0xAAu8; BITMAP];
        let r = report(Proto::Tkl2023, &b);
        assert_eq!((r.len(), r[0], r[1], r[2], r[3], r[642]), (644, 0, 0x1F, 0x81, 0xAA, 0xAA));
        let r = report(Proto::Classic, &b);
        assert_eq!((r.len(), r[0], r[1], r[640], r[641]), (642, 0x61, 0xAA, 0xAA, 0));
    }

    #[test]
    fn black_and_white_stay_exact() {
        let mut img = RgbaImage::from_pixel(W, H, image::Rgba([0, 0, 0, 255]));
        img.put_pixel(5, 5, image::Rgba([255, 255, 255, 255]));
        let lit = mono(&img);
        assert_eq!(lit.iter().filter(|b| **b).count(), 1);
        assert!(lit[5 * W as usize + 5]);
    }
}
