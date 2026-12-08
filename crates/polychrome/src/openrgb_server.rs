//! An OpenRGB SDK *server*, so programs written for OpenRGB (Assetto Corsa's
//! Custom Shaders Patch "RGB Control", SignalRGB-style tools, scripts using
//! openrgb-python / OpenRGB.NET) can drive Polychrome.
//!
//! Polychrome shows each Chroma category as one controller (keyboard, mouse,
//! mousepad, headset, keypad, Chroma Link) with a single "Direct" mode and one
//! zone laid out like the Chroma SDK grid. Colours a client sends become a
//! session in the hub, exactly like a Chroma game, and the usual mapping onto
//! real devices applies.
//!
//! The bundled OpenRGB (RAM, GPU) listens on another port (see
//! `settings.openrgb_port`); Polychrome is its client there.

use crate::sdk::{ServerStatus, SharedHub, Source};
use chroma_types::{ChromaKind, Frame};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

pub const PORT: u16 = 6742;
/// Highest protocol version spoken here (3: mode brightness, no segments).
const PROTOCOL: u32 = 3;

const PKT_CONTROLLER_COUNT: u32 = 0;
const PKT_CONTROLLER_DATA: u32 = 1;
const PKT_PROTOCOL_VERSION: u32 = 40;
const PKT_CLIENT_NAME: u32 = 50;
const PKT_PROFILE_LIST: u32 = 150;
const PKT_UPDATE_LEDS: u32 = 1050;
const PKT_UPDATE_ZONE_LEDS: u32 = 1051;
const PKT_UPDATE_SINGLE_LED: u32 = 1052;

// OpenRGB device and zone types.
const DEV_LEDSTRIP: u32 = 4;
const DEV_KEYBOARD: u32 = 5;
const DEV_MOUSE: u32 = 6;
const DEV_MOUSEMAT: u32 = 7;
const DEV_HEADSET: u32 = 8;
const DEV_KEYPAD: u32 = 18;
const ZONE_LINEAR: u32 = 1;
const ZONE_MATRIX: u32 = 2;

fn dev_type(k: ChromaKind) -> u32 {
    match k {
        ChromaKind::Keyboard => DEV_KEYBOARD,
        ChromaKind::Mouse => DEV_MOUSE,
        ChromaKind::Mousepad => DEV_MOUSEMAT,
        ChromaKind::Headset => DEV_HEADSET,
        ChromaKind::Keypad => DEV_KEYPAD,
        ChromaKind::ChromaLink => DEV_LEDSTRIP,
    }
}

fn str(d: &mut Vec<u8>, s: &str) {
    d.extend_from_slice(&((s.len() + 1) as u16).to_le_bytes());
    d.extend_from_slice(s.as_bytes());
    d.push(0);
}

fn u32le(d: &mut Vec<u8>, v: u32) {
    d.extend_from_slice(&v.to_le_bytes());
}

