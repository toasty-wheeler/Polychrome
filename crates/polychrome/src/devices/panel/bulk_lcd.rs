//! Screens that take frames on bulk USB endpoints (WinUSB), with the
//! protocols as Nexus (github.com/hello-nexus/nexus) documents them; no code
//! taken. None of these has been tried on real hardware, so they start off.
//!
//! - ASUS ROG Ryujin III (0B05:1AA2): 320 x 240 raw pixels, blue byte first,
//!   in 4096-byte transfers on endpoint 0x01; a 65-byte HID report
//!   (EC 7F 03 00 84 03) commits each frame. Live mode starts with EC D0
//!   (reset) and EC 51 20 (live source), 100 ms apart. Without a frame about
//!   every 100 ms it falls back to its own screen.
//! - Thermalright Trofeo Vision 9.16" (0416:5408): 1920 x 462 JPEG cut into
//!   512-byte packets (16-byte header 01 FF, JPEG length u32, payload length
//!   u16, 01, packet count u16, index u16, then 496 bytes), eight packets per
//!   transfer on 0x09 (the last transfer padded to four packets when four or
//!   fewer remain). The screen answers on 0x81 (03 FF … 01). A query
//!   (02 FF, byte 8 = 1, 2048 bytes) gets its size at bytes 24 and 28.
//! - ZMatrices (VID 38C1; Aftershock Glacier Matrix 0026, MAX E87 0032): a
//!   43-byte "picture mode" command AA 2E 05 01 (16-bit sum at 41) on 0x04,
//!   then per picture three transfers on 0x02: a 16-byte "Start" (type 1 at
//!   5, JPEG length u32 at 6, its 16-bit byte sum at 10, packet count at 12),
//!   "Trans" packets (index u16 from 1, 505 bytes each, the last one short)
//!   and "DCLdfinish". The firmware drops every seventh picture, counting
//!   from the first, so that one is sent twice. Brightness: AA 2E 04 00 pct 00.
//! - ASUS ROG Crosshair X870E Glacial LCD (0B05:1D93): 720 x 1280. It keeps
//!   pictures in two slots and shows one; uploading one takes about a minute
//!   (HID reports EC … for the steps, 4096-byte zero-padded chunks on bulk
//!   0x02 about 2.1 s apart). Polychrome stores still pictures on it.
//! - DeepCool Mystique (3633:0009): a number display. 48-byte frames
//!   AA 2E cmd payload…, "HIDC" at 42, 16-bit sum at 46, on 0x02 (answers on
//!   0x82): poll (10), then sensors (01) about once a second.

use super::usb::BulkLink;
use super::{jpeg_max, open_hid_accepting, Candidate, Panel, Readout, ReadoutOpts, ScanCtx};
use crate::sensors::PcStats;
use image::RgbaImage;
use std::sync::Arc;
use std::time::{Duration, Instant};

const UNTESTED: &str = "Untested: built from published protocol notes. Close the maker's app first.";
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

const ASUS: u16 = 0x0B05;
const RYUJIN: u16 = 0x1AA2;
const GLACIAL: u16 = 0x1D93;
const TROFEO_VID: u16 = 0x0416;
const TROFEO: u16 = 0x5408;
const ZM_VID: u16 = 0x38C1;
const DEEPCOOL: u16 = 0x3633;
const MYSTIQUE: u16 = 0x0009;

const ZM_MODELS: [(u16, &str, u32, u32, f32); 2] = [
    (0x0026, "Aftershock Glacier Matrix LCD", 1120, 540, 44.0),
    (0x0032, "ZMatrices MAX E87", 1280, 440, 60.0),
];

/// Every picture screen here, for the virtual screen list: (name, w, h).
pub fn models() -> Vec<(String, u32, u32)> {
    let mut v = vec![
        ("ASUS ROG Ryujin III".to_string(), 320, 240),
        ("Thermalright Trofeo Vision 9.16\"".to_string(), 1920, 462),
        ("ASUS ROG Crosshair X870E Glacial LCD".to_string(), 720, 1280),
    ];
    v.extend(ZM_MODELS.iter().map(|m| (m.1.to_string(), m.2, m.3)));
    v
}

