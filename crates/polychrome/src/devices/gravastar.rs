//! Gravastar mice on the Compx 2.4 GHz receiver (VID 3554).
//!
//! Protocol read from Gravastar's own WebHID configurator: 16-byte output
//! reports with report id 8 on the FF02 vendor collection, the last byte
//! chosen so the report id plus all 16 bytes sum to 0x55. Lighting is part of
//! the mouse's configuration memory:
//!   addr 160: mode, R, G, B, speed (0-9), brightness (0-9), 0x55 - sum
//!   addr 167: light on/off, 0x55 - value
//! Modes: 0 off, 1/4/5 colour cycling, 2 breathing, 3 static, 6 multicolour static.
//!
//! That memory is the mouse's EEPROM, so this driver only writes when the
//! effect actually changes and rate-limits game colours.

use super::{DeviceDesc, Driver, Hint, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const VID: u16 = 0x3554;
const REPORT_ID: u8 = 8;
const CMD_WRITE: u8 = 7;
const CMD_READ: u8 = 8;
const ADDR_LIGHT: u16 = 160;
const ADDR_LIGHT_ON: u16 = 167;

pub const MODE_CYCLE: u8 = 1;
pub const MODE_BREATHING: u8 = 2;
pub const MODE_STATIC: u8 = 3;

pub struct Gravastar {
    dev: HidDevice,
    last: Option<[u8; 6]>,
    on: Option<bool>,
}

fn report(cmd: u8, addr: u16, data: &[u8]) -> [u8; 17] {
    let mut b = [0u8; 17];
    b[0] = REPORT_ID;
    b[1] = cmd;
    b[3] = (addr >> 8) as u8;
    b[4] = addr as u8;
    b[5] = data.len() as u8;
    b[6..6 + data.len()].copy_from_slice(data);
    let sum: u32 = b[..16].iter().map(|x| *x as u32).sum();
    b[16] = (0x55u32.wrapping_sub(sum) & 0xFF) as u8;
    b
}

fn block_checksum(d: &[u8]) -> u8 {
    (0x55u32.wrapping_sub(d.iter().map(|x| *x as u32).sum()) & 0xFF) as u8
}

impl Gravastar {
    /// Send a report and wait for the receiver to echo it back.
    fn transact(&self, r: &[u8; 17]) -> Result<[u8; 64], String> {
        self.dev.write(r).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 64];
        for _ in 0..6 {
            let n = self
                .dev
                .read_timeout(&mut buf, 250)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if buf[0] == REPORT_ID && buf[1] == r[1] && buf[3] == r[3] && buf[4] == r[4] {
                return Ok(buf);
            }
        }
        Err("mouse did not answer (asleep or out of range?)".into())
    }

    fn read_light(&self) -> Result<[u8; 7], String> {
        let r = self.transact(&report(CMD_READ, ADDR_LIGHT, &[0; 0]).map_len(7))?;
        let mut out = [0u8; 7];
        out.copy_from_slice(&r[6..13]);
        Ok(out)
    }

    fn set_on(&mut self, on: bool) -> Result<(), String> {
        if self.on == Some(on) {
            return Ok(());
        }
        let v = on as u8;
        self.transact(&report(
            CMD_WRITE,
            ADDR_LIGHT_ON,
            &[v, 0x55u8.wrapping_sub(v)],
        ))?;
        self.on = Some(on);
        Ok(())
    }

    fn set_light(&mut self, mode: u8, c: Rgb, speed: u8, brightness: u8) -> Result<(), String> {
        let block = [mode, c.r, c.g, c.b, speed.min(9), brightness.min(9)];
        if self.last == Some(block) {
            return Ok(());
        }
        let mut data = block.to_vec();
        data.push(block_checksum(&block));
        self.transact(&report(CMD_WRITE, ADDR_LIGHT, &data))?;
        self.last = Some(block);
        Ok(())
    }
}

trait MapLen {
    fn map_len(self, n: u8) -> Self;
}
impl MapLen for [u8; 17] {
    /// Read requests carry the wanted length but no data.
    fn map_len(mut self, n: u8) -> Self {
        self[5] = n;
        let sum: u32 = self[..16].iter().map(|x| *x as u32).sum();
        self[16] = (0x55u32.wrapping_sub(sum) & 0xFF) as u8;
        self
    }
}