/// CONTROLLER_DATA payload for one Chroma category, in the given protocol.
pub fn controller_data(k: ChromaKind, colors: &[u32], proto: u32) -> Vec<u8> {
    let (rows, cols) = k.grid();
    let n = rows * cols;
    let mut d = vec![0u8; 4];
    u32le(&mut d, dev_type(k));
    str(&mut d, &format!("Polychrome {}", k.label()));
    if proto >= 1 {
        str(&mut d, "Polychrome");
    }
    str(&mut d, &format!("Every {} Polychrome drives", k.label().to_lowercase()));
    str(&mut d, env!("CARGO_PKG_VERSION"));
    str(&mut d, "");
    str(&mut d, &format!("Polychrome: {}", k.rest_name()));
    // One mode, "Direct" (per-LED colours).
    d.extend_from_slice(&1u16.to_le_bytes());
    u32le(&mut d, 0); // active mode
    str(&mut d, "Direct");
    u32le(&mut d, 0); // value
    u32le(&mut d, 1 << 5); // MODE_FLAG_HAS_PER_LED_COLOR
    u32le(&mut d, 0); // speed min
    u32le(&mut d, 0); // speed max
    if proto >= 3 {
        u32le(&mut d, 0); // brightness min
        u32le(&mut d, 0); // brightness max
    }
    u32le(&mut d, 0); // colours min
    u32le(&mut d, 0); // colours max
    u32le(&mut d, 0); // speed
    if proto >= 3 {
        u32le(&mut d, 0); // brightness
    }
    u32le(&mut d, 0); // direction
    u32le(&mut d, 1); // MODE_COLORS_PER_LED
    d.extend_from_slice(&0u16.to_le_bytes());
    // One zone covering the grid.
    d.extend_from_slice(&1u16.to_le_bytes());
    str(&mut d, k.label());
    u32le(&mut d, if rows > 1 { ZONE_MATRIX } else { ZONE_LINEAR });
    u32le(&mut d, n as u32);
    u32le(&mut d, n as u32);
    u32le(&mut d, n as u32);
    if rows > 1 {
        d.extend_from_slice(&((8 + n * 4) as u16).to_le_bytes());
        u32le(&mut d, rows as u32);
        u32le(&mut d, cols as u32);
        for i in 0..n {
            u32le(&mut d, i as u32);
        }
    } else {
        d.extend_from_slice(&0u16.to_le_bytes());
    }
    // LEDs, named by grid position.
    d.extend_from_slice(&(n as u16).to_le_bytes());
    for i in 0..n {
        let name = if rows > 1 {
            format!("{} R{}C{}", k.label(), i / cols + 1, i % cols + 1)
        } else {
            format!("{} {}", k.label(), i + 1)
        };
        str(&mut d, &name);
        u32le(&mut d, i as u32);
    }
    d.extend_from_slice(&(n as u16).to_le_bytes());
    for i in 0..n {
        u32le(&mut d, colors.get(i).copied().unwrap_or(0) & 0xFF_FFFF);
    }
    let len = d.len() as u32;
    d[..4].copy_from_slice(&len.to_le_bytes());
    d
}

/// One connected client: what it asked for and the colours it set.
struct Conn {
    proto: u32,
    name: Option<String>,
    /// Polychrome's own OpenRGB client (if pointed here by mistake) sees no
    /// controllers, so it can't feed itself.
    is_self: bool,
    colors: Vec<Vec<u32>>,
    /// Categories changed since the last push to the hub.
    dirty: [bool; 6],
}

impl Conn {
    fn new() -> Conn {
        Conn {
            proto: 0,
            name: None,
            is_self: false,
            colors: ChromaKind::ALL.iter().map(|k| vec![0; k.len()]).collect(),
            dirty: [false; 6],
        }
    }

    fn count(&self) -> u32 {
        if self.is_self {
            0
        } else {
            ChromaKind::ALL.len() as u32
        }
    }

    fn kind(&self, dev: u32) -> Option<usize> {
        (dev < self.count()).then_some(dev as usize)
    }

    /// Handle one packet; returns the reply payload, if the packet has one.
    fn handle(&mut self, dev: u32, id: u32, d: &[u8]) -> Option<(u32, Vec<u8>)> {
        let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let u16_at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        match id {
            PKT_PROTOCOL_VERSION => {
                self.proto = u32_at(0).unwrap_or(0).min(PROTOCOL);
                Some((dev, PROTOCOL.to_le_bytes().to_vec()))
            }
            PKT_CLIENT_NAME => {
                let n = String::from_utf8_lossy(d).trim_end_matches('\0').trim().to_string();
                self.is_self = n == "Polychrome";
                if !n.is_empty() {
                    self.name = Some(n);
                }
                None
            }
            PKT_CONTROLLER_COUNT => Some((0, self.count().to_le_bytes().to_vec())),
            PKT_CONTROLLER_DATA => {
                let i = self.kind(dev)?;
                // Clients from protocol 1 on name the version they want.
                let proto = u32_at(0).unwrap_or(0).min(PROTOCOL);
                Some((dev, controller_data(ChromaKind::ALL[i], &self.colors[i], proto)))
            }
            PKT_PROFILE_LIST => {
                let mut r = 6u32.to_le_bytes().to_vec();
                r.extend_from_slice(&0u16.to_le_bytes());
                Some((0, r))
            }
            PKT_UPDATE_LEDS => {
                let i = self.kind(dev)?;
                let n = u16_at(4)? as usize;
                self.set(i, 0, d.get(6..)?, n);
                None
            }
            PKT_UPDATE_ZONE_LEDS => {
                let i = self.kind(dev)?;
                if u32_at(4)? != 0 {
                    return None;
                }
                let n = u16_at(8)? as usize;
                self.set(i, 0, d.get(10..)?, n);
                None
            }
            PKT_UPDATE_SINGLE_LED => {
                let i = self.kind(dev)?;
                let led = u32_at(0)? as usize;
                self.set(i, led, d.get(4..)?, 1);
                None
            }
            // Modes, custom mode, resizing and saving: nothing to do with one Direct mode.
            _ => None,
        }
    }

