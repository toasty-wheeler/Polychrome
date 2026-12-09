//! Client for the OpenRGB SDK server (the bundled OpenRGB), protocol version 1.
//!
//! Hardware that needs SMBus/I2C access (RAM sticks, most GPUs) can only be
//! driven safely through a kernel driver; OpenRGB already does that, so
//! Polychrome talks to it instead of poking the bus itself.

use super::{DeviceDesc, Driver, Hint, HwMode, Led, Output};
use chroma_types::{ChromaKind, Rgb};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where the bundled OpenRGB listens (6742, its usual port, is Polychrome's own
/// OpenRGB SDK server, see `openrgb_server`).
pub const PORT: u16 = 6743;
const PROTOCOL: u32 = 1;

const PKT_CONTROLLER_COUNT: u32 = 0;
const PKT_CONTROLLER_DATA: u32 = 1;
const PKT_PROTOCOL_VERSION: u32 = 40;
const PKT_CLIENT_NAME: u32 = 50;
const PKT_DEVICE_LIST_UPDATED: u32 = 100;
const PKT_UPDATE_LEDS: u32 = 1050;
const PKT_SET_CUSTOM_MODE: u32 = 1100;
const PKT_UPDATE_MODE: u32 = 1101;

pub struct Client {
    stream: TcpStream,
    proto: u32,
    /// Set when the server announced a device list change.
    pub list_changed: bool,
}

impl Client {
    pub fn connect(port: u16) -> Result<Client, String> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(300))
            .map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        stream.set_nodelay(true).ok();
        let mut c = Client {
            stream,
            proto: 0,
            list_changed: false,
        };
        c.send(0, PKT_PROTOCOL_VERSION, &PROTOCOL.to_le_bytes())?;
        // Servers that predate versioning never answer this; assume 0.
        c.stream
            .set_read_timeout(Some(Duration::from_millis(800)))
            .ok();
        c.proto = match c.recv(PKT_PROTOCOL_VERSION) {
            Ok(d) if d.len() >= 4 => u32::from_le_bytes([d[0], d[1], d[2], d[3]]).min(PROTOCOL),
            _ => 0,
        };
        c.stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        c.send(0, PKT_CLIENT_NAME, b"Polychrome\0")?;
        Ok(c)
    }

    fn send(&mut self, dev: u32, id: u32, data: &[u8]) -> Result<(), String> {
        let mut p = Vec::with_capacity(16 + data.len());
        p.extend_from_slice(b"ORGB");
        p.extend_from_slice(&dev.to_le_bytes());
        p.extend_from_slice(&id.to_le_bytes());
        p.extend_from_slice(&(data.len() as u32).to_le_bytes());
        p.extend_from_slice(data);
        self.stream.write_all(&p).map_err(|e| e.to_string())
    }

    /// Read packets until one with `id` arrives (notifications are noted).
    fn recv(&mut self, id: u32) -> Result<Vec<u8>, String> {
        loop {
            let mut h = [0u8; 16];
            self.stream.read_exact(&mut h).map_err(|e| e.to_string())?;
            if &h[..4] != b"ORGB" {
                return Err("bad packet from OpenRGB".into());
            }
            let pid = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
            let len = u32::from_le_bytes([h[12], h[13], h[14], h[15]]) as usize;
            if len > 64 * 1024 * 1024 {
                return Err("oversized packet from OpenRGB".into());
            }
            let mut d = vec![0u8; len];
            self.stream.read_exact(&mut d).map_err(|e| e.to_string())?;
            if pid == PKT_DEVICE_LIST_UPDATED {
                self.list_changed = true;
            }
            if pid == id {
                return Ok(d);
            }
        }
    }

    pub fn count(&mut self) -> Result<u32, String> {
        self.send(0, PKT_CONTROLLER_COUNT, &[])?;
        let d = self.recv(PKT_CONTROLLER_COUNT)?;
        Ok(u32::from_le_bytes(
            d.get(..4).ok_or("short reply")?.try_into().unwrap(),
        ))
    }

    pub fn controller(&mut self, idx: u32) -> Result<Controller, String> {
        let req = if self.proto >= 1 {
            self.proto.to_le_bytes().to_vec()
        } else {
            Vec::new()
        };
        self.send(idx, PKT_CONTROLLER_DATA, &req)?;
        let d = self.recv(PKT_CONTROLLER_DATA)?;
        parse_controller(&d, self.proto)
            .ok_or_else(|| "could not parse controller data".to_string())
    }

    pub fn set_custom_mode(&mut self, idx: u32) -> Result<(), String> {
        self.send(idx, PKT_SET_CUSTOM_MODE, &[])
    }

    /// Switch the controller to one of its own modes (hardware effect).
    pub fn update_mode(&mut self, idx: u32, mode_idx: usize, m: &Mode) -> Result<(), String> {
        let d = encode_mode(mode_idx, m, self.proto);
        self.send(idx, PKT_UPDATE_MODE, &d)
    }

    pub fn update_leds(&mut self, idx: u32, colors: &[u32]) -> Result<(), String> {
        let size = 4 + 2 + colors.len() * 4;
        let mut d = Vec::with_capacity(size);
        d.extend_from_slice(&(size as u32).to_le_bytes());
        d.extend_from_slice(&(colors.len() as u16).to_le_bytes());
        for c in colors {
            d.extend_from_slice(&c.to_le_bytes());
        }
        self.send(idx, PKT_UPDATE_LEDS, &d)
    }

    /// Drain pending notifications without blocking.
    pub fn poll_notifications(&mut self) {
        self.stream.set_nonblocking(true).ok();
        let mut h = [0u8; 16];
        while let Ok(16) = self.stream.peek(&mut h) {
            self.stream.set_nonblocking(false).ok();
            let pid = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
            if self.recv(pid).is_err() {
                break;
            }
            self.stream.set_nonblocking(true).ok();
        }
        self.stream.set_nonblocking(false).ok();
    }
}