pub const MYSTIQUE_NAME: &str = "DeepCool Mystique";
pub const MYSTIQUE_READOUTS: &[Readout] = &[Readout::Cpu, Readout::CpuFan];

fn hid_paths(ctx: &ScanCtx, vid: u16, pid: u16) -> Vec<std::ffi::CString> {
    let mut v: Vec<_> = ctx.hid(vid, &[pid]).map(|d| d.path().to_owned()).collect();
    v.sort();
    v.dedup();
    v
}

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    let cand = |key: String, name: &str, open: super::Opener| Candidate {
        key,
        name: name.into(),
        note: UNTESTED,
        default_on: false,
        open,
    };
    for d in ctx.usb(ASUS, &[RYUJIN]) {
        let info = d.clone();
        let paths = hid_paths(ctx, ASUS, RYUJIN);
        let id = d.serial_number().unwrap_or("0").to_string();
        out.push(cand(
            format!("panel:ryujin3:{id}"),
            "ASUS ROG Ryujin III screen",
            Arc::new(move || Ok(Box::new(Ryujin::open(&info, &paths)?) as Box<dyn Panel>)),
        ));
    }
    for d in ctx.usb(ASUS, &[GLACIAL]) {
        let info = d.clone();
        let paths = hid_paths(ctx, ASUS, GLACIAL);
        let id = d.serial_number().unwrap_or("0").to_string();
        out.push(cand(
            format!("panel:glacial:{id}"),
            "ASUS ROG Crosshair X870E Glacial LCD",
            Arc::new(move || Ok(Box::new(Glacial::open(&info, &paths)?) as Box<dyn Panel>)),
        ));
    }
    for d in ctx.usb(TROFEO_VID, &[TROFEO]) {
        let info = d.clone();
        let id = d.serial_number().unwrap_or("0").to_string();
        out.push(cand(
            format!("panel:trofeo:{id}"),
            "Thermalright Trofeo Vision 9.16\"",
            Arc::new(move || Ok(Box::new(Trofeo::open(&info)?) as Box<dyn Panel>)),
        ));
    }
    for m in ZM_MODELS {
        for d in ctx.usb(ZM_VID, &[m.0]) {
            let info = d.clone();
            let id = d.serial_number().unwrap_or("0").to_string();
            out.push(cand(
                format!("panel:zmatrices-{:04x}:{id}", m.0),
                m.1,
                Arc::new(move || Ok(Box::new(ZMatrices::open(&info, m.2, m.3, m.4)?) as Box<dyn Panel>)),
            ));
        }
    }
    for d in ctx.usb(DEEPCOOL, &[MYSTIQUE]) {
        let info = d.clone();
        let id = d.serial_number().unwrap_or("0").to_string();
        out.push(cand(
            format!("panel:mystique:{id}"),
            MYSTIQUE_NAME,
            Arc::new(move || Ok(Box::new(Mystique::open(&info)?) as Box<dyn Panel>)),
        ));
    }
    out
}

fn report65(bytes: &[u8]) -> [u8; 65] {
    let mut r = [0u8; 65];
    r[..bytes.len()].copy_from_slice(bytes);
    r
}

// ---------------------------------------------------------------------------
// ASUS ROG Ryujin III

const RYUJIN_W: u32 = 320;
const RYUJIN_H: u32 = 240;

struct Ryujin {
    link: BulkLink,
    hid: hidapi::HidDevice,
    last: Vec<u8>,
}