    fn set(&mut self, i: usize, start: usize, raw: &[u8], n: usize) {
        let buf = &mut self.colors[i];
        for (j, c) in raw.as_chunks::<4>().0.iter().take(n).enumerate() {
            if let Some(slot) = buf.get_mut(start + j) {
                *slot = u32::from_le_bytes([c[0], c[1], c[2], 0]);
            }
        }
        self.dirty[i] = true;
    }
}

pub fn start(hub: SharedHub, port: u16) {
    std::thread::Builder::new()
        .name("openrgb-server".into())
        .spawn(move || {
            let mut warned = false;
            loop {
                match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                    Ok(l) => {
                        hub.lock().unwrap().orgb_server_status = ServerStatus::Listening(port);
                        log::info!("OpenRGB SDK server listening on 127.0.0.1:{port}");
                        for stream in l.incoming().flatten() {
                            let hub = hub.clone();
                            std::thread::spawn(move || {
                                if let Err(e) = serve(hub, stream) {
                                    log::debug!("OpenRGB client: {e}");
                                }
                            });
                        }
                    }
                    Err(e) => {
                        hub.lock().unwrap().orgb_server_status = ServerStatus::PortBusy(port);
                        if !warned {
                            log::warn!("OpenRGB SDK port {port} unavailable (is another OpenRGB running?): {e}");
                            warned = true;
                        }
                        std::thread::sleep(Duration::from_secs(10));
                    }
                }
            }
        })
        .expect("spawn openrgb server thread");
}

fn send(w: &mut TcpStream, dev: u32, id: u32, data: &[u8]) -> std::io::Result<()> {
    let mut p = Vec::with_capacity(16 + data.len());
    p.extend_from_slice(b"ORGB");
    p.extend_from_slice(&dev.to_le_bytes());
    p.extend_from_slice(&id.to_le_bytes());
    p.extend_from_slice(&(data.len() as u32).to_le_bytes());
    p.extend_from_slice(data);
    w.write_all(&p)
}