#[derive(Debug, Clone)]
pub struct Zone {
    pub name: String,
    pub leds: u32,
    /// (height, width, map) where map holds LED indices within the zone, or 0xFFFFFFFF.
    pub matrix: Option<(u32, u32, Vec<u32>)>,
}

#[derive(Debug, Clone)]
pub struct Controller {
    pub kind: i32,
    pub name: String,
    pub vendor: String,
    pub description: String,
    pub version: String,
    pub serial: String,
    pub location: String,
    pub zones: Vec<Zone>,
    pub led_names: Vec<String>,
    pub modes: Vec<Mode>,
    pub active_mode: u32,
}

/// A controller mode as OpenRGB describes it (hardware effects).
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub name: String,
    pub value: i32,
    pub flags: u32,
    pub speed_min: u32,
    pub speed_max: u32,
    pub bright_min: u32,
    pub bright_max: u32,
    pub colors_min: u32,
    pub colors_max: u32,
    pub speed: u32,
    pub brightness: u32,
    pub direction: u32,
    pub color_mode: u32,
    pub colors: Vec<u32>,
}

// Mode flags and colour modes (OpenRGB RGBController.h).
pub const MODE_FLAG_HAS_SPEED: u32 = 1 << 0;
pub const MODE_FLAG_HAS_BRIGHTNESS: u32 = 1 << 4;
pub const MODE_FLAG_AUTOMATIC_SAVE: u32 = 1 << 9;
pub const MODE_COLORS_NONE: u32 = 0;
pub const MODE_COLORS_PER_LED: u32 = 1;
pub const MODE_COLORS_MODE_SPECIFIC: u32 = 2;
pub const MODE_COLORS_RANDOM: u32 = 3;

struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.d.get(self.p..self.p + n)?;
        self.p += n;
        Some(s)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn str(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        let b = self.take(n)?;
        Some(
            String::from_utf8_lossy(b)
                .trim_end_matches('\0')
                .to_string(),
        )
    }
}

pub fn parse_controller(d: &[u8], proto: u32) -> Option<Controller> {
    let mut r = Rd { d, p: 0 };
    let _size = r.u32()?;
    let kind = r.u32()? as i32;
    let name = r.str()?;
    let vendor = if proto >= 1 { r.str()? } else { String::new() };
    let description = r.str()?;
    let version = r.str()?;
    let serial = r.str()?;
    let location = r.str()?;
    let num_modes = r.u16()?;
    let active_mode = r.u32()?;
    let mut modes = Vec::new();
    for _ in 0..num_modes {
        let name = r.str()?;
        let value = r.u32()? as i32;
        let flags = r.u32()?;
        let speed_min = r.u32()?;
        let speed_max = r.u32()?;
        let (bright_min, bright_max) = if proto >= 3 { (r.u32()?, r.u32()?) } else { (0, 0) };
        let colors_min = r.u32()?;
        let colors_max = r.u32()?;
        let speed = r.u32()?;
        let brightness = if proto >= 3 { r.u32()? } else { 0 };
        let direction = r.u32()?;
        let color_mode = r.u32()?;
        let n = r.u16()? as usize;
        let mut colors = Vec::with_capacity(n);
        for _ in 0..n {
            colors.push(r.u32()?);
        }
        modes.push(Mode { name, value, flags, speed_min, speed_max, bright_min, bright_max, colors_min, colors_max, speed, brightness, direction, color_mode, colors });
    }
    let num_zones = r.u16()?;
    let mut zones = Vec::new();
    for _ in 0..num_zones {
        let zname = r.str()?;
        let _ztype = r.u32()?;
        let _min = r.u32()?;
        let _max = r.u32()?;
        let count = r.u32()?;
        let mlen = r.u16()? as usize;
        let matrix = if mlen > 0 {
            let h = r.u32()?;
            let w = r.u32()?;
            let mut map = Vec::with_capacity((h * w) as usize);
            for _ in 0..(mlen - 8) / 4 {
                map.push(r.u32()?);
            }
            Some((h, w, map))
        } else {
            None
        };
        zones.push(Zone {
            name: zname,
            leds: count,
            matrix,
        });
    }
    let num_leds = r.u16()?;
    let mut led_names = Vec::new();
    for _ in 0..num_leds {
        led_names.push(r.str()?);
        r.u32()?;
    }
    Some(Controller {
        kind,
        name,
        vendor,
        description,
        version,
        serial,
        location,
        zones,
        led_names,
        modes,
        active_mode,
    })
}

