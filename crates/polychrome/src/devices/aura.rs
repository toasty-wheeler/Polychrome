//! ASUS Aura USB mainboard controller (onboard LEDs + addressable ARGB
//! headers, where the case fans and strips plug in).
//!
//! Protocol as implemented by OpenRGB's AuraMainboardController: 65-byte
//! output reports starting with 0xEC. Direct mode streams per-LED colours.

use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};

pub const VID: u16 = 0x0B05;
/// Aura mainboard controller product ids (OpenRGB 1.1's list: its
/// "ASUS Aura Addressable" and "ASUS Aura Motherboard" detectors). Only
/// 0x18F3 tested.
pub const PIDS: &[u16] = &[
    0x1867, 0x1872, 0x18A3, 0x18A5, 0x18F3, 0x1939, 0x19AF, 0x1AA6, 0x1BED,
];

const CMD_DIRECT: u8 = 0x40;
const CMD_EFFECT: u8 = 0x35;
const CMD_FIRMWARE: u8 = 0x82;
const CMD_CONFIG: u8 = 0xB0;
const DIRECT_APPLY: u8 = 0x80;
const OVERFLOW: u8 = 0x10;
const MODE_DIRECT: u8 = 0xFF;
const LEDS_PER_PACKET: usize = 20;
/// Direct channel of the onboard LEDs.
const BOARD_DIRECT: u8 = 0x04;

pub const DEFAULT_HEADER_LEDS: u32 = 30;

pub struct Aura {
    dev: HidDevice,
    board_leds: usize,
    headers: usize,
    /// (LEDs, fans) per header.
    cfg: Vec<HeaderCfg>,
    /// Effect channels: [board, header0, header1, ...]
    effect_channels: Vec<u8>,
    writes: u32,
}

fn packet(bytes: &[u8]) -> [u8; 65] {
    let mut b = [0u8; 65];
    b[0] = 0xEC;
    b[1..1 + bytes.len()].copy_from_slice(bytes);
    b
}

impl Aura {
    fn send(&self, p: &[u8; 65]) -> Result<(), String> {
        self.dev.write(p).map(|_| ()).map_err(|e| e.to_string())
    }

    fn request(&self, cmd: u8) -> Result<[u8; 65], String> {
        self.send(&packet(&[cmd]))?;
        let mut r = [0u8; 65];
        for _ in 0..4 {
            let n = self
                .dev
                .read_timeout(&mut r, 300)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if r[0] == 0xEC && r[1] == cmd & 0x7F {
                return Ok(r);
            }
        }
        Err(format!("no reply to {cmd:#04x}"))
    }

    fn set_direct_mode(&self) -> Result<(), String> {
        // "Gen1" setup command OpenRGB sends first, then direct mode on every channel.
        self.send(&packet(&[0x52, 0x53, 0x00, 0x01]))?;
        for &ch in &self.effect_channels {
            self.send(&packet(&[CMD_EFFECT, ch, 0x00, 0x00, MODE_DIRECT]))?;
        }
        Ok(())
    }

    fn send_direct(&self, channel: u8, colors: &[Rgb]) -> Result<(), String> {
        let mut offset = 0usize;
        while offset < colors.len() {
            let n = (colors.len() - offset).min(LEDS_PER_PACKET);
            let last = offset + n >= colors.len();
            let mut cmd = channel;
            if last {
                cmd |= DIRECT_APPLY;
            }
            if offset > 255 {
                cmd |= OVERFLOW;
            }
            let mut b = packet(&[CMD_DIRECT, cmd, (offset & 0xFF) as u8, n as u8]);
            for (i, c) in colors[offset..offset + n].iter().enumerate() {
                b[5 + i * 3] = c.r;
                b[6 + i * 3] = c.g;
                b[7 + i * 3] = c.b;
            }
            self.send(&b)?;
            offset += n;
        }
        Ok(())
    }

    fn leds(&self) -> Vec<Led> {
        board_layout(self.board_leds, &self.cfg[..self.headers.min(self.cfg.len())])
    }
}

impl Driver for Aura {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        self.writes = self.writes.wrapping_add(1);
        if self.writes % 300 == 0 {
            // Armoury Crate may have switched the effect back.
            self.set_direct_mode()?;
        }
        let (board, rest) = out.colors.split_at(self.board_leds.min(out.colors.len()));
        if !board.is_empty() {
            self.send_direct(BOARD_DIRECT, board)?;
        }
        let mut rest = rest;
        for h in 0..self.headers {
            let n = self.cfg.get(h).map(|c| c.0 as usize).unwrap_or(0).min(rest.len());
            let (chunk, tail) = rest.split_at(n);
            if !chunk.is_empty() {
                self.send_direct(h as u8, chunk)?;
            }
            rest = tail;
        }
        Ok(())
    }

    fn resumed(&mut self) {
        // Put the controller back in direct mode on the next write.
        self.writes = 299;
    }

    fn resize(&mut self, cfg: &[HeaderCfg]) -> Option<Vec<Led>> {
        self.cfg = cfg.iter().map(|&(n, f)| (n.min(120), f.min(8))).collect();
        Some(self.leds())
    }
}

pub fn scan(api: &HidApi) -> Vec<(String, std::ffi::CString, u16)> {
    api.device_list()
        .filter(|d| {
            d.vendor_id() == VID && PIDS.contains(&d.product_id()) && d.usage_page() == 0xFF72
        })
        .map(|d| {
            (
                format!("aura:{:04X}", d.product_id()),
                d.path().to_owned(),
                d.product_id(),
            )
        })
        .collect()
}

