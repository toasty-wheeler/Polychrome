//! Lian Li screens, following lian-li-linux (MIT, github.com/sgtaziz/lian-li-linux):
//!
//! - Galahad II LCD / Vision and HydroShift LCD coolers (0416:7391, 7395,
//!   7398–739A): HID, 480×480 JPEG in 1024-byte reports.
//! - Uni Fan TL LCD (04FC:7393), one HID device per fan: 400×400 JPEG in
//!   512-byte reports.
//! - Universal Screen 8.8" (1CBE:A088), Lancool 207 Digital case (A065) and
//!   HydroShift II LCD Circle / Square coolers (A021 / A034): bulk USB, JPEG
//!   frames behind a DES-encrypted 512-byte header. In "desktop mode" these
//!   show up as monitors (1A86:ACE1 / AD21, ACD1 / AD11, AD20, AD22) and need
//!   switching first. The HydroShift II OLED Curved glass (A068) takes the
//!   same commands (setup as Nexus documents it; untested).

use super::usb::BulkLink;
use super::{jpeg_max, open_hid_accepting, Candidate, Panel, ScanCtx};
use image::RgbaImage;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LCD_VID: u16 = 0x0416;
const AIO_PIDS: [u16; 5] = [0x7391, 0x7395, 0x7398, 0x7399, 0x739A];
const TL_VID: u16 = 0x04FC;
const TL_PID: u16 = 0x7393;
const US_VID: u16 = 0x1CBE;
const DESKTOP_VID: u16 = 0x1A86;

/// How a bulk-USB screen is set up (lian-li-linux's slv3 / base / h2 variants).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Init {
    /// Universal Screen: stop playback, version, frame rate, clock, clear layers.
    Universal,
    /// Lancool 207: as Universal without the frame-rate command.
    Base,
    /// HydroShift II: frame rate 30 (it never answers the version query);
    /// its pump and fans share the link, and Polychrome leaves them alone.
    HydroShift2,
    /// HydroShift II OLED Curved glass: HydroShift II commands plus its own
    /// overlay commands; frames go in portrait (a quarter turn clockwise),
    /// and the backlight takes half the percent. Untested.
    Curved,
}

#[derive(Clone, Copy, Debug)]
struct UsbLcd {
    pid: u16,
    name: &'static str,
    w: u32,
    h: u32,
    quality: u8,
    max: usize,
    /// How long to wait for the screen's answer.
    reply_ms: u64,
    init: Init,
    round: bool,
    /// Monitor-mode ids of the same screen.
    desktop: &'static [u16],
}

const USB_LCDS: [UsbLcd; 5] = [
    UsbLcd { pid: 0xA088, name: "Lian Li Universal Screen 8.8\"", w: 480, h: 1920, quality: 90, max: 512_000, reply_ms: 2000, init: Init::Universal, round: false, desktop: &[0xACE1, 0xAD21] },
    UsbLcd { pid: 0xA065, name: "Lian Li Lancool 207 Digital", w: 720, h: 1472, quality: 95, max: 512_000, reply_ms: 200, init: Init::Base, round: false, desktop: &[0xACD1, 0xAD11] },
    UsbLcd { pid: 0xA021, name: "Lian Li HydroShift II LCD Circle", w: 480, h: 480, quality: 85, max: 153_600, reply_ms: 2000, init: Init::HydroShift2, round: true, desktop: &[0xAD20] },
    UsbLcd { pid: 0xA034, name: "Lian Li HydroShift II LCD Square", w: 480, h: 480, quality: 85, max: 153_600, reply_ms: 2000, init: Init::HydroShift2, round: false, desktop: &[0xAD22] },
    UsbLcd { pid: 0xA068, name: "Lian Li HydroShift II OLED Curved", w: 2288, h: 1080, quality: 70, max: 1_500_000, reply_ms: 1000, init: Init::Curved, round: false, desktop: &[] },
];