/// OpenRGB device type -> Chroma category.
pub fn chroma_kind(t: i32) -> ChromaKind {
    match t {
        5 => ChromaKind::Keyboard,
        6 => ChromaKind::Mouse,
        7 => ChromaKind::Mousepad,
        8 | 9 => ChromaKind::Headset,
        18 => ChromaKind::Keypad,
        _ => ChromaKind::ChromaLink,
    }
}

pub fn type_name(t: i32) -> &'static str {
    match t {
        0 => "Motherboard",
        1 => "RAM",
        2 => "Graphics card",
        3 => "Cooler",
        4 => "LED strip",
        5 => "Keyboard",
        6 => "Mouse",
        7 => "Mousemat",
        8 => "Headset",
        9 => "Headset stand",
        10 => "Gamepad",
        11 => "Light",
        12 => "Speaker",
        13 => "Virtual",
        14 => "Storage",
        15 => "Case",
        16 => "Microphone",
        17 => "Accessory",
        18 => "Keypad",
        _ => "Device",
    }
}

/// LED layout for the preview: matrix zones use their map, others one row per zone.
pub fn leds_for(c: &Controller) -> Vec<Led> {
    if c.kind == 2 && c.zones.iter().all(|z| z.matrix.is_none()) {
        let n: u32 = c.zones.iter().map(|z| z.leds).sum();
        if (1..=8).contains(&n) {
            return gpu_layout(&c.led_names, n as usize);
        }
    }
    let mut leds = Vec::new();
    let mut base = 0u32;
    let mut y = 0.0f32;
    for z in &c.zones {
        let mut placed = vec![false; z.leds as usize];
        let mut zone_leds: Vec<Option<Led>> = vec![None; z.leds as usize];
        if let Some((h, w, map)) = &z.matrix {
            for row in 0..*h {
                for col in 0..*w {
                    let v = map
                        .get((row * w + col) as usize)
                        .copied()
                        .unwrap_or(u32::MAX);
                    if (v as usize) < zone_leds.len() && !placed[v as usize] {
                        let name = c
                            .led_names
                            .get((base + v) as usize)
                            .cloned()
                            .unwrap_or_default();
                        zone_leds[v as usize] = Some(Led::at(name, col as f32, y + row as f32));
                        placed[v as usize] = true;
                    }
                }
            }
            y += *h as f32 + 0.5;
        }
        let row_y = y;
        let mut any_row = false;
        for i in 0..z.leds as usize {
            if zone_leds[i].is_none() {
                let name = c
                    .led_names
                    .get(base as usize + i)
                    .cloned()
                    .unwrap_or_else(|| format!("{} {}", z.name, i + 1));
                zone_leds[i] = Some(Led::at(name, i as f32, row_y));
                any_row = true;
            }
        }
        if any_row {
            y += 1.3;
        }
        leds.extend(zone_leds.into_iter().flatten());
        base += z.leds;
    }
    if c.kind == 5 {
        // Keyboards: real key positions and widths from the key names.
        super::keyboard_geom::refine(&mut leds);
        // Aurora's layout for this model, where there is one: exact key
        // places and the model's extra keys; each key pinned to its Chroma cell.
        if let Some(l) = super::aurora::keyboard_for(&c.name) {
            super::aurora::apply_keyboard(l, &mut leds);
        }
    }
    leds
}

