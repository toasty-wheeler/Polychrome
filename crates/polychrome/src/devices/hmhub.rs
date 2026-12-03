//! "HM Hub Pro" screen USB hub (USB C019:0401, a CDC serial port at 115200).
//!
//! Ported from HubScreen (HubLink.cs / ImageCodec.cs / HubConfig.cs). Every
//! message in both directions is a 256-byte frame:
//! `[cmd][251-byte payload][CRC-32 LE of bytes 0..252]`.
//! - 1 info: hw id u32, firmware u32, flash size u32
//! - 3 config: the 24-byte settings block (chunked, trailing CRC-32)
//! - 8 album flash: sub 1 start (len), hub pulls chunks (sub 2), status (sub 1)
//! - 9 power: volts, upper-C, lower-C, A-port, u16 each in milli-units
//! - 10 log text
//!
//! Firmware update (cmd 2) is deliberately not implemented.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const VID: u16 = 0xC019;
pub const PID: u16 = 0x0401;
pub const W: usize = 320;
pub const H: usize = 170;
pub const FRAME_BYTES: usize = W * H * 2;
pub const TABLE_SIZE: usize = 8192;
const ENTRY_SIZE: usize = 28;
pub const MAX_ENTRIES: usize = 292;
const MAGIC: u32 = 0xC019_0001;

const FRAME: usize = 256;
const PAYLOAD: usize = FRAME - 5;
const CHUNK: usize = 240;

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    c ^ 0xFFFF_FFFF
}

#[derive(Clone, Copy, Debug)]
pub struct Info {
    #[allow(dead_code)]
    pub hw_id: u32,
    pub firmware: u32,
    pub flash_size: u32,
}

impl Info {
    pub fn fw_text(&self) -> String {
        let f = self.firmware;
        format!("{}.{}.{}", (f >> 16) & 0xFF, (f >> 8) & 0xFF, f & 0xFF)
    }
    /// Full-screen frames the album flash holds.
    pub fn max_frames(&self) -> usize {
        (self.flash_size as usize).saturating_sub(TABLE_SIZE) / FRAME_BYTES
    }
}

/// One power sample: bus voltage and the current on each downstream port.
#[derive(Clone, Copy, Debug)]
pub struct Power {
    pub volts: f32,
    pub upper_c: f32,
    pub lower_c: f32,
    pub a_port: f32,
}

impl Power {
    pub fn total(&self) -> f32 {
        self.upper_c + self.lower_c + self.a_port
    }
}

/// The hub's 24-byte settings block (layout from the hmlab.tech web driver).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config(pub [u8; 24]);

impl Config {
    /// 0 Power, 1 Album, 2 sRGB.
    pub fn start_page(&self) -> u8 {
        self.0[2]
    }
    /// 0 = 0°, 1 = 180°, 2 = 90°, 3 = 270°.
    pub fn orientation(&self) -> u8 {
        self.0[3]
    }
    /// 1..=30.
    pub fn brightness(&self) -> u8 {
        self.0[4]
    }
    pub fn slide_random(&self) -> bool {
        self.0[19] != 0
    }
    /// Seconds, 1..=200.
    pub fn slide_interval(&self) -> u8 {
        self.0[22]
    }
    pub fn set_start_page(&mut self, v: u8) {
        self.0[2] = v.min(2);
    }
    pub fn set_orientation(&mut self, v: u8) {
        self.0[3] = v.min(3);
    }
    pub fn set_brightness(&mut self, v: u8) {
        self.0[4] = v.clamp(1, 30);
    }
    pub fn set_slide_random(&mut self, v: bool) {
        self.0[19] = v as u8;
    }
    pub fn set_slide_interval(&mut self, v: u8) {
        self.0[22] = v.clamp(1, 200);
    }
}

/// What the link reports to its owner (from the reader thread).
pub enum Event {
    Info(Info),
    Config(Config),
    Power(Power),
    /// (stage, percent): "erase" or "write".
    Progress(&'static str, f32),
    UploadDone,
    Log(String),
    Disconnected,
}

/// Find the hub's COM port from the USB enumeration in the registry.
pub fn find_port() -> Option<String> {
    let ports = super::comport::present();
    let usb = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Enum\USB")
        .ok()?;
    let prefix = format!("VID_{VID:04X}&PID_{PID:04X}");
    for dev in usb.enum_keys().flatten() {
        if !dev.to_ascii_uppercase().starts_with(&prefix) {
            continue;
        }
        let Ok(d) = usb.open_subkey(&dev) else {
            continue;
        };
        for inst in d.enum_keys().flatten() {
            if let Ok(p) = d.open_subkey(format!(r"{inst}\Device Parameters")) {
                if let Ok(name) = p.get_value::<String, _>("PortName") {
                    if ports.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                        return Some(name);
                    }
                }
            }
        }
    }
    None
}

