//! NZXT Kraken Z (Z53/Z63/Z73), Kraken 2023 / Elite and 2024 Elite / Plus
//! screens. Written from the protocol as liquidctl documents it (no code
//! taken):
//!
//! - commands are 64-byte HID reports, answers are told apart by their
//!   first two bytes;
//! - pictures go into one of 16 slots ("buckets") in the cooler's memory
//!   over a bulk endpoint (0x02), then the screen is switched to that slot;
//!   Kraken 2023 firmware 2.x takes a 16-bit picture directly instead;
//! - the cooler's own liquid-temperature screen is mode 2.
//!
//! Each picture is written into the cooler's memory, so Kraken screens get
//! pictures and GIFs (uploaded once per change), never a frame stream.

use super::usb::BulkLink;
use super::{Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;
use std::time::Duration;

const VID: u16 = 0x1E71;
const MEMORY_KB: usize = 24_320;
const MAGIC: [u8; 12] = [0x12, 0xFA, 0x01, 0xE8, 0xAB, 0xCD, 0xEF, 0x98, 0x76, 0x54, 0x32, 0x10];

struct Model {
    pid: u16,
    name: &'static str,
    size: u32,
    chunk: usize,
}

const MODELS: [Model; 5] = [
    Model { pid: 0x3008, name: "NZXT Kraken Z", size: 320, chunk: 512 },
    Model { pid: 0x300C, name: "NZXT Kraken Elite (2023)", size: 640, chunk: 2 << 20 },
    Model { pid: 0x300E, name: "NZXT Kraken (2023)", size: 240, chunk: 2 << 20 },
    Model { pid: 0x3012, name: "NZXT Kraken Elite (2024)", size: 640, chunk: 2 << 20 },
    Model { pid: 0x3014, name: "NZXT Kraken Plus (2024)", size: 240, chunk: 2 << 20 },
];

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    for m in &MODELS {
        let mut seen = std::collections::HashSet::new();
        for d in ctx.hid(VID, &[m.pid]) {
            let serial = d.serial_number().unwrap_or("").to_string();
            if !seen.insert(serial.clone()) {
                continue;
            }
            let path = d.path().to_owned();
            let usb = ctx
                .usb(VID, &[m.pid])
                .find(|u| serial.is_empty() || u.serial_number() == Some(serial.as_str()))
                .cloned();
            let (pid, name, size, chunk) = (m.pid, m.name, m.size, m.chunk);
            out.push(Candidate {
                key: format!("panel:kraken:{pid:04x}:{serial}"),
                name: format!("{name} screen"),
                note: "Close NZXT CAM first; only one program can drive the screen.",
                default_on: true,
                open: Arc::new(move || {
                    let usb = usb.as_ref().ok_or("the screen's USB interface is missing")?;
                    Ok(Box::new(Kraken::open(&path, usb, pid, size, chunk)?) as Box<dyn Panel>)
                }),
            });
        }
    }
    out
}

struct Kraken {
    hid: hidapi::HidDevice,
    bulk: BulkLink,
    pid: u16,
    size: u32,
    chunk: usize,
    fw_major: u8,
    brightness: u8,
    orientation: u8,
}

impl Kraken {
    fn open(path: &std::ffi::CStr, usb: &nusb::DeviceInfo, pid: u16, size: u32, chunk: usize) -> Result<Kraken, String> {
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        let hid = api.open_path(path).map_err(|e| e.to_string())?;
        let bulk = BulkLink::open(usb, None, Some(0x02))?;
        let mut k = Kraken { hid, bulk, pid, size, chunk, fw_major: 0, brightness: 50, orientation: 0 };
        k.drain();
        // Status updates every 0.5 s, as liquidctl sets them up.
        k.write(&[0x70, 0x02, 0x01, 0xB8, 0x01])?;
        k.write(&[0x70, 0x01])?;
        k.write(&[0x10, 0x01])?;
        if let Ok(m) = k.read_until(&[0x11, 0x01]) {
            k.fw_major = m[0x11];
        }
        k.write(&[0x30, 0x01])?;
        if let Ok(m) = k.read_until(&[0x31, 0x01]) {
            k.brightness = m[0x18];
            k.orientation = m[0x1A];
        }
        Ok(k)
    }

    fn write(&self, data: &[u8]) -> Result<(), String> {
        let mut r = [0u8; 64];
        r[..data.len()].copy_from_slice(data);
        self.hid.write(&r).map(|_| ()).map_err(|e| format!("write: {e}"))
    }