pub type Shared = Arc<Mutex<Option<Client>>>;

pub struct OpenRgbDevice {
    client: Shared,
    index: u32,
    custom_set: bool,
    modes: Vec<Mode>,
    /// Hardware effect currently sent, so it is not re-sent every frame.
    hw_sent: Option<(Hint, f32)>,
    /// Graphics card: skipped while the AORUS LCD is being written over the same I2C bus.
    gpu: bool,
    /// Every write lands in the device's own memory (see `saves_to_device`).
    saves: bool,
    budget: super::saved::WriteBudget,
    /// Showing live colours: the engine keeps calling (saving devices only).
    live: bool,
    /// Mode sent by `sleep`, checked by `sleep_confirm`.
    sleep_mode: Option<usize>,
}

impl Driver for OpenRgbDevice {
    fn write(&mut self, out: &Output) -> Result<(), String> {
        if self.gpu && super::aorus_lcd::BUSY.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        if self.saves {
            return self.write_saved(out);
        }
        let client = self.client.clone();
        let mut g = client.lock().unwrap();
        let c = g.as_mut().ok_or("OpenRGB disconnected")?;
        if let Hint::Hardware { mode, speed, colors, .. } = &out.hint {
            if self.hw_sent.as_ref() == Some(&(out.hint.clone(), out.brightness)) {
                return Ok(());
            }
            let Some(mi) = self.modes.iter().position(|m| &m.name == mode) else {
                return Err(format!("no mode \"{mode}\""));
            };
            let r = self.send_mode(c, mi, *speed, colors, out);
            if r.is_err() {
                *g = None;
            }
            return r;
        }
        self.hw_sent = None;
        if !self.custom_set {
            c.set_custom_mode(self.index)?;
            self.custom_set = true;
        }
        let colors: Vec<u32> = out.colors.iter().map(|c| c.to_colorref()).collect();
        let r = c.update_leds(self.index, &colors);
        if r.is_err() {
            *g = None;
        }
        r
    }

    fn min_interval(&self) -> Duration {
        if self.saves {
            super::saved::MIN_INTERVAL
        } else {
            Duration::from_millis(33)
        }
    }

    fn hint_driven(&self) -> bool {
        self.saves
    }

    fn pending(&self) -> bool {
        self.saves && (self.live || self.budget.pending())
    }

    fn keepalive(&self) -> Option<Duration> {
        None
    }

    /// Per-LED (custom) colours don't last through sleep on RAM: it falls
    /// back to its own effect. A mode does, so pick "Off", else static black.
    fn sleep(&mut self, out: &Output) -> Result<(), String> {
        let pick = self
            .modes
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case("off"))
            .or_else(|| self.modes.iter().position(|m| m.name.eq_ignore_ascii_case("static")));
        let Some(mi) = pick else {
            return self.write(out);
        };
        let m = configure_mode(&self.modes[mi], 0.0, &[chroma_types::Rgb::BLACK], 0.0);
        let mut g = self.client.lock().unwrap();
        let c = g.as_mut().ok_or("OpenRGB disconnected")?;
        let r = c.update_mode(self.index, mi, &m);
        if r.is_err() {
            *g = None;
        }
        self.custom_set = false;
        self.hw_sent = None;
        self.sleep_mode = r.is_ok().then_some(mi);
        r
    }

    /// OpenRGB answers requests in order, so once it has sent the controller
    /// back it has applied the mode; check it took, and send it once more if not.
    fn sleep_confirm(&mut self) -> Result<(), String> {
        let Some(mi) = self.sleep_mode.take() else { return Ok(()) };
        let mut g = self.client.lock().unwrap();
        let c = g.as_mut().ok_or("OpenRGB disconnected")?;
        for attempt in 0..2 {
            let ctl = c.controller(self.index)?;
            if ctl.active_mode as usize == mi {
                return Ok(());
            }
            if attempt == 0 {
                let m = configure_mode(&self.modes[mi], 0.0, &[chroma_types::Rgb::BLACK], 0.0);
                c.update_mode(self.index, mi, &m)?;
            }
        }
        Err(format!("OpenRGB still shows mode {} instead of \"{}\"", mi, self.modes[mi].name))
    }

    fn resumed(&mut self) {
        self.custom_set = false;
        self.hw_sent = None;
        self.budget.forget();
    }
}