impl Driver for Gravastar {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        // Colours arrive with brightness applied; send them at full colour and
        // let the mouse's own brightness setting carry the level instead.
        let level = (out.brightness * 9.0).round() as u8;
        let unscale = |c: Rgb| {
            if out.brightness <= 0.01 {
                c
            } else {
                let f = 1.0 / out.brightness;
                Rgb::new(
                    (c.r as f32 * f).min(255.0) as u8,
                    (c.g as f32 * f).min(255.0) as u8,
                    (c.b as f32 * f).min(255.0) as u8,
                )
            }
        };
        match &out.hint {
            Hint::Off => self.set_on(false),
            Hint::Static(c) => {
                self.set_on(true)?;
                self.set_light(MODE_STATIC, unscale(*c), 0, level)
            }
            Hint::Breathing(c, speed) => {
                self.set_on(true)?;
                self.set_light(MODE_BREATHING, unscale(*c), speed_level(*speed), level)
            }
            Hint::Spectrum(speed) => {
                self.set_on(true)?;
                self.set_light(MODE_CYCLE, Rgb::new(255, 0, 0), speed_level(*speed), level)
            }
            Hint::Frame | Hint::Hardware { .. } => {
                // Games / per-LED effects: show the frame's colour statically.
                let c = out.colors.first().copied().unwrap_or_default();
                if c == Rgb::BLACK {
                    return self.set_on(false);
                }
                self.set_on(true)?;
                // Coarsen the colour so tiny changes don't cause writes.
                let q = |v: u8| (v / 16) * 17;
                self.set_light(MODE_STATIC, Rgb::new(q(c.r), q(c.g), q(c.b)), 0, 9)
            }
        }
    }

    fn min_interval(&self) -> Duration {
        Duration::from_millis(1500)
    }

    fn hint_driven(&self) -> bool {
        true
    }

    fn keepalive(&self) -> Option<Duration> {
        None
    }
}

fn speed_level(speed: f32) -> u8 {
    // Polychrome speed 0.1..3.0 -> mouse 0..9
    ((speed.clamp(0.1, 3.0) - 0.1) / 2.9 * 9.0).round() as u8
}

pub fn scan(api: &HidApi) -> Vec<(String, std::ffi::CString)> {
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.usage_page() == 0xFF02)
        .map(|d| {
            (
                format!("gravastar:{:04X}", d.product_id()),
                d.path().to_owned(),
            )
        })
        .collect()
}

pub fn open(
    api: &HidApi,
    path: &std::ffi::CStr,
    key: &str,
) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    let g = Gravastar {
        dev,
        last: None,
        on: None,
    };
    // Reading the light block proves this is a Gravastar-protocol mouse.
    let block = g.read_light()?;
    if block_checksum(&block[..6]) != block[6] {
        return Err("unexpected reply (not a Gravastar mouse?)".into());
    }
    let mut led = Led::at("Mouse", 0.0, 0.0);
    led.chroma = Some(7 * 7 + 3); // logo cell of the Chroma mouse grid
    led.w = 2.0;
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: "Gravastar mouse".into(),
        vendor: "Gravastar".into(),
        backend: "Gravastar 2.4G",
        kind: ChromaKind::Mouse,
        leds: vec![led],
        firmware: None,
        serial: None,
        notes: vec![
            "Uses the mouse's built-in effects. Game colours update at most every 1.5 s, because each change is written to the mouse's memory.".into(),
            "Works through the 2.4 GHz receiver. Over Bluetooth the mouse can't be reached.".into(),
        ],
    };
    Ok((desc, Box::new(g)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_request_matches_probe() {
        // The request verified on real hardware.
        let r = report(CMD_READ, ADDR_LIGHT, &[]).map_len(7);
        let sum: u32 = r.iter().map(|x| *x as u32).sum();
        assert_eq!(sum & 0xFF, 0x55);
        assert_eq!(&r[..6], &[8, 8, 0, 0, 160, 7]);
    }

    #[test]
    fn block_checksum_matches_device() {
        // Block read from the real mouse: 01 FF 00 FF 00 06 50
        assert_eq!(block_checksum(&[0x01, 0xFF, 0x00, 0xFF, 0x00, 0x06]), 0x50);
    }
}
