//! Cooler screens that take a whole JPEG per frame, split over 1025-byte HID
//! output reports: ID-Cooling FX-LCD, ASRock's AIO LCDs and the ASUS ROG
//! Strix SLC IV LCD. Written from the protocol facts Nexus documents (no
//! code taken). None has been run against real hardware.
//!
//! - ID-Cooling: two "CRT" command reports turn the screen on ("DIS") and set
//!   its backlight ("LIG"). A frame's first report carries a "CRT…DRA" header
//!   with the length (JPEG + 32, big-endian) and a 0xB1 marker, then 992
//!   bytes; later reports are 1024 bare bytes. "CLE" and "HAN" give it back.
//! - ASRock and ASUS: control messages are HTTP-like text ("POST conn 1",
//!   SeqNumber / Date headers, optional JSON body) inside a 0x5A frame with a
//!   big-endian length, a byte-sum checksum and escaping (0x5A → 5B 01,
//!   0x5B → 5B 02). Frame reports start 00 5C, the framed length (21 +
//!   chunk), then a 21-byte descriptor: [stamp], 0, chunk count, 0, chunk
//!   index, 1 (JPEG); 1000 JPEG bytes per report. ASUS puts the second of the
//!   minute in the stamp byte; ASRock leaves it 0.
//! - ASRock: frames count only after the connect reply says bootFinish 1;
//!   real-time display is switched on again every 10 s.
//! - ASUS: conn, power resume, waterBlockScreen on, devStateGet, then
//!   real-time display on with the first frame (and after any gap of 3 s).

use super::{Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const REPORT: usize = 1025;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    IdCooling,
    AsRock,
    Asus,
}

struct Model {
    vid: u16,
    pids: &'static [u16],
    name: &'static str,
    size: u32,
    round: bool,
    kind: Kind,
    fps: f32,
}

const MODELS: [Model; 3] = [
    Model { vid: 0x2000, pids: &[0x3000], name: "ID-Cooling FX-LCD", size: 240, round: true, kind: Kind::IdCooling, fps: 30.0 },
    Model { vid: 0x26CE, pids: &[0x0012, 0x0A10, 0x0A11, 0x0A12], name: "ASRock AIO LCD", size: 480, round: false, kind: Kind::AsRock, fps: 24.0 },
    Model { vid: 0x0B05, pids: &[0x1DE6], name: "ASUS ROG Strix SLC IV LCD", size: 720, round: false, kind: Kind::Asus, fps: 20.0 },
];

/// Every model, for the virtual screen list: name, size, round.
pub fn models() -> impl Iterator<Item = (&'static str, u32, bool)> {
    MODELS.iter().map(|m| (m.name, m.size, m.round))
}

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    for m in &MODELS {
        let mut units: Vec<(u16, String, Vec<std::ffi::CString>)> = Vec::new();
        for d in ctx.hid(m.vid, m.pids) {
            let serial = d.serial_number().unwrap_or("").to_string();
            match units.iter_mut().find(|(p, s, _)| *p == d.product_id() && *s == serial) {
                Some((_, _, paths)) => paths.push(d.path().to_owned()),
                None => units.push((d.product_id(), serial, vec![d.path().to_owned()])),
            }
        }
        for (pid, serial, mut paths) in units {
            paths.sort();
            let (kind, size, round, fps) = (m.kind, m.size, m.round, m.fps);
            out.push(Candidate {
                key: format!("panel:{:04x}-{pid:04x}:{serial}", m.vid),
                name: format!("{} screen", m.name),
                note: "Close the maker's app first (Armoury Crate, ASRock's LCD tool, ID-Cooling's app); only one program can drive the screen. Untested on real hardware.",
                // Untested: taken over only when the user turns it on.
                default_on: false,
                open: Arc::new(move || Ok(Box::new(JpegHid::open(&paths, kind, size, round, fps)?) as Box<dyn Panel>)),
            });
        }
    }
    out
}