    fn read(&self) -> Result<[u8; 64], String> {
        let mut r = [0u8; 64];
        match self.hid.read_timeout(&mut r, 1000) {
            Ok(n) if n > 0 => Ok(r),
            Ok(_) => Err("the cooler did not answer".into()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn read_until(&self, prefix: &[u8; 2]) -> Result<[u8; 64], String> {
        for _ in 0..20 {
            let m = self.read()?;
            if m[..2] == prefix[..] {
                return Ok(m);
            }
        }
        Err(format!("no {:02x}{:02x} answer", prefix[0], prefix[1]))
    }

    fn ask(&self, data: &[u8]) -> Result<[u8; 64], String> {
        self.write(data)?;
        self.read()
    }

    fn drain(&self) {
        let mut r = [0u8; 64];
        while matches!(self.hid.read_timeout(&mut r, 5), Ok(n) if n > 0) {}
    }

    fn firmware2(&self) -> bool {
        self.pid == 0x300E && self.fw_major == 2
    }

    fn bulk_send(&mut self, info: [u8; 8], data: &[u8]) -> Result<(), String> {
        let mut header = MAGIC.to_vec();
        header.extend_from_slice(&info);
        self.bulk.write(&header, Duration::from_secs(2), false)?;
        for c in data.chunks(self.chunk) {
            self.bulk.write(c, Duration::from_secs(10), false)?;
        }
        Ok(())
    }

    /// Store `data` (kind 2 = picture as RGBx, 1 = GIF file) in a free slot
    /// and show it.
    fn store(&mut self, kind: u8, data: &[u8]) -> Result<(), String> {
        let mut info = [kind, 0, 0, 0, 0, 0, 0, 0];
        info[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
        if self.firmware2() {
            // Direct transfer, no slots.
            self.drain();
            self.ask(&[0x36, 0x01, 0x00, 0x01, 0x06])?;
            self.bulk_send(info, data)?;
            self.ask(&[0x36, 0x02])?;
            return Ok(());
        }
        self.drain();
        self.ask(&[0x36, 0x03])?;
        let mut slots = Vec::with_capacity(16);
        for i in 0..16u8 {
            slots.push(self.ask(&[0x30, 0x04, i])?);
        }
        let free = slots.iter().position(|s| s[15..].iter().all(|b| *b == 0));
        let mut idx = free.unwrap_or(0) as u8;
        // A slot that won't delete is in use by the screen; try the next.
        loop {
            if idx >= 16 {
                return Err("no free picture slot in the cooler".into());
            }
            if self.delete(idx)? {
                if free.is_none() {
                    self.delete(idx)?;
                }
                break;
            }
            idx += 1;
        }
        let kb = (MAGIC.len() + 8 + data.len()).div_ceil(1024);
        let start = match slot_offset(&slots, idx as usize, kb) {
            Some(s) => s,
            None => {
                // Memory is fragmented: liquid mode, clear every slot, start at 0.
                self.ask(&[0x38, 0x01, 0x02, 0x00])?;
                for i in 0..16 {
                    let _ = self.delete(i);
                }
                idx = 0;
                0
            }
        };
        let s = (start as u16).to_le_bytes();
        let k = (kb as u16).to_le_bytes();
        let r = self.ask(&[0x32, 0x01, idx, idx + 1, s[0], s[1], k[0], k[1], 0x01])?;
        if r[14] != 1 {
            return Err("the cooler refused the picture slot".into());
        }
        self.ask(&[0x36, 0x01, idx])?;
        self.bulk_send(info, data)?;
        self.write(&[0x36, 0x02])?;
        let r = self.ask(&[0x38, 0x01, 0x04, idx])?;
        if r[14] != 1 {
            return Err("the cooler did not switch to the new picture".into());
        }
        Ok(())
    }

    fn delete(&self, idx: u8) -> Result<bool, String> {
        self.write(&[0x32, 0x02, idx])?;
        Ok(self.read_until(&[0x33, 0x02])?[14] == 1)
    }
}

/// Where a picture of `kb` KiB can go for slot `idx` (KiB offset), given the
/// 16 slot answers (start at bytes 17–18, size at 19–20, little-endian).
pub fn slot_offset(slots: &[[u8; 64]], idx: usize, kb: usize) -> Option<usize> {
    let at = |s: &[u8; 64]| u16::from_le_bytes([s[17], s[18]]) as usize;
    let len = |s: &[u8; 64]| u16::from_le_bytes([s[19], s[20]]) as usize;
    let cur = &slots[idx];
    if kb <= len(cur) {
        return Some(at(cur));
    }
    let (mut lo, mut hi) = (at(cur), 0);
    let mut clash = false;
    for (i, s) in slots.iter().enumerate() {
        let (a, e) = (at(s), at(s) + len(s));
        hi = hi.max(e);
        lo = lo.min(a);
        if (a > at(cur) && a < at(cur) + kb) || (a < at(cur) && e > a) || (a == at(cur) && i != idx) {
            clash = true;
        }
    }
    if !clash {
        Some(at(cur))
    } else if hi + kb < MEMORY_KB {
        Some(hi)
    } else if kb < lo {
        Some(0)
    } else {
        None
    }
}

fn rotate(frame: &RgbaImage, orientation: u8) -> RgbaImage {
    // The cooler turns the screen by `orientation` × 90°; undo it.
    match orientation & 3 {
        1 => image::imageops::rotate270(frame),
        2 => image::imageops::rotate180(frame),
        3 => image::imageops::rotate90(frame),
        _ => frame.clone(),
    }
}

impl Panel for Kraken {
    fn size(&self) -> (u32, u32) {
        (self.size, self.size)
    }
    fn max_fps(&self) -> f32 {
        1.0
    }
    fn streams(&self) -> bool {
        false
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let f = rotate(frame, self.orientation);
        if self.firmware2() {
            let data = super::rgb565_rows(&f, true);
            // Twice, as NZXT's software does after start-up.
            self.store(6, &data)?;
            self.store(6, &data)
        } else {
            let mut data = Vec::with_capacity((self.size * self.size * 4) as usize);
            for p in f.pixels() {
                data.extend_from_slice(&[p[0], p[1], p[2], 0]);
            }
            self.store(2, &data)
        }
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        self.brightness = pct.min(100);
        self.write(&[0x30, 0x02, 0x01, self.brightness, 0, 0, 0x01, self.orientation])
    }
    fn has_builtin(&self) -> bool {
        true
    }
    fn builtin(&mut self) -> Result<(), String> {
        let r = self.ask(&[0x38, 0x01, 0x02, 0x00])?;
        if r[14] == 1 { Ok(()) } else { Err("the cooler did not switch to its liquid screen".into()) }
    }
    fn release(&mut self) {
        let _ = self.builtin();
    }
    fn round(&self) -> bool {
        true
    }
    fn store_gif(&mut self, frames: &[RgbaImage], delay_ms: u16) -> Result<(), String> {
        self.gif(frames, delay_ms)
    }
}

impl Kraken {
    /// An animated GIF stored in the cooler (not on firmware 2.x).
    fn gif(&mut self, frames: &[RgbaImage], delay_ms: u16) -> Result<(), String> {
        if self.firmware2() {
            return Err("GIFs aren't supported on this cooler's firmware".into());
        }
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut gif, 10);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite).map_err(|e| e.to_string())?;
            for f in frames {
                let f = rotate(f, self.orientation);
                let fr = image::Frame::from_parts(f, 0, 0, image::Delay::from_numer_denom_ms(delay_ms.max(20) as u32, 1));
                enc.encode_frame(fr).map_err(|e| e.to_string())?;
            }
        }
        if gif.len() / 1000 >= MEMORY_KB {
            return Err("the GIF is too big for the cooler".into());
        }
        self.store(1, &gif)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(at: u16, len: u16) -> [u8; 64] {
        let mut s = [0u8; 64];
        s[17..19].copy_from_slice(&at.to_le_bytes());
        s[19..21].copy_from_slice(&len.to_le_bytes());
        s
    }

    #[test]
    fn slot_placement() {
        let mut slots = vec![[0u8; 64]; 16];
        // Empty memory: slot 0 at 0.
        assert_eq!(slot_offset(&slots, 0, 400), Some(0));
        // Slot 0 holds 400 KiB; a 300 KiB picture fits in it.
        slots[0] = slot(0, 400);
        assert_eq!(slot_offset(&slots, 0, 300), Some(0));
        // Slot 1 is empty but would clash with slot 0 at 0: goes after it.
        assert_eq!(slot_offset(&slots, 1, 300), Some(400));
    }
}

/// Every NZXT Kraken screen model: name, square size (round screens).
pub fn models() -> impl Iterator<Item = (&'static str, u32)> {
    MODELS.iter().map(|m| (m.name, m.size))
}