/// The Lancool 207 takes its mode-switch bytes behind a 0x00.
fn switch_prefix(desktop_pid: u16) -> bool {
    matches!(desktop_pid, 0xACD1 | 0xAD11)
}

fn aio_name(pid: u16) -> &'static str {
    match pid {
        0x7391 => "Lian Li Galahad II LCD",
        0x7395 => "Lian Li Galahad II Vision",
        _ => "Lian Li HydroShift LCD",
    }
}

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in ctx.hid(LCD_VID, &AIO_PIDS) {
        let id = format!("{}{}", d.product_id(), d.serial_number().unwrap_or(""));
        if !seen.insert(id.clone()) {
            continue;
        }
        let pid = d.product_id();
        let paths: Vec<_> = ctx
            .hid(LCD_VID, &[pid])
            .filter(|x| x.serial_number() == d.serial_number())
            .map(|x| x.path().to_owned())
            .collect();
        out.push(Candidate {
            key: format!("panel:lianli-aio:{id}"),
            name: aio_name(pid).into(),
            note: "",
            default_on: true,
            open: Arc::new(move || Ok(Box::new(Aio::open(&paths)?) as Box<dyn Panel>)),
        });
    }
    for (n, d) in ctx.hid(TL_VID, &[TL_PID]).enumerate() {
        let path = d.path().to_owned();
        let id = d.serial_number().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| n.to_string());
        if !seen.insert(format!("tl{id}")) {
            continue;
        }
        out.push(Candidate {
            key: format!("panel:lianli-tl:{id}"),
            name: format!("Lian Li Uni Fan TL LCD {}", n + 1),
            note: "",
            default_on: true,
            open: Arc::new(move || Ok(Box::new(TlFan::open(&[path.clone()])?) as Box<dyn Panel>)),
        });
    }
    for m in USB_LCDS {
        for d in ctx.usb(US_VID, &[m.pid]) {
            let info = d.clone();
            let id = d.serial_number().unwrap_or("0").to_string();
            out.push(Candidate {
                key: format!("panel:lianli-{:04x}:{id}", m.pid),
                name: m.name.into(),
                note: if m.init == Init::Curved {
                    "Untested: built from published protocol notes. Close L-Connect first."
                } else {
                    "Close L-Connect first; only one program can drive the screen."
                },
                default_on: m.init != Init::Curved,
                open: Arc::new(move || Ok(Box::new(BulkLcd::open(&info, m)?) as Box<dyn Panel>)),
            });
        }
        // The same screen in desktop (monitor) mode: offered, but only
        // switched when the user turns it on in Polychrome.
        for d in ctx.hid(DESKTOP_VID, m.desktop) {
            let path = d.path().to_owned();
            let prefix = switch_prefix(d.product_id());
            let id = d.serial_number().unwrap_or("0").to_string();
            if !seen.insert(format!("desk{:04x}{id}", d.product_id())) {
                continue;
            }
            out.push(Candidate {
                key: format!("panel:lianli-{:04x}:{id}", m.pid),
                name: format!("{} (monitor mode)", m.name),
                note: "The screen is in monitor mode. Turning it on here switches it to LCD mode: it restarts and comes back as a Polychrome screen. L-Connect can switch it back.",
                default_on: false,
                open: Arc::new(move || {
                    switch_to_lcd(&path, prefix)?;
                    Err(format!("Switching the {} to LCD mode; it restarts and reappears in a few seconds.", m.name))
                }),
            });
        }
    }
    out
}

fn switch_to_lcd(path: &std::ffi::CStr, prefix: bool) -> Result<(), String> {
    let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
    let d = api.open_path(path).map_err(|e| e.to_string())?;
    // "5f3759df", as L-Connect sends it.
    let magic = [0x35, 0x66, 0x33, 0x37, 0x35, 0x39, 0x64, 0x66];
    let bytes: Vec<u8> = if prefix { std::iter::once(0).chain(magic).collect() } else { magic.to_vec() };
    d.write(&bytes).map_err(|e| format!("mode switch: {e}"))?;
    Ok(())
}