impl Ryujin {
    fn open(info: &nusb::DeviceInfo, paths: &[std::ffi::CString]) -> Result<Ryujin, String> {
        let hid = open_hid_accepting(paths, |d| d.write(&report65(&[0xEC, 0xD0])).is_ok())?;
        let link = BulkLink::open(info, None, Some(0x01))?;
        std::thread::sleep(Duration::from_millis(100));
        for r in [&[0xEC, 0x51, 0x20][..], &ryujin_commit()[..]] {
            hid.write(&report65(r)).map_err(|e| format!("start: {e}"))?;
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(Ryujin { link, hid, last: Vec::new() })
    }

    fn push(&mut self) -> Result<(), String> {
        self.link.write_chunked(&self.last, 4096, WRITE_TIMEOUT, false)?;
        self.hid.write(&report65(&ryujin_commit())).map_err(|e| format!("commit: {e}"))?;
        Ok(())
    }
}

fn ryujin_commit() -> [u8; 6] {
    [0xEC, 0x7F, 0x03, 0x00, 0x84, 0x03]
}

/// Blue, green, red per pixel.
fn bgr(frame: &RgbaImage) -> Vec<u8> {
    frame.pixels().flat_map(|p| [p[2], p[1], p[0]]).collect()
}

impl Panel for Ryujin {
    fn size(&self) -> (u32, u32) {
        (RYUJIN_W, RYUJIN_H)
    }
    fn max_fps(&self) -> f32 {
        20.0
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        self.last = bgr(frame);
        self.push()
    }
    fn resend_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(100))
    }
    fn resend(&mut self) -> Result<(), String> {
        if self.last.is_empty() { Ok(()) } else { self.push() }
    }
}

// ---------------------------------------------------------------------------
// Thermalright Trofeo Vision 9.16"

const TROFEO_W: u32 = 1920;
const TROFEO_H: u32 = 462;
const TR_PACKET: usize = 512;
const TR_HEADER: usize = 16;
const TR_PAYLOAD: usize = TR_PACKET - TR_HEADER;

struct Trofeo {
    link: BulkLink,
    last: Vec<Vec<u8>>,
}

impl Trofeo {
    fn open(info: &nusb::DeviceInfo) -> Result<Trofeo, String> {
        let mut link = BulkLink::open(info, None, Some(0x09))?;
        while link.read(4096, Duration::from_millis(5)).is_ok_and(|r| !r.is_empty()) {}
        let mut q = vec![0u8; TR_PACKET * 4];
        q[0] = 0x02;
        q[1] = 0xFF;
        q[8] = 0x01;
        link.write(&q, WRITE_TIMEOUT, false)?;
        let r = link.read(TR_PACKET, Duration::from_millis(1000))?;
        if trofeo_size(&r).is_none() {
            return Err("the screen did not answer its size query".into());
        }
        Ok(Trofeo { link, last: Vec::new() })
    }
}

/// The size in a query answer (03 FF, width at 24, height at 28).
fn trofeo_size(r: &[u8]) -> Option<(u32, u32)> {
    if r.len() < 32 || r[0] != 0x03 || r[1] != 0xFF {
        return None;
    }
    let w = u32::from_le_bytes(r[24..28].try_into().unwrap());
    let h = u32::from_le_bytes(r[28..32].try_into().unwrap());
    (w != 0 && h != 0).then_some((w, h))
}

/// The transfers for one JPEG.
fn trofeo_writes(jpeg: &[u8]) -> Vec<Vec<u8>> {
    let count = jpeg.len().div_ceil(TR_PAYLOAD).max(1);
    let mut out = Vec::new();
    let mut first = 0;
    while first < count {
        let left = count - first;
        let n = left.min(8);
        let len = if left <= 4 { 4 } else { 8 } * TR_PACKET;
        let mut w = vec![0u8; len];
        for i in 0..n {
            let idx = first + i;
            let off = idx * TR_PAYLOAD;
            let pay = TR_PAYLOAD.min(jpeg.len().saturating_sub(off));
            let p = &mut w[i * TR_PACKET..(i + 1) * TR_PACKET];
            p[0] = 0x01;
            p[1] = 0xFF;
            p[2..6].copy_from_slice(&(jpeg.len() as u32).to_le_bytes());
            p[6..8].copy_from_slice(&(pay as u16).to_le_bytes());
            p[8] = 0x01;
            p[9..11].copy_from_slice(&(count as u16).to_le_bytes());
            p[11..13].copy_from_slice(&(idx as u16).to_le_bytes());
            p[TR_HEADER..TR_HEADER + pay].copy_from_slice(&jpeg[off..off + pay]);
        }
        out.push(w);
        first += n;
    }
    out
}