pub fn open(
    api: &HidApi,
    path: &std::ffi::CStr,
    key: &str,
    pid: u16,
    cfg: Vec<HeaderCfg>,
) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    let mut a = Aura {
        dev,
        board_leds: 0,
        headers: 0,
        cfg,
        effect_channels: Vec::new(),
        writes: 0,
    };
    let fw_raw = a.request(CMD_FIRMWARE)?;
    let fw: String = fw_raw[2..18]
        .iter()
        .take_while(|b| **b != 0)
        .map(|b| *b as char)
        .collect();
    let cfg = a.request(CMD_CONFIG)?;
    let table = &cfg[4..64];
    a.headers = table[0x02] as usize;
    a.board_leds = table[0x1B] as usize;
    // AULA3-AR32 firmwares number the ARGB effect channels from 0 and put the
    // board after them; others put the board on 0 and headers from 1.
    if fw.starts_with("AULA3-AR32") {
        a.effect_channels.push(a.headers as u8);
        a.effect_channels.extend(0..a.headers as u8);
    } else {
        let start = if a.board_leds > 0 { 1 } else { 0 };
        if a.board_leds > 0 {
            a.effect_channels.push(0);
        }
        a.effect_channels
            .extend((0..a.headers as u8).map(|i| i + start));
    }
    a.set_direct_mode()?;
    let mut notes = vec![format!(
        "{} onboard LEDs and {} addressable (ARGB) headers. Set how many LEDs are chained on each header below.",
        a.board_leds, a.headers
    )];
    if pid != 0x18F3 {
        notes.push("This Aura controller model has not been tested with Polychrome yet.".into());
    }
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: a.headers,
        key: key.to_string(),
        name: "ASUS Aura motherboard".into(),
        vendor: "ASUS".into(),
        backend: "ASUS Aura USB",
        kind: ChromaKind::ChromaLink,
        leds: a.leds(),
        firmware: Some(fw),
        serial: None,
        notes,
    };
    Ok((desc, Box::new(a)))
}

/// Size of the drawn motherboard, in key units (ATX proportions).
pub const BOARD_W: f32 = 12.0;
pub const BOARD_H: f32 = 9.6;
/// ARGB strips wrap after this many LEDs.
/// Spacing of LEDs along a strip, in key widths.
const STRIP_PITCH: f32 = 0.6;
pub const FAN_R: f32 = 1.5;
pub const FAN_PITCH: f32 = 4.0;

/// What hangs off each ARGB header: (LEDs, fans). `fans == 0` is a strip,
/// otherwise the LEDs are split evenly over that many chained fans.
pub type HeaderCfg = (u32, u32);

/// Board LEDs on the I/O shroud and chipset; each ARGB header's LEDs to the
/// right of the board as one straight strip or as a row of fan rings.
pub fn board_layout(board: usize, headers: &[HeaderCfg]) -> Vec<Led> {
    let dot = |name: String, cx: f32, cy: f32, w: f32| Led {
        w,
        shape: super::Shape::Dot,
        ..Led::at(name, cx - w / 2.0, cy - 0.5)
    };
    let mut leds = Vec::new();
    let shroud = board.div_ceil(2);
    for i in 0..board {
        let (cx, cy) = if i < shroud {
            (1.4, 1.0 + i as f32 * (3.4 / shroud.max(1) as f32))
        } else {
            let j = i - shroud;
            (8.9 + j as f32 * (2.4 / (board - shroud).max(1) as f32), 7.9)
        };
        leds.push(dot(format!("Board {}", i + 1), cx, cy, 0.55));
    }
    let mut y = 1.2;
    let x0 = BOARD_W + 1.6;
    for (h, &(n, fans)) in headers.iter().enumerate() {
        let n = n as usize;
        if n == 0 {
            continue; // nothing plugged in
        }
        if fans == 0 {
            for i in 0..n {
                leds.push(dot(format!("ARGB {} · {}", h + 1, i + 1), x0 + i as f32 * STRIP_PITCH, y, 0.5));
            }
            y += 2.0;
        } else {
            let fans = (fans as usize).clamp(1, n.max(1));
            let per = n / fans;
            let mut i = 0;
            for f in 0..fans {
                let count = if f + 1 == fans { n - per * f } else { per };
                let (cx, cy) = (x0 + FAN_R + 0.3 + f as f32 * FAN_PITCH, y + FAN_R);
                for k in 0..count {
                    // Clockwise from the top, like most fans are wired.
                    let a = (k as f32 / count.max(1) as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    leds.push(Led {
                        ring: (h * 8 + f + 1) as u16,
                        ..dot(format!("ARGB {} · {}", h + 1, i + 1), cx + FAN_R * a.cos(), cy + FAN_R * a.sin() + 0.5, 0.42)
                    });
                    i += 1;
                }
            }
            y += FAN_R * 2.0 + 1.6;
        }
    }
    leds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_are_one_row_and_fans_are_rings() {
        let l = board_layout(0, &[(30, 0), (16, 2)]);
        assert_eq!(l.len(), 46);
        let strip: Vec<_> = l.iter().filter(|x| x.name.starts_with("ARGB 1 ")).collect();
        assert!(strip.iter().all(|x| (x.y - strip[0].y).abs() < 1e-3));
        let fan: Vec<_> = l.iter().filter(|x| x.name.starts_with("ARGB 2 ")).take(8).collect();
        let cy = fan.iter().map(|x| x.y).sum::<f32>() / 8.0;
        assert!(fan.iter().any(|x| x.y < cy - 1.0) && fan.iter().any(|x| x.y > cy + 1.0));
    }
}