impl OpenRgbDevice {
    /// Set mode `mi` with the user's speed and colours (per-LED modes get the
    /// colours spread over the LEDs).
    fn send_mode(&mut self, c: &mut Client, mi: usize, speed: f32, colors: &[Rgb], out: &Output) -> Result<(), String> {
        let m = configure_mode(&self.modes[mi], speed, colors, out.brightness);
        let mut r = c.update_mode(self.index, mi, &m);
        if r.is_ok() && m.color_mode == MODE_COLORS_PER_LED {
            let n = out.colors.len().max(1);
            let leds: Vec<u32> = (0..n)
                .map(|i| {
                    let k = if colors.is_empty() { 0 } else { i * colors.len() / n };
                    colors.get(k).copied().unwrap_or(Rgb::new(255, 255, 255)).scale(out.brightness).to_colorref()
                })
                .collect();
            r = c.update_leds(self.index, &leds);
        }
        if r.is_ok() {
            self.hw_sent = Some((out.hint.clone(), out.brightness));
            self.custom_set = false;
        }
        r
    }

    /// A mode by one of these names (in order of preference) that takes a
    /// colour, if `colour`.
    fn find_mode(&self, names: &[&str], colour: bool) -> Option<usize> {
        names.iter().find_map(|n| {
            self.modes.iter().position(|m| {
                m.name.eq_ignore_ascii_case(n)
                    && (!colour || m.color_mode == MODE_COLORS_MODE_SPECIFIC || m.color_mode == MODE_COLORS_PER_LED)
            })
        })
    }

    /// Devices that save every change: the device's own effects where it has
    /// them, live colours through the write budget.
    fn write_saved(&mut self, out: &Output) -> Result<(), String> {
        use super::saved::{speed01, unscale};
        let b = out.brightness;
        // (mode, speed 0..1, colours at full brightness)
        let plan: Option<(usize, f32, Vec<Rgb>)> = match &out.hint {
            Hint::Hardware { mode, speed, colors, .. } => match self.modes.iter().position(|m| &m.name == mode) {
                Some(mi) => Some((mi, *speed, colors.clone())),
                None => return Err(format!("no mode \"{mode}\"")),
            },
            Hint::Off => self.find_mode(&["Off"], false).map(|mi| (mi, 0.0, Vec::new())),
            Hint::Static(c) => self.find_mode(&["Static"], true).map(|mi| (mi, 0.0, vec![unscale(*c, b)])),
            Hint::Breathing(c, sp) => self.find_mode(&["Breathing"], true).map(|mi| (mi, speed01(*sp), vec![unscale(*c, b)])),
            Hint::Spectrum(sp) => self
                .find_mode(&["Spectrum Cycle", "Spectrum", "Color Cycle", "Colour Cycle", "Cycle", "Rainbow"], false)
                .map(|mi| (mi, speed01(*sp), Vec::new())),
            Hint::Frame => None,
        };
        // Static and Off without such a mode: per-LED colours, once.
        let once = matches!(out.hint, Hint::Static(_) | Hint::Off);
        if plan.is_some() || once {
            if self.hw_sent.as_ref() == Some(&(out.hint.clone(), out.brightness)) {
                return Ok(());
            }
            let client = self.client.clone();
            let mut g = client.lock().unwrap();
            let c = g.as_mut().ok_or("OpenRGB disconnected")?;
            let r = match plan {
                Some((mi, speed, colors)) => self.send_mode(c, mi, speed, &colors, out),
                None => self.send_leds(c, out.colors).map(|_| {
                    self.hw_sent = Some((out.hint.clone(), out.brightness));
                }),
            };
            if r.is_err() {
                *g = None;
            } else {
                self.live = false;
                self.budget.effect_written(std::time::Instant::now());
            }
            return r;
        }
        // Games and animated effects.
        self.live = true;
        self.hw_sent = None;
        let Some(colors) = self.budget.frame(out.colors, std::time::Instant::now()) else {
            return Ok(());
        };
        let client = self.client.clone();
        let mut g = client.lock().unwrap();
        let c = g.as_mut().ok_or("OpenRGB disconnected")?;
        let r = self.send_leds(c, &colors);
        if r.is_err() {
            *g = None;
            self.budget.forget();
        }
        r
    }

    fn send_leds(&mut self, c: &mut Client, colors: &[Rgb]) -> Result<(), String> {
        if !self.custom_set {
            c.set_custom_mode(self.index)?;
            self.custom_set = true;
        }
        let colors: Vec<u32> = colors.iter().map(|c| c.to_colorref()).collect();
        c.update_leds(self.index, &colors)
    }
}