/// The shared report layout of the HID screens: report id, command, total
/// size (4 bytes BE), packet number (3 bytes BE), payload length (2 bytes BE),
/// payload.
fn packet(report: u8, size: usize, cmd: u8, total: u32, num: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; size];
    p[0] = report;
    p[1] = cmd;
    p[2..6].copy_from_slice(&total.to_be_bytes());
    p[6..9].copy_from_slice(&num.to_be_bytes()[1..]);
    let n = payload.len().min(size - 11);
    p[9..11].copy_from_slice(&(n as u16).to_be_bytes());
    p[11..11 + n].copy_from_slice(&payload[..n]);
    p
}

fn send_chunked(dev: &hidapi::HidDevice, report: u8, size: usize, cmd: u8, data: &[u8]) -> Result<(), String> {
    let max = size - 11;
    let chunks: Vec<&[u8]> = if data.is_empty() { vec![&[][..]] } else { data.chunks(max).collect() };
    for (i, c) in chunks.iter().enumerate() {
        dev.write(&packet(report, size, cmd, data.len() as u32, i as u32, c))
            .map_err(|e| format!("write: {e}"))?;
    }
    Ok(())
}

fn drain(dev: &hidapi::HidDevice, ms: i32) {
    let mut buf = [0u8; 1024];
    while matches!(dev.read_timeout(&mut buf, ms), Ok(n) if n > 0) {}
}

// ---------------------------------------------------------------------------
// Galahad II LCD / HydroShift LCD

const AIO_B: u8 = 0x02;
const AIO_B_SIZE: usize = 1024;
const AIO_LCD_CONTROL: u8 = 0x0C;
const AIO_SEND_JPEG: u8 = 0x0E;
const AIO_FPS: u8 = 24;

struct Aio {
    dev: hidapi::HidDevice,
    brightness: u8,
}

impl Aio {
    fn open(paths: &[std::ffi::CString]) -> Result<Aio, String> {
        // Application mode, 50 % brightness, no rotation, 24 fps.
        let control = |mode: u8, b: u8| [mode, b, 0, 0, 0, 0, 0, AIO_FPS];
        let dev = open_hid_accepting(paths, |d| {
            d.write(&packet(AIO_B, AIO_B_SIZE, AIO_LCD_CONTROL, 8, 0, &control(1, 50))).is_ok()
        })?;
        drain(&dev, 200);
        Ok(Aio { dev, brightness: 50 })
    }
}

impl Panel for Aio {
    fn size(&self) -> (u32, u32) {
        (480, 480)
    }
    fn max_fps(&self) -> f32 {
        AIO_FPS as f32
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let j = jpeg_max(frame, 85, 153_600)?;
        send_chunked(&self.dev, AIO_B, AIO_B_SIZE, AIO_SEND_JPEG, &j)?;
        drain(&self.dev, 5);
        Ok(())
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        self.brightness = pct.min(100);
        let p = [4, self.brightness, 0, 0, 0, 0, 0, AIO_FPS];
        send_chunked(&self.dev, AIO_B, AIO_B_SIZE, AIO_LCD_CONTROL, &p)
    }
    fn release(&mut self) {
        // Back to the cooler's own screen.
        let _ = send_chunked(&self.dev, AIO_B, AIO_B_SIZE, AIO_LCD_CONTROL, &[0, self.brightness, 0, 0, 0, 0, 0, AIO_FPS]);
    }
}

// ---------------------------------------------------------------------------
// Uni Fan TL LCD

const TL_REPORT: u8 = 0x02;
const TL_SIZE: usize = 512;
const TL_LCD_CONTROL: u8 = 0x40;
const TL_SYNC_JPEG: u8 = 0x46;

struct TlFan {
    dev: hidapi::HidDevice,
}

impl TlFan {
    fn open(paths: &[std::ffi::CString]) -> Result<TlFan, String> {
        let dev = open_hid_accepting(paths, |d| d.write(&packet(TL_REPORT, TL_SIZE, TL_LCD_CONTROL, 11, 0, &tl_settings(80))).is_ok())?;
        drain(&dev, 200);
        Ok(TlFan { dev })
    }
}