struct JpegHid {
    dev: hidapi::HidDevice,
    kind: Kind,
    size: u32,
    round: bool,
    fps: f32,
    seq: u32,
    booted: bool,
    last_realtime: Option<Instant>,
    last_frame: Option<Instant>,
    brightness: Option<u8>,
}

impl JpegHid {
    fn open(paths: &[std::ffi::CString], kind: Kind, size: u32, round: bool, fps: f32) -> Result<JpegHid, String> {
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        let mut last = "no HID interface".to_string();
        for p in paths {
            let dev = match api.open_path(p) {
                Ok(d) => d,
                Err(e) => {
                    last = e.to_string();
                    continue;
                }
            };
            let mut s = JpegHid { dev, kind, size, round, fps, seq: 0, booted: false, last_realtime: None, last_frame: None, brightness: None };
            match s.start() {
                Ok(()) => return Ok(s),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn start(&mut self) -> Result<(), String> {
        match self.kind {
            Kind::IdCooling => {
                self.send(&crt(b"DIS", &[]))?;
                self.send(&crt(b"LIG", &[0x00, 0x00, 0x19]))
            }
            Kind::AsRock => {
                let reply = self.ask("conn", None)?.ok_or("the screen did not answer")?;
                if status(&reply).as_deref() != Some("200") {
                    return Err("the screen refused the connection".into());
                }
                self.booted = boot_finished(&reply);
                Ok(())
            }
            Kind::Asus => {
                self.ask("conn", None)?;
                self.ask("power", Some(r#"{"event":"resume"}"#))?;
                self.ask("waterBlockScreen", Some(r#"{"enable":true}"#))?;
                self.ask("devStateGet", None)?;
                self.booted = true;
                Ok(())
            }
        }
    }

    fn send(&self, data: &[u8]) -> Result<(), String> {
        let mut r = vec![0u8; REPORT];
        let n = data.len().min(REPORT);
        r[..n].copy_from_slice(&data[..n]);
        self.dev.write(&r).map(|_| ()).map_err(|e| format!("write: {e}"))
    }

    fn post(&mut self, command: &str, json: Option<&str>) -> Result<(), String> {
        let text = message(command, self.seq, json);
        self.seq += 1;
        let framed = encode(text.as_bytes());
        if framed.len() > REPORT {
            return Err(format!("{command}: message too long"));
        }
        self.send(&framed)
    }

    /// Send a control message and wait (briefly) for an answer.
    fn ask(&mut self, command: &str, json: Option<&str>) -> Result<Option<Vec<u8>>, String> {
        self.post(command, json)?;
        let mut buf = [0u8; REPORT];
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            match self.dev.read_timeout(&mut buf, 100) {
                Ok(n) if n > 0 => {
                    let d = decode(&buf[..n]);
                    if !d.is_empty() {
                        return Ok(Some(d));
                    }
                }
                Ok(_) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(None)
    }

    fn drain(&self) {
        let mut buf = [0u8; REPORT];
        for _ in 0..4 {
            if !matches!(self.dev.read_timeout(&mut buf, 0), Ok(n) if n > 0) {
                break;
            }
        }
    }

    /// Before each frame: keep the screen in real-time mode.
    fn before_frame(&mut self) -> Result<bool, String> {
        let now = Instant::now();
        match self.kind {
            Kind::IdCooling => Ok(true),
            Kind::AsRock => {
                let due = self.last_realtime.is_none_or(|t| now - t >= Duration::from_secs(10));
                if !self.booted {
                    if !due {
                        return Ok(false);
                    }
                    self.last_realtime = Some(now);
                    self.booted = self.ask("conn", None)?.is_some_and(|r| boot_finished(&r));
                    if !self.booted {
                        return Ok(false);
                    }
                    self.last_realtime = None;
                }
                if self.last_realtime.is_none_or(|t| now - t >= Duration::from_secs(10)) {
                    self.last_realtime = Some(now);
                    self.ask("realtimeDisplay", Some(r#"{"enable":true}"#))?;
                }
                Ok(true)
            }
            Kind::Asus => {
                self.drain();
                let gap = self.last_frame.is_none_or(|t| now - t >= Duration::from_secs(3));
                self.last_frame = Some(now);
                if gap {
                    self.post("realtimeDisplay", Some(r#"{"enable":true}"#))?;
                    if let Some(b) = self.brightness {
                        self.post("brightness", Some(&format!(r#"{{"value":{b}}}"#)))?;
                    }
                }
                Ok(true)
            }
        }
    }
}

impl Panel for JpegHid {
    fn size(&self) -> (u32, u32) {
        (self.size, self.size)
    }

    fn max_fps(&self) -> f32 {
        self.fps
    }

    fn round(&self) -> bool {
        self.round
    }

    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        if !self.before_frame()? {
            return Ok(());
        }
        // Chunk counts are a single byte on ASUS: at most 255 x 1000 bytes.
        let jpeg = super::jpeg_max(frame, 85, 250_000)?;
        for r in frame_reports(self.kind, &jpeg, stamp()) {
            self.dev.write(&r).map_err(|e| format!("frame: {e}"))?;
        }
        Ok(())
    }

    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        if self.kind == Kind::Asus {
            self.brightness = Some(pct.min(100));
            self.post("brightness", Some(&format!(r#"{{"value":{}}}"#, pct.min(100))))?;
        }
        Ok(())
    }

    fn release(&mut self) {
        match self.kind {
            Kind::IdCooling => {
                let _ = self.send(&crt(b"CLE", &[0x00, 0x00, 0x44, 0x43]));
                let _ = self.send(&crt(b"HAN", &[]));
            }
            Kind::AsRock => {
                let _ = self.post("realtimeDisplay", Some(r#"{"enable":false}"#));
                let _ = self.post("disconn", None);
            }
            Kind::Asus => {
                let _ = self.post("realtimeDisplay", Some(r#"{"enable":false}"#));
            }
        }
    }
}

/// ID-Cooling command report: 00 "CRT" 00 00 <command> <args>.
fn crt(cmd: &[u8; 3], args: &[u8]) -> Vec<u8> {
    let mut v = vec![0x00, b'C', b'R', b'T', 0x00, 0x00];
    v.extend_from_slice(cmd);
    v.extend_from_slice(args);
    v
}

fn stamp() -> u8 {
    (SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) % 60) as u8
}

/// The output reports that carry one JPEG.
fn frame_reports(kind: Kind, jpeg: &[u8], stamp: u8) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    match kind {
        Kind::IdCooling => {
            let mut first = vec![0u8; REPORT];
            first[1..4].copy_from_slice(b"CRT");
            first[6..9].copy_from_slice(b"DRA");
            let framed = jpeg.len() + 32;
            first[11] = (framed >> 8) as u8;
            first[12] = framed as u8;
            first[13] = 0xB1;
            let take = jpeg.len().min(REPORT - 33);
            first[33..33 + take].copy_from_slice(&jpeg[..take]);
            out.push(first);
            for c in jpeg[take..].chunks(REPORT - 1) {
                let mut r = vec![0u8; REPORT];
                r[1..1 + c.len()].copy_from_slice(c);
                out.push(r);
            }
        }
        Kind::AsRock | Kind::Asus => {
            let chunks: Vec<&[u8]> = jpeg.chunks(1000).collect();
            for (i, c) in chunks.iter().enumerate() {
                let mut r = vec![0u8; REPORT];
                let framed = 21 + c.len();
                r[1] = 0x5C;
                r[2] = (framed >> 8) as u8;
                r[3] = framed as u8;
                r[4] = if kind == Kind::Asus { stamp } else { 0 };
                r[6] = chunks.len() as u8;
                r[8] = i as u8;
                r[9] = 0x01;
                r[25..25 + c.len()].copy_from_slice(c);
                out.push(r);
            }
        }
    }
    out
}

fn message(command: &str, seq: u32, json: Option<&str>) -> String {
    let date = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let mut s = format!("POST {command} 1\r\nSeqNumber={seq}\r\nDate={date}\r\n");
    if let Some(j) = json {
        s += &format!("ContentType=json\r\nContentLength={}\r\n", j.len());
    }
    s += "\r\n";
    if let Some(j) = json {
        s += j;
    }
    s
}

/// 00 5A <len hi> <len lo> <payload> <sum> 5A, escaped between the marker
/// and the closing byte. The length counts marker to closing byte.
fn encode(payload: &[u8]) -> Vec<u8> {
    let len = payload.len() + 5;
    let mut body = vec![(len >> 8) as u8, len as u8];
    body.extend_from_slice(payload);
    let sum = body.iter().fold(0u32, |a, b| a + *b as u32);
    body.push(sum as u8);
    let mut out = vec![0x00, 0x5A];
    for b in body {
        match b {
            0x5A => out.extend_from_slice(&[0x5B, 0x01]),
            0x5B => out.extend_from_slice(&[0x5B, 0x02]),
            _ => out.push(b),
        }
    }
    out.push(0x5A);
    out
}

/// The text of an answer (length and checksum dropped).
fn decode(reply: &[u8]) -> Vec<u8> {
    if reply.len() < 6 {
        return Vec::new();
    }
    let raw: Vec<u8> = reply[2..].iter().copied().take_while(|b| *b != 0x5A).collect();
    let mut un = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == 0x5B && i + 1 < raw.len() {
            un.push(if raw[i + 1] == 0x01 { 0x5A } else { 0x5B });
            i += 2;
        } else {
            un.push(raw[i]);
            i += 1;
        }
    }
    if un.len() <= 3 {
        return Vec::new();
    }
    un[2..un.len() - 1].to_vec()
}

fn status(text: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(text);
    t.lines().next()?.split_whitespace().nth(1).map(str::to_string)
}

fn boot_finished(text: &[u8]) -> bool {
    let t = String::from_utf8_lossy(text);
    let Some(i) = t.find("\"bootFinish\"") else { return false };
    let rest = &t[i + 12..];
    rest.trim_start_matches([':', ' ']).starts_with('1')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_frames_round_trip() {
        let text = "HTTP/1.1 200 OK\r\n\r\n{\"bootFinish\": 1, \"x\":\"Z[\"}".replace('Z', "\u{5A}");
        let framed = encode(text.as_bytes());
        assert_eq!(&framed[..2], &[0x00, 0x5A]);
        assert_eq!(*framed.last().unwrap(), 0x5A);
        // No marker inside the body.
        assert!(!framed[2..framed.len() - 1].contains(&0x5A));
        let back = decode(&framed);
        assert_eq!(back, text.as_bytes());
        assert_eq!(status(&back).as_deref(), Some("200"));
        assert!(boot_finished(&back));
    }

    #[test]
    fn length_and_checksum() {
        let f = encode(b"A");
        // len = 1 + 5 = 6; sum = 0 + 6 + 0x41 = 0x47
        assert_eq!(f, vec![0x00, 0x5A, 0x00, 0x06, 0x41, 0x47, 0x5A]);
    }

    #[test]
    fn asus_frames_carry_count_index_and_stamp() {
        let jpeg = vec![7u8; 2500];
        let r = frame_reports(Kind::Asus, &jpeg, 42);
        assert_eq!(r.len(), 3);
        assert_eq!(&r[2][..10], &[0x00, 0x5C, 0x02, 0x09, 42, 0, 3, 0, 2, 1]); // 21 + 500
        assert!(r.iter().all(|x| x.len() == REPORT));
        let a = frame_reports(Kind::AsRock, &jpeg, 42);
        assert_eq!(a[0][4], 0);
    }

    #[test]
    fn id_cooling_header() {
        let jpeg = vec![1u8; 1500];
        let r = frame_reports(Kind::IdCooling, &jpeg, 0);
        assert_eq!(r.len(), 2);
        assert_eq!(&r[0][..14], &[0, b'C', b'R', b'T', 0, 0, b'D', b'R', b'A', 0, 0, 0x05, 0xFC, 0xB1]);
        assert_eq!(r[0][33], 1);
        assert_eq!(r[1][1 + 1500 - 992 - 1], 1);
        assert_eq!(r[1][1 + 1500 - 992], 0);
    }
}