/// Whether every write to the device lands in its own memory. OpenRGB streams
/// colours through a mode called "Direct"; devices without one (or whose
/// Direct mode saves automatically) store each change, like Sinowealth mice.
pub fn saves_to_device(modes: &[Mode]) -> bool {
    match modes.iter().find(|m| m.name == "Direct" && (m.color_mode == MODE_COLORS_PER_LED || m.color_mode == MODE_COLORS_MODE_SPECIFIC)) {
        Some(m) => m.flags & MODE_FLAG_AUTOMATIC_SAVE != 0,
        None => !modes.is_empty(),
    }
}

/// Devices Polychrome drives itself; skip them when OpenRGB lists them too.
pub fn is_native(c: &Controller) -> bool {
    if c.kind == 2 && c.location.contains("0x70") && super::fusion_gpu::ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    usb_id(&c.location).is_some_and(|(vid, pid)| super::drives_natively(vid, pid))
}

/// The USB id in an OpenRGB HID location ("HID: \\?\hid#vid_1532&pid_0099&…").
pub fn usb_id(location: &str) -> Option<(u16, u16)> {
    let l = location.to_ascii_lowercase();
    let hex = |tag: &str| {
        let i = l.find(tag)? + tag.len();
        u16::from_str_radix(l.get(i..i + 4)?, 16).ok()
    };
    Some((hex("vid_")?, hex("pid_")?))
}

pub fn make(client: &Shared, index: u32, c: &Controller) -> (DeviceDesc, Box<dyn Driver>) {
    let key = format!(
        "openrgb:{}:{}",
        c.name,
        if c.serial.is_empty() {
            &c.location
        } else {
            &c.serial
        }
    );
    let saves = saves_to_device(&c.modes);
    let desc = DeviceDesc {
        hw_modes: hw_modes(c),
        argb_headers: 0,
        key,
        name: c.name.clone(),
        vendor: if c.vendor.is_empty() {
            type_name(c.kind).into()
        } else {
            c.vendor.clone()
        },
        backend: "OpenRGB",
        kind: chroma_kind(c.kind),
        leds: leds_for(c),
        firmware: (!c.version.is_empty()).then(|| c.version.clone()),
        serial: (!c.serial.is_empty()).then(|| c.serial.clone()),
        notes: {
            let mut n = vec![format!("{} · driven through OpenRGB ({}).", type_name(c.kind), c.description)];
            if saves {
                n.push(super::saved::NOTE.into());
            }
            n
        },
    };
    (
        desc,
        Box::new(OpenRgbDevice {
            client: client.clone(),
            index,
            custom_set: false,
            modes: c.modes.clone(),
            hw_sent: None,
            gpu: c.kind == 2,
            saves,
            budget: Default::default(),
            live: false,
            sleep_mode: None,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &mut Vec<u8>, t: &str) {
        v.extend_from_slice(&((t.len() + 1) as u16).to_le_bytes());
        v.extend_from_slice(t.as_bytes());
        v.push(0);
    }

    #[test]
    fn parse_v1() {
        let mut d = Vec::new();
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&1u32.to_le_bytes()); // DRAM
        for t in ["Trident Z", "G.Skill", "desc", "1.0", "", "I2C: 0x70"] {
            s(&mut d, t);
        }
        d.extend_from_slice(&1u16.to_le_bytes()); // one mode
        d.extend_from_slice(&0u32.to_le_bytes()); // active
        s(&mut d, "Direct");
        d.extend_from_slice(&[0u8; 4 * 9]);
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes()); // one zone
        s(&mut d, "Stick");
        for v in [1u32, 5, 5, 5] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&5u16.to_le_bytes());
        for i in 0..5 {
            s(&mut d, &format!("LED {i}"));
            d.extend_from_slice(&0u32.to_le_bytes());
        }
        let c = parse_controller(&d, 1).unwrap();
        assert_eq!(c.name, "Trident Z");
        assert_eq!(c.vendor, "G.Skill");
        assert_eq!(c.zones[0].leds, 5);
        assert_eq!(leds_for(&c).len(), 5);
        assert_eq!(chroma_kind(c.kind), ChromaKind::ChromaLink);
    }
}

