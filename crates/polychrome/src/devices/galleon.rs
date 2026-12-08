//! Corsair Galleon 100 SD keyboard lighting (1B1C:2B0C), with the protocol
//! as Nexus (github.com/hello-nexus/nexus) documents it; no code taken.
//! Untested.
//!
//! 128-byte reports (report id 0 in front) on the vendor interface (usage
//! page FF42): 00 01 00 cmd args…, answered with the command at byte 3 and
//! a status at byte 4 (0 = OK).
//! - 01 03 00 mode: 02 = software (lights from the host), 01 = hardware;
//! - 0D handle 22 00 opens a write to the direct-colour resource (handles
//!   0–3; another program may hold one), 05 01 handle closes it;
//! - 06 handle len(LE) 00 00 + data, then 07 handle + data: the write, 119
//!   bytes in the first report, 123 in each after (2 ms apart, unanswered).
//! The data is 12 00 then RGB per HID key usage, up to usage 145.
//!
//! The Stream Deck keys and dials (2B18) are a separate device, left alone.

use super::{DeviceDesc, Driver, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const VID: u16 = 0x1B1C;
pub const PID: u16 = 0x2B0C;
const USAGE_PAGE: u16 = 0xFF42;
const WIRE: usize = 128;
const MAX_HANDLE: u8 = 3;

/// The lit keys by HID usage, with their names (as OpenRGB names keys, so
/// keyboard_geom can place them). Usages past the standard keys are lights
/// nobody has named; they go in a row above the board.
const KEYS: &[(u8, &str)] = &[
    (4, "A"), (5, "B"), (6, "C"), (7, "D"), (8, "E"), (9, "F"), (10, "G"), (11, "H"), (12, "I"),
    (13, "J"), (14, "K"), (15, "L"), (16, "M"), (17, "N"), (18, "O"), (19, "P"), (20, "Q"),
    (21, "R"), (22, "S"), (23, "T"), (24, "U"), (25, "V"), (26, "W"), (27, "X"), (28, "Y"),
    (29, "Z"), (30, "1"), (31, "2"), (32, "3"), (33, "4"), (34, "5"), (35, "6"), (36, "7"),
    (37, "8"), (38, "9"), (39, "0"), (40, "Enter"), (41, "Escape"), (42, "Backspace"),
    (43, "Tab"), (44, "Space"), (45, "-"), (46, "="), (47, "["), (48, "]"), (49, "\\"),
    (50, "#"), (51, ";"), (52, "'"), (53, "`"), (54, ","), (55, "."), (56, "/"),
    (57, "Caps Lock"), (58, "F1"), (59, "F2"), (60, "F3"), (61, "F4"), (62, "F5"), (63, "F6"),
    (64, "F7"), (65, "F8"), (66, "F9"), (67, "F10"), (68, "F11"), (69, "F12"),
    (70, "Print Screen"), (71, "Scroll Lock"), (72, "Pause/Break"), (73, "Insert"),
    (74, "Home"), (75, "Page Up"), (76, "Delete"), (77, "End"), (78, "Page Down"),
    (79, "Right Arrow"), (80, "Left Arrow"), (81, "Down Arrow"), (82, "Up Arrow"),
    (83, "Num Lock"), (84, "Number Pad /"), (85, "Number Pad *"), (86, "Number Pad -"),
    (87, "Number Pad +"), (88, "Number Pad Enter"), (89, "Number Pad 1"), (90, "Number Pad 2"),
    (91, "Number Pad 3"), (92, "Number Pad 4"), (93, "Number Pad 5"), (94, "Number Pad 6"),
    (95, "Number Pad 7"), (96, "Number Pad 8"), (97, "Number Pad 9"), (98, "Number Pad 0"),
    (99, "Number Pad ."), (100, "\\ (ISO)"), (101, "Menu"), (105, "Left Control"),
    (106, "Left Shift"), (107, "Left Alt"), (108, "Left Windows"), (109, "Right Control"),
    (110, "Right Shift"), (111, "Right Alt"), (115, "Top light 1"), (116, "Top light 2"),
    (117, "Top light 3"), (118, "Top light 4"), (119, "Top light 5"), (122, "Right Fn"),
    (124, "Top light 6"), (129, "Top light 7"), (130, "Top light 8"), (131, "Top light 9"),
    (132, "Top light 10"), (133, "Top light 11"), (134, "Top light 12"), (135, "Top light 13"),
    (139, "Top light 14"), (140, "Top light 15"), (141, "Top light 16"), (142, "Top light 17"),
    (143, "Top light 18"), (144, "Top light 19"), (145, "Top light 20"),
];

fn command(cmd: u8, args: &[u8]) -> [u8; WIRE + 1] {
    let mut r = [0u8; WIRE + 1];
    r[2] = 0x01;
    r[4] = cmd;
    r[5..5 + args.len()].copy_from_slice(args);
    r
}

/// The direct-colour data for one frame.
fn payload(colors: &[Rgb]) -> Vec<u8> {
    let last = KEYS[KEYS.len() - 1].0 as usize;
    let mut d = vec![0u8; 2 + (last + 1) * 3];
    d[0] = 0x12;
    for (i, (usage, _)) in KEYS.iter().enumerate() {
        let c = colors.get(i).copied().unwrap_or(Rgb::BLACK);
        let at = 2 + *usage as usize * 3;
        d[at..at + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    d
}

/// The block-write reports for `data`.
fn blocks(handle: u8, data: &[u8]) -> Vec<[u8; WIRE + 1]> {
    let first = data.len().min(WIRE - 9);
    let mut h = command(0x06, &[handle, data.len() as u8, (data.len() >> 8) as u8]);
    h[10..10 + first].copy_from_slice(&data[..first]);
    let mut out = vec![h];
    for c in data[first..].chunks(WIRE - 5) {
        let mut n = command(0x07, &[handle]);
        n[6..6 + c.len()].copy_from_slice(c);
        out.push(n);
    }
    out
}

/// The status in an answer to `cmd`, if `r` is one.
fn status(cmd: u8, r: &[u8]) -> Option<u8> {
    let r = if r.len() == WIRE + 1 && r[0] == 0 { &r[1..] } else { r };
    (r.len() > 4 && r[3] == cmd).then(|| r[4])
}

pub fn scan(api: &HidApi) -> Vec<(String, std::ffi::CString)> {
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID && d.usage_page() == USAGE_PAGE)
        .map(|d| (format!("galleon:{}", d.serial_number().unwrap_or("")), d.path().to_owned()))
        .collect()
}

pub fn open(api: &HidApi, path: &std::ffi::CStr, key: &str) -> Result<(DeviceDesc, Box<dyn Driver>), String> {
    let dev = api.open_path(path).map_err(|e| e.to_string())?;
    let g = Galleon { dev, handle: None };
    g.software()?;
    let mut leds: Vec<Led> = KEYS
        .iter()
        .enumerate()
        .map(|(i, (_, name))| Led::at(format!("Key: {name}"), i as f32, 0.0))
        .collect();
    super::keyboard_geom::refine(&mut leds);
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: key.to_string(),
        name: "Corsair Galleon 100 SD".into(),
        vendor: "Corsair".into(),
        backend: "Corsair HID",
        kind: ChromaKind::Keyboard,
        leds,
        firmware: None,
        serial: None,
        notes: vec![
            "Untested: built from published protocol notes. Close iCUE first.".into(),
            "Only the keyboard's lights; its Stream Deck keys and dials are left alone.".into(),
        ],
    };
    Ok((desc, Box::new(g)))
}

struct Galleon {
    dev: HidDevice,
    /// The write handle that last worked.
    handle: Option<u8>,
}

impl Galleon {
    fn drain(&self) {
        let mut b = [0u8; WIRE + 1];
        while matches!(self.dev.read_timeout(&mut b, 0), Ok(n) if n > 0) {}
    }

    /// Send a command and wait up to `ms` for its answer's status.
    fn exchange(&self, r: &[u8; WIRE + 1], ms: i32) -> Result<Option<u8>, String> {
        self.dev.write(r).map_err(|e| e.to_string())?;
        let mut b = [0u8; WIRE + 1];
        let until = std::time::Instant::now() + Duration::from_millis(ms as u64);
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now()).as_millis() as i32;
            match self.dev.read_timeout(&mut b, left) {
                Ok(n) if n > 0 => {
                    if let Some(s) = status(r[4], &b[..n]) {
                        return Ok(Some(s));
                    }
                }
                _ => return Ok(None),
            }
        }
    }

    fn software(&self) -> Result<(), String> {
        self.drain();
        self.exchange(&command(0x01, &[0x03, 0x00, 0x02]), 300).map(|_| ())
    }

    /// Open a write; a handle counts when it is accepted or unanswered.
    fn start(&self, handle: u8) -> Result<bool, String> {
        self.drain();
        Ok(matches!(self.exchange(&command(0x0D, &[handle, 0x22, 0x00]), 20)?, None | Some(0)))
    }
}