fn serve(hub: SharedHub, mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let peer = stream
        .peer_addr()
        .ok()
        .and_then(|a| crate::procs::pid_of_tcp_port(a.port()))
        .and_then(crate::procs::name_of_pid);
    let mut c = Conn::new();
    let mut session: Option<u64> = None;
    let result = (|| -> std::io::Result<()> {
        loop {
            let mut h = [0u8; 16];
            stream.read_exact(&mut h)?;
            if &h[..4] != b"ORGB" {
                return Err(std::io::Error::other("not an OpenRGB client"));
            }
            let dev = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
            let id = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
            let len = u32::from_le_bytes([h[12], h[13], h[14], h[15]]) as usize;
            if len > 1 << 20 {
                return Err(std::io::Error::other("oversized packet"));
            }
            let mut d = vec![0u8; len];
            stream.read_exact(&mut d)?;
            if let Some((rdev, reply)) = c.handle(dev, id, &d) {
                send(&mut stream, rdev, id, &reply)?;
            }
            if c.dirty.iter().any(|&b| b) {
                let mut h = hub.lock().unwrap();
                let sid = *session.get_or_insert_with(|| {
                    let who = c
                        .name
                        .clone()
                        .or_else(|| peer.as_ref().map(|n| n.trim_end_matches(".exe").to_string()))
                        .unwrap_or_else(|| "OpenRGB app".into());
                    h.open(format!("{who} (OpenRGB)"), Source::Native)
                });
                for (i, k) in ChromaKind::ALL.iter().enumerate() {
                    if std::mem::take(&mut c.dirty[i]) {
                        h.apply(sid, *k, Frame::Colors(c.colors[i].clone()));
                    }
                }
            }
        }
    })();
    if let Some(id) = session {
        hub.lock().unwrap().close(id);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::openrgb::parse_controller;

    #[test]
    fn controller_data_parses_in_every_version() {
        for proto in 0..=PROTOCOL {
            for k in ChromaKind::ALL {
                let d = controller_data(k, &[], proto);
                let c = parse_controller(&d, proto).expect("parses");
                assert_eq!(c.name, format!("Polychrome {}", k.label()));
                assert_eq!(c.zones.len(), 1);
                assert_eq!(c.zones[0].leds as usize, k.len());
                assert_eq!(c.led_names.len(), k.len());
                assert_eq!(c.modes[0].name, "Direct");
                assert_eq!(c.zones[0].matrix.is_some(), k.grid().0 > 1);
                assert_eq!(u32::from_le_bytes(d[..4].try_into().unwrap()) as usize, d.len());
            }
        }
    }

    fn pkt(dev: u32, id: u32, data: &[u8]) -> Vec<u8> {
        let mut p = b"ORGB".to_vec();
        for v in [dev, id, data.len() as u32] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.extend_from_slice(data);
        p
    }

    fn read_pkt(s: &mut TcpStream) -> (u32, u32, Vec<u8>) {
        let mut h = [0u8; 16];
        s.read_exact(&mut h).unwrap();
        let w = |o: usize| u32::from_le_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
        let mut d = vec![0u8; w(12) as usize];
        s.read_exact(&mut d).unwrap();
        (w(4), w(8), d)
    }

    #[test]
    fn client_session_reaches_the_hub() {
        let hub: SharedHub = Default::default();
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let h2 = hub.clone();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let _ = serve(h2, s);
        });
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.write_all(&pkt(0, PKT_PROTOCOL_VERSION, &4u32.to_le_bytes())).unwrap();
        assert_eq!(read_pkt(&mut s).2, 3u32.to_le_bytes());
        s.write_all(&pkt(0, PKT_CLIENT_NAME, b"Racing\0")).unwrap();
        s.write_all(&pkt(0, PKT_CONTROLLER_COUNT, &[])).unwrap();
        assert_eq!(read_pkt(&mut s).2, 6u32.to_le_bytes());
        s.write_all(&pkt(1, PKT_CONTROLLER_DATA, &3u32.to_le_bytes())).unwrap();
        let (dev, _, d) = read_pkt(&mut s);
        assert_eq!(dev, 1);
        assert_eq!(parse_controller(&d, 3).unwrap().kind, DEV_MOUSE as i32);
        // Whole mouse red, then one LED blue.
        let n = ChromaKind::Mouse.len();
        let mut u = ((6 + n * 4) as u32).to_le_bytes().to_vec();
        u.extend_from_slice(&(n as u16).to_le_bytes());
        for _ in 0..n {
            u.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
        }
        s.write_all(&pkt(1, PKT_UPDATE_LEDS, &u)).unwrap();
        let mut one = 2u32.to_le_bytes().to_vec();
        one.extend_from_slice(&0x00FF_0000u32.to_le_bytes());
        s.write_all(&pkt(1, PKT_UPDATE_SINGLE_LED, &one)).unwrap();
        // A round trip so the updates have been handled.
        s.write_all(&pkt(0, PKT_CONTROLLER_COUNT, &[])).unwrap();
        read_pkt(&mut s);
        {
            let h = hub.lock().unwrap();
            assert_eq!(h.sessions.len(), 1);
            assert_eq!(h.sessions[0].title, "Racing (OpenRGB)");
            let (f, _) = &h.sessions[0].frames[&ChromaKind::Mouse];
            assert_eq!(f[0], 0xFF);
            assert_eq!(f[2], 0xFF_0000);
            assert!(!h.sessions[0].frames.contains_key(&ChromaKind::Keyboard));
        }
        drop(s);
        t.join().unwrap();
        assert!(hub.lock().unwrap().sessions.is_empty());
    }

    #[test]
    fn polychrome_itself_sees_no_controllers() {
        let mut c = Conn::new();
        c.handle(0, PKT_CLIENT_NAME, b"Polychrome\0");
        assert_eq!(c.handle(0, PKT_CONTROLLER_COUNT, &[]).unwrap().1, 0u32.to_le_bytes());
    }
}