/// LCD settings: mode 5 (settings), brightness, 30 fps, no rotation.
fn tl_settings(b: u8) -> [u8; 11] {
    [5, 0, 0, 0, b.min(100), 30, 0, 0, 0, 0, 0]
}

impl Panel for TlFan {
    fn size(&self) -> (u32, u32) {
        (400, 400)
    }
    fn max_fps(&self) -> f32 {
        20.0
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let j = jpeg_max(frame, 90, 65_535)?;
        send_chunked(&self.dev, TL_REPORT, TL_SIZE, TL_SYNC_JPEG, &j)?;
        drain(&self.dev, 2);
        Ok(())
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        send_chunked(&self.dev, TL_REPORT, TL_SIZE, TL_LCD_CONTROL, &tl_settings(pct))?;
        drain(&self.dev, 100);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Bulk-USB screens: Universal Screen, Lancool 207 Digital, HydroShift II

const US_WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const CMD_GET_VER: u8 = 0x0A;
const CMD_BRIGHTNESS: u8 = 0x0E;
const CMD_FRAME_RATE: u8 = 0x0F;
const CMD_QUERY_BLOCK: u8 = 0x7A;
const CMD_STOP_PLAY: u8 = 0x7B;
const CMD_SET_CLOCK: u8 = 0x33;
const CMD_STOP_CLOCK: u8 = 0x34;
const CMD_PUSH_JPG: u8 = 0x65;
const CMD_PUSH_PNG: u8 = 0x66;
const CMD_WARN_SWITCH: u8 = 0x2E;
const CMD_CLEAR_PNG: u8 = 0x67;
const CMD_HIDE_SHOW: u8 = 0x68;

/// The 512-byte command header: a 500-byte block (command, 0x1A 0x6D at
/// 2–3, a millisecond timestamp, parameters) encrypted with DES-CBC
/// (key = IV = "slv3tuzx", PKCS#7 padding to 504 bytes), then zeros and
/// the trailer A1 1A.
pub struct Header {
    start: Instant,
    last: u32,
}

impl Header {
    pub fn new() -> Header {
        Header { start: Instant::now(), last: 0 }
    }

    pub fn build(&mut self, cmd: u8, params: &[u8]) -> [u8; 512] {
        let mut plain = [0u8; 504];
        plain[0] = cmd;
        plain[2] = 0x1A;
        plain[3] = 0x6D;
        let raw = self.start.elapsed().as_millis() as u32;
        let ts = if raw <= self.last { self.last + 1 } else { raw };
        self.last = ts;
        plain[4..8].copy_from_slice(&ts.to_le_bytes());
        let n = params.len().min(492);
        plain[8..8 + n].copy_from_slice(&params[..n]);
        // PKCS#7: 500 bytes of message, 4 bytes of padding.
        for b in &mut plain[500..] {
            *b = 4;
        }
        let mut out = [0u8; 512];
        out[..504].copy_from_slice(&des_cbc(&plain, b"slv3tuzx"));
        out[510] = 0xA1;
        out[511] = 0x1A;
        out
    }
}

/// DES-CBC with key = IV (input a multiple of 8 bytes).
pub fn des_cbc(data: &[u8], key: &[u8; 8]) -> Vec<u8> {
    use des::cipher::{BlockCipherEncrypt, KeyInit};
    let c = des::Des::new_from_slice(key).expect("8-byte key");
    let mut prev = *key;
    let mut out = Vec::with_capacity(data.len());
    for block in data.chunks(8) {
        let mut b = [0u8; 8];
        for i in 0..8 {
            b[i] = block[i] ^ prev[i];
        }
        let mut ga = b.into();
        c.encrypt_block(&mut ga);
        prev = ga.into();
        out.extend_from_slice(&prev);
    }
    out
}

struct BulkLcd {
    link: BulkLink,
    hdr: Header,
    m: UsbLcd,
}

impl BulkLcd {
    fn open(info: &nusb::DeviceInfo, m: UsbLcd) -> Result<BulkLcd, String> {
        let link = BulkLink::open(info, Some(0), Some(0x01))?;
        let mut u = BulkLcd { link, hdr: Header::new(), m };
        if m.init == Init::Curved {
            // Drop answers left from an earlier session, then the glass's
            // setup: stop playback, warning overlay off, hide the overlays,
            // sync the clock, stop the clock face, clear the picture layer.
            while u.link.read(1024, Duration::from_millis(30)).is_ok_and(|r| !r.is_empty()) {}
            u.exchange(CMD_GET_VER, &[])?;
            let _ = u.exchange(CMD_STOP_PLAY, &[]);
            let _ = u.exchange(CMD_WARN_SWITCH, &[0]);
            let _ = u.exchange(CMD_HIDE_SHOW, &[0; 32]);
            let _ = u.exchange(CMD_SET_CLOCK, &local_time());
            let _ = u.exchange(CMD_STOP_CLOCK, &[0]);
            let _ = u.exchange(CMD_CLEAR_PNG, &[]);
            let _ = u.exchange(CMD_CLEAR_PNG, &[]);
            return Ok(u);
        }
        u.exchange(CMD_STOP_PLAY, &[])?;
        std::thread::sleep(Duration::from_millis(150));
        if m.init != Init::HydroShift2 {
            let _ = u.exchange(CMD_GET_VER, &[]);
        }
        if m.init != Init::Base {
            // The HydroShift II sometimes refuses this at first; carry on.
            let r = u.exchange(CMD_FRAME_RATE, &[30]);
            if m.init == Init::Universal {
                r?;
            }
        }
        let now = local_time();
        let _ = u.exchange(CMD_SET_CLOCK, &now);
        let _ = u.exchange(CMD_STOP_CLOCK, &[0]);
        u.clear_layers();
        Ok(u)
    }

    /// Send a header (plus payload) and read the 512-byte answer. Only a
    /// failed write is an error: some commands go unanswered (an empty
    /// answer), as lian-li-linux treats them.
    fn exchange_with(&mut self, cmd: u8, params: &[u8], payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut pkt = self.hdr.build(cmd, params).to_vec();
        pkt.extend_from_slice(payload);
        self.link.write(&pkt, US_WRITE_TIMEOUT, false)?;
        Ok(self.link.read(512, Duration::from_millis(self.m.reply_ms)).unwrap_or_default())
    }

    fn exchange(&mut self, cmd: u8, params: &[u8]) -> Result<Vec<u8>, String> {
        self.exchange_with(cmd, params, &[])
    }

    /// A transparent picture layer and a black photo layer, so the screen's
    /// own clock and widgets don't show through.
    fn clear_layers(&mut self) {
        let (w, h) = (self.m.w, self.m.h);
        let mut png = Vec::new();
        let clear = RgbaImage::new(w, h);
        if clear
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .is_ok()
        {
            let _ = self.exchange_with(CMD_PUSH_PNG, &(png.len() as u32).to_be_bytes(), &png);
        }
        let black = RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
        if let Ok(j) = super::jpeg(&black, self.m.quality) {
            let _ = self.exchange_with(CMD_PUSH_JPG, &(j.len() as u32).to_be_bytes(), &j);
        }
    }
}

fn local_time() -> [u8; 8] {
    // Year, month, day, hour, minute, second from the Windows clock; mode 2.
    #[cfg(windows)]
    {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
        let y = st.wYear;
        [(y >> 8) as u8, y as u8, st.wMonth as u8, st.wDay as u8, st.wHour as u8, st.wMinute as u8, st.wSecond as u8, 2]
    }
    #[cfg(not(windows))]
    {
        [0x07, 0xEA, 1, 1, 0, 0, 0, 2]
    }
}

impl Panel for BulkLcd {
    fn size(&self) -> (u32, u32) {
        (self.m.w, self.m.h)
    }
    fn max_fps(&self) -> f32 {
        30.0
    }
    fn round(&self) -> bool {
        self.m.round
    }
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String> {
        let rotated;
        let frame = if self.m.init == Init::Curved {
            rotated = image::imageops::rotate90(frame);
            &rotated
        } else {
            frame
        };
        let j = jpeg_max(frame, self.m.quality, self.m.max)?;
        let reply = self.exchange_with(CMD_PUSH_JPG, &(j.len() as u32).to_be_bytes(), &j)?;
        // Byte 8 of the answer is how many frames the screen has queued.
        if reply.get(8).copied().unwrap_or(0) > 3 {
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(20));
                match self.exchange(CMD_QUERY_BLOCK, &[]) {
                    Ok(r) if r.get(8).copied().unwrap_or(0) <= 2 => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        Ok(())
    }
    fn set_brightness(&mut self, pct: u8) -> Result<(), String> {
        let v = if self.m.init == Init::Curved { pct.min(100) / 2 } else { pct.min(100) };
        self.exchange(CMD_BRIGHTNESS, &[v]).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_packet_layout() {
        let p = packet(0x02, 1024, 0x0E, 70_000, 0x012345, &[9, 8, 7]);
        assert_eq!(&p[..11], &[0x02, 0x0E, 0x00, 0x01, 0x11, 0x70, 0x01, 0x23, 0x45, 0x00, 0x03]);
        assert_eq!(&p[11..14], &[9, 8, 7]);
        assert_eq!(p.len(), 1024);
    }

    #[test]
    fn des_cbc_known_answer() {
        // Single block, IV = key: E(P xor K) — checked against the FIPS 81
        // vector E_K(0123456789ABCDEF) = 85E813540F0AB405 by choosing
        // P = 0123456789ABCDEF xor K.
        let k = [0x13, 0x34, 0x57, 0x79, 0x9B, 0xBC, 0xDF, 0xF1];
        let pt = [0x01u8, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];
        let p: Vec<u8> = pt.iter().zip(k).map(|(a, b)| a ^ b).collect();
        assert_eq!(des_cbc(&p, &k), vec![0x85, 0xE8, 0x13, 0x54, 0x0F, 0x0A, 0xB4, 0x05]);
    }

    #[test]
    fn bulk_screens() {
        assert_eq!(USB_LCDS.iter().map(|m| m.pid).collect::<Vec<_>>(), [0xA088, 0xA065, 0xA021, 0xA034, 0xA068]);
        let l207 = USB_LCDS.iter().find(|m| m.pid == 0xA065).unwrap();
        assert_eq!((l207.w, l207.h, l207.init), (720, 1472, Init::Base));
        assert!(USB_LCDS.iter().find(|m| m.pid == 0xA021).unwrap().round);
        assert!(switch_prefix(0xACD1) && switch_prefix(0xAD11) && !switch_prefix(0xAD20));
    }

    #[test]
    fn header_shape() {
        let mut h = Header::new();
        let a = h.build(CMD_PUSH_JPG, &1234u32.to_be_bytes());
        assert_eq!(&a[504..], &[0, 0, 0, 0, 0, 0, 0xA1, 0x1A]);
        let b = h.build(CMD_PUSH_JPG, &1234u32.to_be_bytes());
        assert_ne!(a[..8], b[..8], "timestamps differ, so the ciphertext does");
    }
}

/// Every Lian Li screen model: name, width, height, round (virtual screens).
pub fn models() -> Vec<(String, u32, u32, bool)> {
    let mut v: Vec<(String, u32, u32, bool)> = Vec::new();
    for pid in AIO_PIDS {
        let n = aio_name(pid).to_string();
        if !v.iter().any(|m| m.0 == n) {
            v.push((n, 480, 480, false));
        }
    }
    v.push(("Lian Li Uni Fan TL LCD".into(), 400, 400, false));
    v.extend(USB_LCDS.iter().map(|m| (m.name.to_string(), m.w, m.h, m.round)));
    v
}