impl Panel for Trofeo {
    fn size(&self) -> (u32, u32) {
        (TROFEO_W, TROFEO_H)
    }
    fn max_fps(&self) -> f32 {
        30.0
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let j = jpeg_max(frame, 95, 1_000_000)?;
        self.last = trofeo_writes(&j);
        self.resend()
    }
    fn resend_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(200))
    }
    fn resend(&mut self) -> Result<(), String> {
        for w in &self.last {
            self.link.write(w, WRITE_TIMEOUT, false)?;
        }
        // The screen acknowledges each picture; a missing answer is not fatal.
        if !self.last.is_empty() {
            let _ = self.link.read(TR_PACKET, Duration::from_millis(500));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// ZMatrices

const ZM_CMD: u8 = 0x04;
const ZM_PIC: u8 = 0x02;
const ZM_TRANS: usize = 505;

struct ZMatrices {
    link: BulkLink,
    w: u32,
    h: u32,
    fps: f32,
    pictures: u32,
    last: Option<([u8; 16], Vec<u8>)>,
}

fn sum16(d: &[u8]) -> u16 {
    d.iter().fold(0u32, |s, b| s + *b as u32) as u16
}

fn zm_picture_mode() -> [u8; 43] {
    let mut c = [0u8; 43];
    c[..4].copy_from_slice(&[0xAA, 0x2E, 0x05, 0x01]);
    let s = sum16(&c[..41]);
    c[41..].copy_from_slice(&s.to_le_bytes());
    c
}

fn zm_start(jpeg: &[u8]) -> [u8; 16] {
    let mut s = [0u8; 16];
    s[..5].copy_from_slice(b"Start");
    s[5] = 1;
    s[6..10].copy_from_slice(&(jpeg.len() as u32).to_le_bytes());
    s[10..12].copy_from_slice(&sum16(jpeg).to_le_bytes());
    s[12..14].copy_from_slice(&(jpeg.len().div_ceil(ZM_TRANS).max(1) as u16).to_le_bytes());
    s
}

fn zm_trans(jpeg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(jpeg.len() + jpeg.len() / ZM_TRANS * 7 + 7);
    let chunks: Vec<&[u8]> = if jpeg.is_empty() { vec![&[][..]] } else { jpeg.chunks(ZM_TRANS).collect() };
    for (i, c) in chunks.iter().enumerate() {
        out.extend_from_slice(b"Trans");
        out.extend_from_slice(&((i + 1) as u16).to_le_bytes());
        out.extend_from_slice(c);
    }
    out
}

impl ZMatrices {
    fn open(info: &nusb::DeviceInfo, w: u32, h: u32, fps: f32) -> Result<ZMatrices, String> {
        let mut link = BulkLink::open(info, None, Some(ZM_PIC))?;
        link.write_to(ZM_CMD, &zm_picture_mode(), WRITE_TIMEOUT)?;
        Ok(ZMatrices { link, w, h, fps, pictures: 0, last: None })
    }

    fn picture(&mut self, start: &[u8], trans: &[u8]) -> Result<(), String> {
        self.pictures += 1;
        self.link.write(start, WRITE_TIMEOUT, false)?;
        self.link.write(trans, WRITE_TIMEOUT, false)?;
        self.link.write(b"DCLdfinish", WRITE_TIMEOUT, false)
    }
}

impl Panel for ZMatrices {
    fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    fn max_fps(&self) -> f32 {
        self.fps
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let j = jpeg_max(frame, 85, 1_000_000)?;
        self.last = Some((zm_start(&j), zm_trans(&j)));
        self.resend()
    }
    fn resend_every(&self) -> Option<Duration> {
        Some(Duration::from_secs(1))
    }
    fn resend(&mut self) -> Result<(), String> {
        let Some((start, trans)) = self.last.take() else { return Ok(()) };
        let r = self.send(&start, &trans);
        self.last = Some((start, trans));
        r
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        self.link.write_to(ZM_CMD, &[0xAA, 0x2E, 0x04, 0x00, pct.min(100), 0x00], WRITE_TIMEOUT)
    }
}

impl ZMatrices {
    fn send(&mut self, start: &[u8], trans: &[u8]) -> Result<(), String> {
        // The firmware drops pictures 1, 8, 15…: send a copy into that slot.
        if self.pictures % 7 == 0 {
            self.picture(start, trans)?;
        }
        let r = self.picture(start, trans);
        if r.is_err() {
            // Unknown count now: picture mode restarts it.
            self.pictures = 0;
            let _ = self.link.write_to(ZM_CMD, &zm_picture_mode(), WRITE_TIMEOUT);
        }
        r
    }
}

// ---------------------------------------------------------------------------
// ASUS ROG Crosshair X870E Glacial LCD

const GLACIAL_W: u32 = 720;
const GLACIAL_H: u32 = 1280;

struct Glacial {
    link: BulkLink,
    hid: hidapi::HidDevice,
    slot: u8,
}

/// The upload's HID steps before the chunks: (report bytes, wait before).
fn glacial_prelude(len: usize, slot: u8) -> [(Vec<u8>, u64); 5] {
    [
        (vec![0xEC, 0x71, 0x01, 0x01], 291),
        (vec![0xEC, 0xF1], 25),
        (vec![0xEC, 0x72, 0x01, 0x01, slot], 67),
        (vec![0xEC, 0x73, 0x01], 112),
        (vec![0xEC, 0x7F, 0x02, len as u8, (len >> 8) as u8, (len >> 16) as u8], 516),
    ]
}

impl Glacial {
    fn open(info: &nusb::DeviceInfo, paths: &[std::ffi::CString]) -> Result<Glacial, String> {
        let hid = open_hid_accepting(paths, |d| d.write(&report65(&[0xEC, 0x82])).is_ok())?;
        let link = BulkLink::open(info, None, Some(0x02))?;
        Ok(Glacial { link, hid, slot: 2 })
    }

    fn send(&self, r: &[u8]) -> Result<(), String> {
        self.hid.write(&report65(r)).map_err(|e| format!("screen: {e}"))?;
        // Answers aren't needed; keep the input queue from filling.
        let mut buf = [0u8; 65];
        while self.hid.read_timeout(&mut buf, 30).unwrap_or(0) > 0 {}
        Ok(())
    }

    fn state(&self) -> Option<[u8; 65]> {
        let mut buf = [0u8; 65];
        while self.hid.read_timeout(&mut buf, 5).unwrap_or(0) > 0 {}
        self.hid.write(&report65(&[0xEC, 0xDC])).ok()?;
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            let n = self.hid.read_timeout(&mut buf, 100).ok()?;
            // With or without the report id in front.
            let s = if n > 0 && buf[0] == 0xEC { &buf[..n] } else { continue };
            if s.len() >= 17 && s[1] == 0x5C && s[2] == 0 {
                let mut out = [0u8; 65];
                out[..s.len()].copy_from_slice(s);
                return Some(out);
            }
        }
        None
    }
}

impl Panel for Glacial {
    fn size(&self) -> (u32, u32) {
        (GLACIAL_W, GLACIAL_H)
    }
    fn max_fps(&self) -> f32 {
        0.02
    }
    fn streams(&self) -> bool {
        false
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        // Upload into the slot not on screen, then show it.
        let slot = if self.slot == 1 { 2 } else { 1 };
        let j = jpeg_max(frame, 65, 0xFF_FFFF)?;
        self.send(&[0xEC, 0xDC])?;
        for (r, wait) in glacial_prelude(j.len(), slot) {
            std::thread::sleep(Duration::from_millis(wait));
            self.send(&r)?;
        }
        std::thread::sleep(Duration::from_millis(502));
        for c in j.chunks(4096) {
            let t = Instant::now();
            let mut chunk = vec![0u8; 4096];
            chunk[..c.len()].copy_from_slice(c);
            self.link.write(&chunk, Duration::from_secs(5), false)?;
            let gap = Duration::from_millis(2100);
            if let Some(left) = gap.checked_sub(t.elapsed()) {
                std::thread::sleep(left);
            }
        }
        self.send(&[0xEC, 0x73, 0xFF])?;
        std::thread::sleep(Duration::from_millis(5898));
        let _ = self.state();
        self.send(&[0xEC, 0x51, 0x11, 0x01, slot])?;
        self.slot = slot;
        Ok(())
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        let mut r = self.state().ok_or("the screen did not report its settings")?;
        let p = pct.min(100);
        r[2] = 0x01;
        r[5] = p;
        r[9] = p;
        r[15] = p;
        self.send(&r)
    }
}

// ---------------------------------------------------------------------------
// DeepCool Mystique

const MY_OUT: u8 = 0x02;
const MY_IN: u8 = 0x82;

fn my_frame(cmd: u8, payload: &[u8]) -> [u8; 48] {
    let mut f = [0u8; 48];
    f[0] = 0xAA;
    f[1] = 0x2E;
    f[2] = cmd;
    f[3..3 + payload.len().min(39)].copy_from_slice(&payload[..payload.len().min(39)]);
    f[42..46].copy_from_slice(b"HIDC");
    let s = sum16(&f[..46]);
    f[46..].copy_from_slice(&s.to_le_bytes());
    f
}

/// The sensors frame: CPU temperature, usage, RAM use, clock, fan and pump
/// speeds (pump left at 0: Polychrome doesn't read it).
fn my_sensors(stats: &PcStats, ram_tenths: u16, fan: bool) -> [u8; 48] {
    let mut p = [0u8; 39];
    p[0] = stats.cpu_temp.unwrap_or(0.0).clamp(0.0, 255.0).round() as u8;
    p[3] = stats.cpu_usage.unwrap_or(0.0).clamp(0.0, 100.0).round() as u8;
    let ram = ram_tenths.min(1000);
    p[6] = (ram / 10) as u8;
    p[8] = (ram % 10) as u8;
    p[9] = 0x03;
    p[11] = 0x13;
    p[12] = 0x04;
    p[14] = 0x5F;
    p[15] = 0x0B;
    p[17] = 0x5F;
    let hundredths = (stats.cpu_clock.unwrap_or(0.0).max(0.0) / 10.0).round().min(9999.0) as u16;
    p[18] = (hundredths / 100) as u8;
    p[20] = (hundredths % 100) as u8;
    let rpm = if fan { stats.cpu_fan.unwrap_or(0.0).clamp(0.0, 16_777_215.0) as u32 } else { 0 };
    p[21..24].copy_from_slice(&rpm.to_le_bytes()[..3]);
    my_frame(0x01, &p)
}

fn ram_tenths() -> u16 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 && m.ullTotalPhys > 0 {
            return ((m.ullTotalPhys - m.ullAvailPhys) * 1000 / m.ullTotalPhys) as u16;
        }
    }
    0
}