fn frame(cmd: u8, payload: &[u8]) -> [u8; FRAME] {
    let mut f = [0u8; FRAME];
    f[0] = cmd;
    let n = payload.len().min(PAYLOAD);
    f[1..1 + n].copy_from_slice(&payload[..n]);
    let crc = crc32(&f[..FRAME - 4]);
    f[FRAME - 4..].copy_from_slice(&crc.to_le_bytes());
    f
}

struct Shared {
    upload: Option<Vec<u8>>,
}

/// Windows serialises synchronous I/O on a port, so one thread owns it: it
/// writes queued frames between short reads. Dropping the link closes it.
pub struct Link {
    out: Sender<[u8; FRAME]>,
    shared: Arc<Mutex<Shared>>,
}

impl Link {
    /// Open the port and start the reader thread, which sends [`Event`]s.
    pub fn open(name: &str, events: Sender<Event>) -> Result<Link, String> {
        let port = super::comport::Com::open(name, 115_200, 20).map_err(|e| {
            if e.raw_os_error() == Some(5) {
                format!("{name} is in use by another program (HubScreen or the hmlab.tech page?)")
            } else {
                format!("{name}: {e}")
            }
        })?;
        let (out, out_rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared { upload: None }));
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("hmhub reader".into())
            .spawn(move || io_loop(port, out_rx, sh, events))
            .map_err(|e| e.to_string())?;
        let mut l = Link { out, shared };
        std::thread::sleep(Duration::from_millis(100));
        l.send(1, &[])?; // info
        l.send(3, &[1])?; // config
        Ok(l)
    }

    fn send(&mut self, cmd: u8, payload: &[u8]) -> Result<(), String> {
        self.out
            .send(frame(cmd, payload))
            .map_err(|_| "the hub disconnected".to_string())
    }

    /// Write the 24-byte settings block.
    pub fn send_config(&mut self, cfg: &Config) -> Result<(), String> {
        let mut data = cfg.0.to_vec();
        data.extend_from_slice(&crc32(&cfg.0).to_le_bytes());
        let total = data.len().div_ceil(CHUNK);
        for (i, chunk) in data.chunks(CHUNK).enumerate() {
            let n = chunk.len();
            let mut p = vec![
                2,
                total as u8,
                (total >> 8) as u8,
                i as u8,
                (i >> 8) as u8,
                n as u8,
                (n >> 8) as u8,
            ];
            p.extend_from_slice(chunk);
            self.send(3, &p)?;
        }
        Ok(())
    }

    /// Start writing an album (see [`build_album`]); the hub erases, then
    /// pulls the data. Progress and completion arrive as events.
    pub fn start_upload(&mut self, flash: Vec<u8>) -> Result<(), String> {
        let len = flash.len() as u32;
        {
            let mut s = self.shared.lock().unwrap();
            if s.upload.is_some() {
                return Err("an upload is already running".into());
            }
            s.upload = Some(flash);
        }
        let mut p = vec![1];
        p.extend_from_slice(&len.to_le_bytes());
        self.send(8, &p)
    }
}