impl Driver for Galleon {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        let handle = match self.handle {
            Some(h) if self.start(h)? => h,
            _ => {
                self.handle = None;
                let mut found = None;
                for h in 0..=MAX_HANDLE {
                    if self.start(h)? {
                        found = Some(h);
                        break;
                    }
                }
                // Every handle busy (iCUE?): skip this frame.
                let Some(h) = found else { return Ok(()) };
                self.handle = Some(h);
                h
            }
        };
        for (i, b) in blocks(handle, &payload(out.colors)).iter().enumerate() {
            if i == 0 {
                self.exchange(b, 5)?;
            } else {
                self.dev.write(b).map_err(|e| e.to_string())?;
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.exchange(&command(0x05, &[0x01, handle]), 20)?;
        Ok(())
    }
    fn min_interval(&self) -> Duration {
        Duration::from_millis(33)
    }
    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }
    fn resumed(&mut self) {
        let _ = self.software();
    }
}

impl Drop for Galleon {
    fn drop(&mut self) {
        // Give the lights back to the keyboard.
        let _ = self.dev.write(&command(0x01, &[0x03, 0x00, 0x01]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let d = payload(&[Rgb { r: 1, g: 2, b: 3 }; 200]);
        assert_eq!(d.len(), 2 + 146 * 3);
        assert_eq!(&d[..2], &[0x12, 0]);
        assert_eq!(&d[2 + 4 * 3..2 + 5 * 3], &[1, 2, 3]);
        assert_eq!(&d[2 + 102 * 3..2 + 103 * 3], &[0, 0, 0]); // no key 102
        let b = blocks(1, &d);
        assert_eq!(b.len(), 4); // 119 + 123 + 123 + 75
        assert_eq!(&b[0][..10], &[0, 0, 1, 0, 6, 1, 0xB8, 1, 0, 0]);
        assert_eq!(&b[0][10..12], &d[..2]);
        assert_eq!(&b[1][1..6], &[0, 1, 0, 7, 1]);
        assert_eq!(b[1][6], d[119]);
        assert_eq!(status(0x0D, &command(0x0D, &[0])), Some(0));
        let mut leds: Vec<Led> = KEYS.iter().enumerate().map(|(i, (_, n))| Led::at(format!("Key: {n}"), i as f32, 0.0)).collect();
        assert!(super::super::keyboard_geom::refine(&mut leds));
    }
}