struct Mystique {
    link: BulkLink,
    shown: Option<Readout>,
}

impl Mystique {
    fn open(info: &nusb::DeviceInfo) -> Result<Mystique, String> {
        let mut link = BulkLink::open(info, None, Some(MY_OUT))?;
        // Sync the clock, as the maker's app does on connect.
        #[cfg(windows)]
        let now = unsafe {
            let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
            st
        };
        #[cfg(windows)]
        {
            let y = now.wYear.to_le_bytes();
            let p = [y[0], y[1], now.wMonth as u8, now.wDay as u8, now.wHour as u8, now.wMinute as u8, now.wSecond as u8];
            link.write_to(MY_OUT, &my_frame(0x0A, &p), WRITE_TIMEOUT)?;
            let _ = link.read_from(MY_IN, 64, Duration::from_millis(500));
        }
        Ok(Mystique { link, shown: None })
    }

    fn exchange(&mut self, f: &[u8]) -> Result<(), String> {
        self.link.write_to(MY_OUT, f, WRITE_TIMEOUT)?;
        let _ = self.link.read_from(MY_IN, 64, Duration::from_millis(500));
        Ok(())
    }
}

impl Panel for Mystique {
    fn size(&self) -> (u32, u32) {
        (0, 0)
    }
    fn max_fps(&self) -> f32 {
        1.0
    }
    fn show(&mut self, _frame: &RgbaImage) -> Result<(), String> {
        Ok(())
    }
    fn readouts(&self) -> &'static [Readout] {
        MYSTIQUE_READOUTS
    }
    fn show_readout(&mut self, what: Readout, stats: &PcStats, _opts: ReadoutOpts) -> Result<(), String> {
        if self.shown != Some(what) {
            // Monitor mode, then the readout: clock (0) or fan (3).
            self.exchange(&my_frame(0x03, &[1]))?;
            let code = if what == Readout::CpuFan { 3 } else { 0 };
            self.exchange(&my_frame(0x04, &[code, 0, 0, 1]))?;
            self.shown = Some(what);
        }
        self.exchange(&my_frame(0x10, &[]))?;
        self.exchange(&my_sensors(stats, ram_tenths(), what == Readout::CpuFan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trofeo_packets() {
        let jpeg: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        let w = trofeo_writes(&jpeg);
        // 1000 bytes = 3 packets: one short write of 4 packets.
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].len(), 4 * 512);
        let p = &w[0][512..1024];
        assert_eq!(&p[..13], &[0x01, 0xFF, 0xE8, 0x03, 0, 0, 0xF0, 0x01, 0x01, 3, 0, 1, 0]);
        assert_eq!(p[16], (496 % 256) as u8);
        let last = &w[0][1024..1536];
        assert_eq!(u16::from_le_bytes([last[6], last[7]]), 1000 - 2 * 496);
        // 13 packets: 8 + a full write of 8 (five left) .
        let w = trofeo_writes(&vec![0; 496 * 13]);
        assert_eq!(w.iter().map(|w| w.len() / 512).collect::<Vec<_>>(), [8, 8]);
        let mut r = vec![0u8; 32];
        r[0] = 3;
        r[1] = 0xFF;
        r[24..28].copy_from_slice(&1920u32.to_le_bytes());
        r[28..32].copy_from_slice(&462u32.to_le_bytes());
        assert_eq!(trofeo_size(&r), Some((1920, 462)));
    }

    #[test]
    fn zmatrices_frames() {
        let m = zm_picture_mode();
        assert_eq!((m[41], m[42]), (0xDE, 0x00)); // AA + 2E + 05 + 01
        let jpeg = vec![1u8; 600];
        let s = zm_start(&jpeg);
        assert_eq!(&s[..6], b"Start\x01");
        assert_eq!(u32::from_le_bytes(s[6..10].try_into().unwrap()), 600);
        assert_eq!(u16::from_le_bytes([s[10], s[11]]), 600);
        assert_eq!(u16::from_le_bytes([s[12], s[13]]), 2);
        let t = zm_trans(&jpeg);
        assert_eq!(t.len(), 512 + 7 + 95);
        assert_eq!(&t[512..519], b"Trans\x02\x00");
    }

    #[test]
    fn glacial_prelude_announces_size() {
        let p = glacial_prelude(0x012345, 2);
        assert_eq!(p[2].0, [0xEC, 0x72, 0x01, 0x01, 2]);
        assert_eq!(p[4].0, [0xEC, 0x7F, 0x02, 0x45, 0x23, 0x01]);
        assert_eq!(p.iter().map(|x| x.1).sum::<u64>(), 1011);
    }

    #[test]
    fn mystique_frames() {
        let f = my_frame(0x10, &[]);
        assert_eq!(&f[..3], &[0xAA, 0x2E, 0x10]);
        assert_eq!(&f[42..46], b"HIDC");
        let s = 0xAAu16 + 0x2E + 0x10 + b'H' as u16 + b'I' as u16 + b'D' as u16 + b'C' as u16;
        assert_eq!(u16::from_le_bytes([f[46], f[47]]), s);
        let stats = PcStats { cpu_temp: Some(54.4), cpu_usage: Some(37.0), cpu_clock: Some(4512.0), cpu_fan: Some(1180.0), ..Default::default() };
        let f = my_sensors(&stats, 523, true);
        let p = &f[3..];
        assert_eq!((p[0], p[3], p[6], p[8], p[18], p[20]), (54, 37, 52, 3, 4, 51));
        assert_eq!(&p[21..24], &[0x9C, 0x04, 0x00]);
    }

    #[test]
    fn ryujin_pixels_blue_first() {
        let img = RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
        assert_eq!(bgr(&img), [3, 2, 1]);
    }
}