fn io_loop(
    mut port: super::comport::Com,
    out: std::sync::mpsc::Receiver<[u8; FRAME]>,
    shared: Arc<Mutex<Shared>>,
    events: Sender<Event>,
) {
    let mut acc: Vec<u8> = Vec::with_capacity(4096);
    let mut buf = [0u8; 4096];
    let mut cfg: Vec<u8> = Vec::new();
    let mut warned = false;
    'io: loop {
        loop {
            match out.try_recv() {
                Ok(f) => {
                    if let Err(e) = port.write_all(&f) {
                        let _ = events.send(Event::Log(format!("hub write failed: {e}")));
                        break 'io;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // The link was dropped: close the port.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
        match port.read(&mut buf) {
            Ok(0) => continue,
            Ok(n) => acc.extend_from_slice(&buf[..n]),
            Err(e) => {
                let _ = events.send(Event::Log(format!("hub read failed: {e}")));
                break;
            }
        }
        while acc.len() >= FRAME {
            let crc = u32::from_le_bytes(acc[FRAME - 4..FRAME].try_into().unwrap());
            if crc != crc32(&acc[..FRAME - 4]) {
                if !warned {
                    let _ = events.send(Event::Log("hub frame CRC mismatch, resyncing".into()));
                    warned = true;
                }
                acc.remove(0);
                continue;
            }
            let t: Vec<u8> = acc.drain(..FRAME).collect();
            let u16_at = |i: usize| t[i] as u16 | (t[i + 1] as u16) << 8;
            let u32_at = |i: usize| u32::from_le_bytes(t[i..i + 4].try_into().unwrap());
            let ev = match t[0] {
                1 => Some(Event::Info(Info {
                    hw_id: u32_at(1),
                    firmware: u32_at(5),
                    flash_size: u32_at(9),
                })),
                3 if t[1] == 2 => {
                    let (total, index, len) = (t[2] as usize, t[3] as usize, u16_at(4) as usize);
                    if index == 0 {
                        cfg.clear();
                    }
                    if len <= PAYLOAD - 5 && cfg.len() + len < 2000 {
                        cfg.extend_from_slice(&t[6..6 + len]);
                    }
                    if index + 1 == total && cfg.len() >= 28 {
                        let body = &cfg[..cfg.len() - 4];
                        let crc = u32::from_le_bytes(cfg[cfg.len() - 4..].try_into().unwrap());
                        let ev = if crc == crc32(body) && body.len() >= 24 {
                            Some(Event::Config(Config(body[..24].try_into().unwrap())))
                        } else {
                            Some(Event::Log("hub config CRC mismatch".into()))
                        };
                        cfg.clear();
                        ev
                    } else {
                        None
                    }
                }
                8 => match t[1] {
                    1 if t[2] == 2 => Some(Event::Progress("erase", t[3] as f32)),
                    1 if t[2] == 4 => {
                        let mut s = shared.lock().unwrap();
                        s.upload.take().map(|_| Event::UploadDone)
                    }
                    1 => Some(Event::Log(format!("hub flash status {} {}", t[2], t[3]))),
                    2 => {
                        // The hub asks for a chunk: offset u32, length u16.
                        let (off, want) = (u32_at(2) as usize, u16_at(6) as usize);
                        let mut s = shared.lock().unwrap();
                        match s.upload.as_ref() {
                            None => Some(Event::Log(
                                "hub asked for data but no upload is pending".into(),
                            )),
                            Some(data) => {
                                let len = want.min(data.len().saturating_sub(off)).min(PAYLOAD - 7);
                                let mut p = vec![2];
                                p.extend_from_slice(&(off as u32).to_le_bytes());
                                p.extend_from_slice(&(len as u16).to_le_bytes());
                                p.extend_from_slice(&data[off..off + len]);
                                let _ = port.write_all(&frame(8, &p));
                                let pct = 100.0 * (off + len) as f32 / data.len() as f32;
                                if off + len >= data.len() {
                                    s.upload = None;
                                    let _ = events.send(Event::Progress("write", 100.0));
                                    Some(Event::UploadDone)
                                } else {
                                    Some(Event::Progress("write", pct))
                                }
                            }
                        }
                    }
                    _ => None,
                },
                9 => Some(Event::Power(Power {
                    volts: u16_at(1) as f32 / 1000.0,
                    upper_c: u16_at(3) as f32 / 1000.0,
                    lower_c: u16_at(5) as f32 / 1000.0,
                    a_port: u16_at(7) as f32 / 1000.0,
                })),
                10 => {
                    let n = (t[1] as usize).min(PAYLOAD - 1);
                    let s = String::from_utf8_lossy(&t[2..2 + n]);
                    Some(Event::Log(format!(
                        "hub: {}",
                        s.trim_end_matches(['\0', '\r', '\n'])
                    )))
                }
                _ => None,
            };
            if let Some(ev) = ev {
                if events.send(ev).is_err() {
                    return;
                }
            }
        }
    }
    shared.lock().unwrap().upload = None;
    let _ = events.send(Event::Disconnected);
}

/// One album entry: frames of RGBA at 320×170 and the delay between them.
pub struct Entry<'a> {
    pub frames: &'a [Vec<u8>],
    pub delay_ms: u16,
}

/// The album flash image: a table of 28-byte entries, then RGB565
/// big-endian pixels from offset 8192.
pub fn build_album(entries: &[Entry], flash_size: u32) -> Result<Vec<u8>, String> {
    if entries.len() > MAX_ENTRIES {
        return Err(format!("at most {MAX_ENTRIES} album entries"));
    }
    let frames: usize = entries.iter().map(|e| e.frames.len()).sum();
    let needed = TABLE_SIZE + frames * FRAME_BYTES;
    if needed > flash_size as usize {
        return Err(format!(
            "the album needs {} KB but the hub has {} KB",
            needed / 1024,
            flash_size / 1024
        ));
    }
    let mut buf = vec![0u8; needed];
    let mut at = TABLE_SIZE;
    for (i, e) in entries.iter().enumerate() {
        let start = at;
        for f in e.frames {
            for (px, o) in f
                .chunks_exact(4)
                .zip(buf[at..at + FRAME_BYTES].chunks_exact_mut(2))
            {
                let v = ((px[0] as u16 & 0xF8) << 8)
                    | ((px[1] as u16 & 0xFC) << 3)
                    | (px[2] as u16 >> 3);
                o[0] = (v >> 8) as u8;
                o[1] = v as u8;
            }
            at += FRAME_BYTES;
        }
        let size = at - start;
        let crc = crc32(&buf[start..at]);
        let p = i * ENTRY_SIZE;
        let ent = &mut buf[p..p + ENTRY_SIZE];
        ent[0..4].copy_from_slice(&MAGIC.to_le_bytes());
        ent[4..6].copy_from_slice(&(W as u16).to_le_bytes());
        ent[6..8].copy_from_slice(&(H as u16).to_le_bytes());
        ent[8..10].copy_from_slice(&(e.frames.len() as u16).to_le_bytes());
        let delay = if e.frames.len() > 1 { e.delay_ms } else { 0 };
        ent[10..12].copy_from_slice(&delay.to_le_bytes());
        ent[12..16].copy_from_slice(&(start as u32).to_le_bytes());
        ent[16..20].copy_from_slice(&(size as u32).to_le_bytes());
        ent[20..24].copy_from_slice(&crc.to_le_bytes());
        let ecrc = crc32(&ent[..24]);
        ent[24..28].copy_from_slice(&ecrc.to_le_bytes());
    }
    Ok(buf)
}

/// `--hub-probe <out>`: open the hub, read info, settings and a few power
/// readings for 4 s (read-only), and write what came back to a file.
pub fn probe_cli(out: Option<&str>) -> i32 {
    let mut lines = Vec::new();
    let code = match find_port() {
        None => {
            lines.push("no hub found".to_string());
            1
        }
        Some(p) => {
            lines.push(format!("port {p}"));
            let (tx, rx) = std::sync::mpsc::channel();
            match Link::open(&p, tx) {
                Err(e) => {
                    lines.push(e);
                    2
                }
                Ok(_link) => {
                    let end = Instant::now() + Duration::from_secs(4);
                    let mut powers = 0;
                    while let Some(left) = end.checked_duration_since(Instant::now()) {
                        match rx.recv_timeout(left) {
                            Ok(Event::Info(i)) => lines.push(format!(
                                "info: {i:?} fw {} max frames {}",
                                i.fw_text(),
                                i.max_frames()
                            )),
                            Ok(Event::Config(c)) => lines.push(format!("config: {:?}", c.0)),
                            Ok(Event::Power(pw)) => {
                                powers += 1;
                                if powers <= 5 {
                                    lines.push(format!("power: {pw:?}"));
                                }
                            }
                            Ok(Event::Log(l)) => lines.push(l),
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                    lines.push(format!("{powers} power readings in 4 s"));
                    0
                }
            }
        }
    };
    let text = lines.join(
        "
",
    );
    match out {
        Some(p) => {
            let _ = std::fs::write(p, &text);
        }
        None => println!("{text}"),
    }
    code
}

/// A fake hub for demo mode: info, config and wobbling power readings.
pub fn demo_events(events: Sender<Event>) {
    std::thread::spawn(move || {
        let _ = events.send(Event::Info(Info {
            hw_id: 1,
            firmware: 0x010307,
            flash_size: 16 << 20,
        }));
        let mut c = [0u8; 24];
        c[2] = 1;
        c[4] = 30;
        c[19] = 1;
        c[22] = 3;
        let _ = events.send(Event::Config(Config(c)));
        let t0 = Instant::now();
        loop {
            let t = t0.elapsed().as_secs_f32();
            let p = Power {
                volts: 5.08
                    - 0.06 * (t * 0.7).sin().abs()
                    - if (t as u32 / 7) % 3 == 0 { 0.12 } else { 0.0 },
                upper_c: 0.45 + 0.25 * (t * 0.3).sin().max(0.0),
                lower_c: 0.12 + 0.05 * (t * 1.3).cos().abs(),
                a_port: if (t as u32 / 7) % 3 == 0 { 0.9 } else { 0.05 },
            };
            if events.send(Event::Power(p)).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_standard() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn album_table_entry() {
        let f = vec![vec![255u8, 0, 0, 255].repeat(W * H)];
        let a = build_album(
            &[Entry {
                frames: &f,
                delay_ms: 100,
            }],
            16 << 20,
        )
        .unwrap();
        assert_eq!(a.len(), TABLE_SIZE + FRAME_BYTES);
        assert_eq!(u32::from_le_bytes(a[0..4].try_into().unwrap()), MAGIC);
        assert_eq!(
            u32::from_le_bytes(a[12..16].try_into().unwrap()),
            TABLE_SIZE as u32
        );
        assert_eq!(&a[TABLE_SIZE..TABLE_SIZE + 2], &[0xF8, 0x00]); // red, big-endian
        assert_eq!(&a[10..12], &[0, 0]); // stills carry no delay
    }
}