/// `--openrgb-list <port> <out>`: controllers, zones and LED names (read-only).
pub fn list_cli(port: Option<&str>, out: Option<&str>) -> i32 {
    let port = port.and_then(|p| p.parse().ok()).unwrap_or(PORT);
    let mut lines = Vec::new();
    let code = match Client::connect(port) {
        Err(e) => {
            lines.push(e);
            1
        }
        Ok(mut c) => {
            let n = c.count().unwrap_or(0);
            for i in 0..n {
                match c.controller(i) {
                    Ok(ctl) => {
                        lines.push(format!(
                            "[{i}] {} ({}) type {}",
                            ctl.name, ctl.vendor, ctl.kind
                        ));
                        for z in &ctl.zones {
                            lines.push(format!(
                                "  zone {:?}: {} LEDs, matrix {}",
                                z.name,
                                z.leds,
                                z.matrix.is_some()
                            ));
                        }
                        lines.push(format!("  leds: {:?}", ctl.led_names));
                        for (mi, m) in ctl.modes.iter().enumerate() {
                            lines.push(format!(
                                "  mode {mi}{} {:?}: flags {:#x} speed {}..{} ({}) colors {}..{} color_mode {} colors {:x?}",
                                if mi as u32 == ctl.active_mode { "*" } else { "" },
                                m.name, m.flags, m.speed_min, m.speed_max, m.speed, m.colors_min, m.colors_max, m.color_mode, m.colors
                            ));
                        }
                    }
                    Err(e) => lines.push(format!("[{i}] {e}")),
                }
            }
            0
        }
    };
    let text = lines.join("\n");
    match out {
        Some(p) => {
            let _ = std::fs::write(p, &text);
        }
        None => println!("{text}"),
    }
    code
}

/// Size of the drawn graphics card, in key units.
pub const CARD_W: f32 = 14.0;
pub const CARD_H: f32 = 5.0;

/// A card with three fans: with four or more LEDs the first three light the
/// fan rings (OpenRGB rarely names the zones, so this is a best guess the user
/// can rearrange), the rest are light bars along the top edge.
pub fn gpu_layout(names: &[String], n: usize) -> Vec<Led> {
    let name = |i: usize| {
        names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("Zone {}", i + 1))
    };
    let fans = if n >= 4 { 3 } else { 0 };
    let mut leds = Vec::new();
    for i in 0..fans {
        let cx = 2.6 + i as f32 * 4.4;
        leds.push(Led {
            shape: super::Shape::Fan,
            ..Led::at(name(i), cx - 0.5, 2.9 - 0.5)
        });
    }
    let bars = n - fans;
    let w = (11.0 / bars.max(1) as f32 - 0.4).min(3.5);
    for j in 0..bars {
        let cx = 1.5 + w / 2.0 + j as f32 * (w + 0.4);
        leds.push(Led {
            w,
            shape: super::Shape::Bar,
            ..Led::at(name(fans + j), cx - w / 2.0, 0.55 - 0.5)
        });
    }
    leds
}

/// UPDATEMODE payload: size, mode index, then the mode as the server sends it.
pub fn encode_mode(mode_idx: usize, m: &Mode, proto: u32) -> Vec<u8> {
    let mut d = vec![0u8; 4];
    d.extend_from_slice(&(mode_idx as i32).to_le_bytes());
    d.extend_from_slice(&((m.name.len() + 1) as u16).to_le_bytes());
    d.extend_from_slice(m.name.as_bytes());
    d.push(0);
    let mut u = |v: u32| d.extend_from_slice(&v.to_le_bytes());
    u(m.value as u32);
    u(m.flags);
    u(m.speed_min);
    u(m.speed_max);
    if proto >= 3 {
        u(m.bright_min);
        u(m.bright_max);
    }
    u(m.colors_min);
    u(m.colors_max);
    u(m.speed);
    if proto >= 3 {
        u(m.brightness);
    }
    u(m.direction);
    u(m.color_mode);
    d.extend_from_slice(&(m.colors.len() as u16).to_le_bytes());
    for c in &m.colors {
        d.extend_from_slice(&c.to_le_bytes());
    }
    let n = d.len() as u32;
    d[..4].copy_from_slice(&n.to_le_bytes());
    d
}

/// Modes that are a real effect (not "Direct"/"Custom" per-LED control or "Off").
fn is_effect_mode(m: &Mode) -> bool {
    let n = m.name.to_ascii_lowercase();
    !matches!(n.as_str(), "direct" | "custom" | "off")
}

pub fn hw_modes(c: &Controller) -> Vec<HwMode> {
    c.modes
        .iter()
        .filter(|m| is_effect_mode(m))
        .map(|m| HwMode {
            name: m.name.clone(),
            has_speed: m.flags & MODE_FLAG_HAS_SPEED != 0 && m.speed_min != m.speed_max,
            colors_min: if m.color_mode == MODE_COLORS_MODE_SPECIFIC { m.colors_min } else { 0 },
            colors_max: match m.color_mode {
                MODE_COLORS_MODE_SPECIFIC => m.colors_max,
                MODE_COLORS_PER_LED => 8,
                _ => 0,
            },
            per_led: m.color_mode == MODE_COLORS_PER_LED,
            has_direction: false,
        })
        .collect()
}

