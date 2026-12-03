//! NZXT Kraken X42/X52/X62/X72 (USB 1E71:170E) pump lighting: logo + 8-LED ring.
//!
//! Lighting only, as documented by liquidctl's kraken2 driver: report 0x02,
//! command 0x4C, channel "sync", mode "super-fixed" (one colour per LED).
//! Polychrome never sends pump or fan commands.

use super::{ring, DeviceDesc, Driver, Output};
use chroma_types::ChromaKind;
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const VID: u16 = 0x1E71;
pub const PID: u16 = 0x170E;

pub struct Kraken {
    dev: HidDevice,
}

impl Kraken {
    /// Drain the status reports the device streams on its own (only reads;
    /// nothing is sent): liquid temperature, fan and pump RPM.
    fn read_status(&mut self) {
        let mut r = [0u8; 64];
        let mut last = None;
        for _ in 0..32 {
            match self.dev.read_timeout(&mut r, 0) {
                Ok(n) if n >= 7 => {
                    if let Some(s) = parse_status(&r[..n]) {
                        last = Some(s);
                    }
                }
                _ => break,
            }
        }
        if let Some((t, fan, pump)) = last {
            crate::sensors::kraken_status(t, fan, pump);
        }
    }
}

/// kraken2 status report 0x04: liquid °C (+ tenths), fan RPM, pump RPM (big endian).
pub fn parse_status(r: &[u8]) -> Option<(f32, u16, u16)> {
    if r.len() < 7 || r[0] != 0x04 {
        return None;
    }
    let t = r[1] as f32 + r[2] as f32 / 10.0;
    let fan = u16::from_be_bytes([r[3], r[4]]);
    let pump = u16::from_be_bytes([r[5], r[6]]);
    (t > 1.0 && t < 100.0).then_some((t, fan, pump))
}

#[cfg(test)]
#[test]
fn parses_status_report() {
    assert_eq!(parse_status(&[0x04, 31, 4, 0x03, 0xFC, 0x0A, 0xC8]), Some((31.4, 1020, 2760)));
    assert_eq!(parse_status(&[0x02, 31, 4, 0, 0, 0, 0]), None);
}

impl Driver for Kraken {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let mut b = [0u8; 65];
        b[0] = 0x02; // report id
        b[1] = 0x4C;
        b[2] = 0x00; // channel: sync (logo + ring)
        b[3] = 0x00; // mode: fixed / super-fixed
        b[4] = 0x02; // speed "normal", step 0
        let logo = out.colors.first().copied().unwrap_or_default();
        // The logo takes GRB, the ring RGB.
        b[5] = logo.g;
        b[6] = logo.r;
        b[7] = logo.b;
        for i in 0..8 {
            let c = out.colors.get(1 + i).copied().unwrap_or_default();
            b[8 + i * 3] = c.r;
            b[9 + i * 3] = c.g;
            b[10 + i * 3] = c.b;
        }
        let r = self.dev.write(&b).map(|_| ()).map_err(|e| e.to_string());
        self.read_status();
        r
    }

    fn min_interval(&self) -> Duration {
        // The pump controller is slow; ~20 updates per second is plenty.
        Duration::from_millis(50)
    }

    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(5))
    }
}

pub fn scan(api: &HidApi) -> Vec<std::ffi::CString> {
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .map(|d| d.path().to_owned())
        .collect()
}

pub fn open(api: &HidApi, path: &std::ffi::CStr) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    // The device streams a status report; byte 0x0B.. is the firmware version.
    let mut r = [0u8; 64];
    let fw = match dev.read_timeout(&mut r, 1500) {
        Ok(n) if n >= 15 && r[0] == 0x04 => Some(format!(
            "{}.{}.{}",
            r[0x0B],
            ((r[0x0C] as u16) << 8) | r[0x0D] as u16,
            r[0x0E]
        )),
        _ => None,
    };
    let mut leds = vec![super::logo(0.0, 0.0)];
    leds.extend(ring("Ring", 8, 0.0, 0.0, 1.8));
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: "nzxt:170E".into(),
        name: "NZXT Kraken X (pump)".into(),
        vendor: "NZXT".into(),
        backend: "NZXT Kraken HID",
        kind: ChromaKind::ChromaLink,
        leds,
        firmware: fw,
        serial: None,
        notes: vec!["Lighting only: Polychrome never changes pump or fan speeds.".into()],
    };
    Ok((desc, Box::new(Kraken { dev })))
}