/// The mode with the user's speed (0..1), colours and brightness applied.
pub fn configure_mode(base: &Mode, speed: f32, colors: &[chroma_types::Rgb], brightness: f32) -> Mode {
    let mut m = base.clone();
    if m.flags & MODE_FLAG_HAS_SPEED != 0 {
        let (a, b) = (m.speed_min as f32, m.speed_max as f32);
        m.speed = (a + (b - a) * speed.clamp(0.0, 1.0)).round() as u32;
    }
    let has_bright = m.flags & MODE_FLAG_HAS_BRIGHTNESS != 0 && m.bright_min != m.bright_max;
    if has_bright {
        let (a, b) = (m.bright_min as f32, m.bright_max as f32);
        m.brightness = (a + (b - a) * brightness.clamp(0.0, 1.0)).round() as u32;
    }
    let scale = if has_bright { 1.0 } else { brightness };
    if m.color_mode == MODE_COLORS_MODE_SPECIFIC && m.colors_max > 0 {
        let n = colors.len().clamp(m.colors_min.max(1) as usize, m.colors_max as usize);
        m.colors = (0..n)
            .map(|i| colors.get(i).or(colors.last()).copied().unwrap_or(chroma_types::Rgb::new(255, 255, 255)).scale(scale).to_colorref())
            .collect();
    }
    let _ = MODE_COLORS_NONE;
    let _ = MODE_COLORS_RANDOM;
    m
}

#[cfg(test)]
mod mode_tests {
    use super::*;
    use chroma_types::Rgb;

    fn tricolor() -> Mode {
        Mode {
            name: "Tricolor".into(),
            value: 8,
            flags: MODE_FLAG_HAS_SPEED,
            speed_min: 0,
            speed_max: 5,
            bright_min: 0,
            bright_max: 0,
            colors_min: 1,
            colors_max: 3,
            speed: 2,
            brightness: 0,
            direction: 0,
            color_mode: MODE_COLORS_MODE_SPECIFIC,
            colors: vec![0xFF],
        }
    }

    #[test]
    fn update_mode_payload() {
        let m = configure_mode(&tricolor(), 1.0, &[Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::new(0, 0, 255), Rgb::new(9, 9, 9)], 1.0);
        assert_eq!(m.speed, 5);
        assert_eq!(m.colors, vec![0x0000FF, 0x00FF00, 0xFF0000]);
        let d = encode_mode(8, &m, 1);
        assert_eq!(u32::from_le_bytes(d[0..4].try_into().unwrap()) as usize, d.len());
        assert_eq!(i32::from_le_bytes(d[4..8].try_into().unwrap()), 8);
        assert_eq!(u16::from_le_bytes(d[8..10].try_into().unwrap()), 9);
        assert_eq!(&d[10..19], b"Tricolor\0");
        // value, flags, speed min/max, colours min/max, speed, direction, colour mode, n, colours
        assert_eq!(d.len(), 19 + 9 * 4 + 2 + 3 * 4);
        assert_eq!(u16::from_le_bytes(d[55..57].try_into().unwrap()), 3);
    }

    #[test]
    fn which_devices_save_every_write() {
        let named = |n: &str, cm: u32, flags: u32| Mode { name: n.into(), color_mode: cm, flags, ..tricolor() };
        // RAM / graphics cards: a plain Direct mode streams.
        assert!(!saves_to_device(&[named("Direct", MODE_COLORS_PER_LED, 0x130), tricolor()]));
        // Glorious Model O (Sinowealth): only "Custom", saved automatically.
        let sw = MODE_FLAG_AUTOMATIC_SAVE;
        assert!(saves_to_device(&[named("Custom", MODE_COLORS_PER_LED, sw | 0x20), named("Off", MODE_COLORS_NONE, sw), named("Breathing", MODE_COLORS_MODE_SPECIFIC, sw)]));
        // A Direct mode that saves itself.
        assert!(saves_to_device(&[named("Direct", MODE_COLORS_PER_LED, sw)]));
        assert!(!saves_to_device(&[]));
    }

    #[test]
    fn direct_is_not_an_effect() {
        let mut direct = tricolor();
        direct.name = "Direct".into();
        direct.color_mode = MODE_COLORS_PER_LED;
        let c = Controller {
            kind: 2,
            name: "GPU".into(),
            vendor: String::new(),
            description: String::new(),
            version: String::new(),
            serial: String::new(),
            location: String::new(),
            zones: Vec::new(),
            led_names: Vec::new(),
            modes: vec![direct, tricolor()],
            active_mode: 0,
        };
        let h = hw_modes(&c);
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].colors_min, h[0].colors_max), (1, 3));
    }
}
