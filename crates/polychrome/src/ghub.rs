//! Stand-in for Logitech G HUB's local agent, for games using the Logitech
//! LED SDK (LightSync).
//!
//! Such games load Logitech's own signed `sdk_legacy_led_x64.dll` (found
//! through the registry), which talks to G HUB over a WebSocket on
//! `127.0.0.1:9010` (subprotocol `protobuf`). Polychrome answers on that
//! port instead, so the game keeps loading a genuine Logitech DLL, which
//! anti-cheat accepts, while the lighting lands on Polychrome's devices.
//!
//! The protocol, as observed: every frame is a `Message`
//!   1 msg_id, 2 verb, 3 path, 4 origin, 5 result {1 code}, 6 payload (Any)
//! The agent greets with `OPTIONS /`, answers each request by echoing it
//! with `origin "backend"` and `result SUCCESS`, and gives the instance an id
//! on `/api/v1/integration/activate`. Lighting arrives as
//! `SET /api/v1/lighting/master_message_update` with a queue of global
//! colours, zones, bitmaps, key groups and save/restore requests; the DLL
//! animates flashes and pulses itself.

use crate::sdk::{new_uuid, ServerStatus, SharedHub, Source};
use chroma_types::keys;
use chroma_types::logi::{self, LogiState};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

pub const AGENT_PORT: u16 = 9010;

/// Title of the last game that registered, for connections that skip it.
static LAST_TITLE: Mutex<Option<String>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// Minimal protobuf
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Val<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    F32(f32),
    F64,
}

fn varint(b: &[u8], p: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let x = *b.get(*p)?;
        *p += 1;
        v |= ((x & 0x7F) as u64) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Fields of one message; stops at the first malformed one.
fn fields(b: &[u8]) -> Vec<(u32, Val<'_>)> {
    let mut out = Vec::new();
    let mut p = 0;
    while p < b.len() {
        let Some(tag) = varint(b, &mut p) else { break };
        let n = (tag >> 3) as u32;
        let v = match tag & 7 {
            0 => match varint(b, &mut p) {
                Some(v) => Val::Int(v),
                None => break,
            },
            1 => {
                p += 8;
                Val::F64
            }
            2 => {
                let Some(l) = varint(b, &mut p) else { break };
                let Some(end) = p.checked_add(l as usize).filter(|e| *e <= b.len()) else { break };
                let s = &b[p..end];
                p = end;
                Val::Bytes(s)
            }
            5 => {
                let Some(x) = b.get(p..p + 4) else { break };
                p += 4;
                Val::F32(f32::from_le_bytes(x.try_into().unwrap()))
            }
            _ => break,
        };
        if p > b.len() {
            break;
        }
        out.push((n, v));
    }
    out
}

fn bytes_of<'a>(f: &[(u32, Val<'a>)], n: u32) -> Option<&'a [u8]> {
    f.iter().find_map(|(k, v)| match v {
        Val::Bytes(b) if *k == n => Some(*b),
        _ => None,
    })
}

fn all_bytes<'a>(f: &'a [(u32, Val<'a>)], n: u32) -> impl Iterator<Item = &'a [u8]> + 'a {
    f.iter().filter_map(move |(k, v)| match v {
        Val::Bytes(b) if *k == n => Some(*b),
        _ => None,
    })
}

fn int_of(f: &[(u32, Val)], n: u32) -> Option<u64> {
    f.iter().find_map(|(k, v)| match v {
        Val::Int(i) if *k == n => Some(*i),
        _ => None,
    })
}

/// A repeated integer field, packed or not.
fn ints_of(f: &[(u32, Val)], n: u32) -> Vec<u64> {
    let mut out = Vec::new();
    for (k, v) in f {
        if *k != n {
            continue;
        }
        match v {
            Val::Int(i) => out.push(*i),
            Val::Bytes(b) => {
                let mut p = 0;
                while let Some(x) = varint(b, &mut p) {
                    out.push(x);
                }
            }
            _ => {}
        }
    }
    out
}

fn str_of(f: &[(u32, Val)], n: u32) -> Option<String> {
    bytes_of(f, n).map(|b| String::from_utf8_lossy(b).into_owned())
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_int(out: &mut Vec<u8>, n: u32, v: u64) {
    put_varint(out, (n as u64) << 3);
    put_varint(out, v);
}

fn put_bytes(out: &mut Vec<u8>, n: u32, b: &[u8]) {
    put_varint(out, (n as u64) << 3 | 2);
    put_varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

// ---------------------------------------------------------------------------
// The agent's side of the conversation
// ---------------------------------------------------------------------------

const VERB_OPTIONS: u64 = 7;
const RESULT_SUCCESS: u64 = 1;

/// Sent when a client connects.
fn greeting() -> Vec<u8> {
    let mut m = Vec::new();
    put_int(&mut m, 2, VERB_OPTIONS);
    put_bytes(&mut m, 3, b"/");
    put_bytes(&mut m, 4, b"backend");
    m
}

/// `util.Color` (RGBA floats 0-1, or "#rrggbb") to a COLORREF.
fn color(b: &[u8]) -> Option<u32> {
    let f = fields(b);
    if let Some(rgba) = bytes_of(&f, 1) {
        let c = fields(rgba);
        let ch = |n| {
            c.iter()
                .find_map(|(k, v)| match v {
                    Val::F32(x) if *k == n => Some(*x),
                    _ => None,
                })
                .unwrap_or(0.0)
        };
        let to8 = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        return Some(keys::rgb(to8(ch(1)), to8(ch(2)), to8(ch(3))));
    }
    let hex = str_of(&f, 3)?;
    let v = u32::from_str_radix(hex.trim_start_matches('#').get(..6)?, 16).ok()?;
    Some(keys::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Logitech key name for a `Key` of the given `Key.Type`.
fn key_name(kind: u64, code: u32) -> Option<u32> {
    match kind {
        1 => keys::by_hid(code).map(|k| k.logi), // HID usage
        2 => Some(keys::dik_to_logi(code)),      // scan code / key name
        _ => None,                               // macOS / API names
    }
}

/// `Key.Group`: (key name, colour) pairs.
fn key_group(b: &[u8]) -> Vec<(u32, Option<u32>)> {
    let f = fields(b);
    let kind = int_of(&f, 1).unwrap_or(0);
    all_bytes(&f, 2)
        .filter_map(|k| {
            let kf = fields(k);
            let name = key_name(kind, int_of(&kf, 2).unwrap_or(0) as u32)?;
            Some((name, bytes_of(&kf, 1).and_then(color)))
        })
        .collect()
}

/// `lighting.api.Target.Type` list to the SDK's LOGI_DEVICETYPE mask.
fn target_mask(types: &[u64]) -> i32 {
    if types.is_empty() {
        return logi::DEV_ALL;
    }
    types.iter().fold(0, |m, t| {
        m | match t {
            1 => logi::DEV_MONO,
            2 => logi::DEV_RGB,
            3 => logi::DEV_PERKEY,
            _ => 0,
        }
    })
}

/// `lighting_support.Device.Type` to the SDK's target-zone device number.
fn zone_device(t: u64) -> Option<i32> {
    Some(match t {
        256 => logi::ZONE_MOUSE,
        512 => logi::ZONE_KEYBOARD,
        1024 => logi::ZONE_HEADSET,
        2048 => logi::ZONE_SPEAKER,
        8192 => logi::ZONE_MOUSEMAT,
        _ => return None,
    })
}

/// `lighting_support.Zone.Type` (bit flags) to a keyboard zone 0-5.
fn zone_index(t: u64) -> i32 {
    match t {
        8 => 1,
        16 => 2,
        32 => 3,
        64 => 4,
        128 => 5,
        _ => 0,
    }
}

/// Apply one `QueuedMessage`. Returns whether the lights changed.
fn apply_queued(s: &mut LogiState, b: &[u8]) -> bool {
    let f = fields(b);
    for (n, v) in &f {
        let Val::Bytes(body) = v else { continue };
        let mf = fields(body);
        match n {
            // SaveRestore.Targets
            2 => match int_of(&mf, 1) {
                Some(1) => s.save(),
                Some(2) => return s.restore(),
                _ => {}
            },
            // SaveRestore.IndividualKeys
            3 => {
                let op = int_of(&mf, 1);
                let mut changed = false;
                for (name, _) in bytes_of(&mf, 2).map(key_group).unwrap_or_default() {
                    match op {
                        Some(1) => {
                            s.save_key(name);
                        }
                        Some(2) => changed |= s.restore_key(name),
                        _ => {}
                    }
                }
                return changed;
            }
            // GlobalColor
            4 => {
                let Some(c) = bytes_of(&mf, 2).and_then(color) else { continue };
                let saved = s.target;
                s.target = target_mask(&ints_of(&mf, 1));
                s.set_all(c);
                s.target = saved;
                return true;
            }
            // Zone.Target
            5 => {
                let Some(dev) = int_of(&mf, 1).and_then(zone_device) else { continue };
                let mut changed = false;
                for zc in all_bytes(&mf, 3) {
                    let zf = fields(zc);
                    if let Some(c) = bytes_of(&zf, 2).and_then(color) {
                        changed |= s.set_zone(dev, zone_index(int_of(&zf, 1).unwrap_or(0)), c);
                    }
                }
                return changed;
            }
            // Bitmap: packed b<<24 | g<<16 | r<<8 | a per slot
            6 => {
                if let Some(ex) = bytes_of(&mf, 3) {
                    let names: Vec<u32> = key_group(ex).into_iter().map(|(n, _)| n).collect();
                    s.exclude(&names);
                }
                let px = ints_of(&mf, 2);
                s.set_bitmap(|slot| {
                    px.get(slot)
                        .map(|v| keys::rgb((v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8))
                });
                return true;
            }
            // Key.Group
            7 => {
                let mut changed = false;
                for (name, c) in key_group(body) {
                    if let Some(c) = c {
                        changed |= s.set_key(name, c);
                    }
                }
                return changed;
            }
            _ => {}
        }
    }
    false
}

/// One connected game (one DLL instance).
pub struct Client {
    pub state: LogiState,
    pub title: Option<String>,
    /// Lighting changed since the last `take_changed`.
    changed: bool,
    pub active: bool,
    /// Name of the process on the other end, for connections that never register.
    pub peer: Option<String>,
}

impl Client {
    pub fn new() -> Self {
        Self { state: LogiState::default(), title: None, changed: false, active: false, peer: None }
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Handle one request; returns the agent's reply.
    pub fn handle(&mut self, msg: &[u8]) -> Vec<u8> {
        let f = fields(msg);
        let verb = int_of(&f, 2).unwrap_or(0);
        let path = str_of(&f, 3).unwrap_or_default();
        let any = bytes_of(&f, 6);
        let af = any.map(fields).unwrap_or_default();
        let value = bytes_of(&af, 2).unwrap_or_default();
        let mut reply_value: Option<Vec<u8>> = None;
        match path.as_str() {
            "/api/v1/integration/register" => {
                let sf = fields(value);
                let name = str_of(&sf, 3).filter(|n| n.trim().len() > 1);
                let exe = str_of(&sf, 1).and_then(|p| {
                    std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().into_owned())
                });
                self.title = name.or(exe).map(|t| format!("{} (LightSync)", t.trim().trim_end_matches(".exe")));
                log::info!("G HUB stand-in: {} registered", self.title.as_deref().unwrap_or("?"));
                *LAST_TITLE.lock().unwrap() = self.title.clone();
            }
            "/api/v1/integration/activate" => {
                self.active = true;
                let mut v = value.to_vec();
                if bytes_of(&fields(value), 3).is_none() {
                    put_bytes(&mut v, 3, new_uuid().as_bytes());
                }
                reply_value = Some(v);
            }
            "/api/v1/integration/deactivate" => {
                self.active = false;
                self.state.reset();
            }
            "/api/v1/lighting/master_message_update" => {
                // The DLL registers and activates once, then may reconnect
                // and carry on with lighting alone (GTA V does): a lighting
                // update means the game is active, named after the last
                // game that registered.
                if !self.active {
                    self.active = true;
                    if self.title.is_none() {
                        self.title = self.peer.clone().or_else(|| LAST_TITLE.lock().unwrap().clone());
                    }
                }
                let mf = fields(value);
                for q in all_bytes(&mf, 2) {
                    self.changed |= apply_queued(&mut self.state, q);
                }
            }
            _ => {}
        }
        let mut out = Vec::new();
        put_bytes(&mut out, 1, new_uuid().as_bytes());
        put_int(&mut out, 2, verb);
        put_bytes(&mut out, 3, path.as_bytes());
        put_bytes(&mut out, 4, b"backend");
        let mut result = Vec::new();
        put_int(&mut result, 1, RESULT_SUCCESS);
        put_bytes(&mut out, 5, &result);
        if let Some(a) = any {
            match reply_value {
                Some(v) => {
                    let mut na = Vec::new();
                    if let Some(t) = bytes_of(&af, 1) {
                        put_bytes(&mut na, 1, t);
                    }
                    put_bytes(&mut na, 2, &v);
                    put_bytes(&mut out, 6, &na);
                }
                None => put_bytes(&mut out, 6, a),
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// WebSocket (RFC 6455, server side, just what the SDK uses)
// ---------------------------------------------------------------------------

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

pub fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{}258EAFA5-E914-47DA-95CA-C5AB0DC85B11", key.trim()).as_bytes()))
}

fn ws_send(w: &mut impl Write, op: u8, p: &[u8]) -> std::io::Result<()> {
    let mut h = vec![0x80 | op];
    match p.len() {
        n if n < 126 => h.push(n as u8),
        n if n < 65536 => {
            h.push(126);
            h.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            h.push(127);
            h.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    h.extend_from_slice(p);
    w.write_all(&h)
}

/// The next complete message: (opcode, payload).
fn ws_read(r: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut msg = Vec::new();
    let mut first_op = None;
    loop {
        let mut hd = [0u8; 2];
        r.read_exact(&mut hd)?;
        let fin = hd[0] & 0x80 != 0;
        let op = hd[0] & 0x0F;
        let mut len = (hd[1] & 0x7F) as u64;
        if len == 126 {
            let mut b = [0u8; 2];
            r.read_exact(&mut b)?;
            len = u16::from_be_bytes(b) as u64;
        } else if len == 127 {
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            len = u64::from_be_bytes(b);
        }
        if len > 16 << 20 {
            return Err(std::io::Error::other("frame too large"));
        }
        let mut mask = [0u8; 4];
        if hd[1] & 0x80 != 0 {
            r.read_exact(&mut mask)?;
        }
        let mut p = vec![0u8; len as usize];
        r.read_exact(&mut p)?;
        for (i, b) in p.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
        if op >= 8 {
            // Control frames may arrive between fragments.
            return Ok((op, p));
        }
        first_op.get_or_insert(op);
        msg.extend_from_slice(&p);
        if fin {
            return Ok((first_op.unwrap_or(op), msg));
        }
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

pub fn start(hub: SharedHub, port: u16) {
    std::thread::Builder::new()
        .name("ghub".into())
        .spawn(move || {
            let mut warned = false;
            loop {
                match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                    Ok(l) => {
                        hub.lock().unwrap().ghub_status = ServerStatus::Listening(port);
                        log::info!("G HUB stand-in listening on 127.0.0.1:{port}");
                        for stream in l.incoming().flatten() {
                            let hub = hub.clone();
                            std::thread::spawn(move || {
                                if let Err(e) = serve(hub, stream) {
                                    log::debug!("G HUB client: {e}");
                                }
                            });
                        }
                    }
                    Err(e) => {
                        hub.lock().unwrap().ghub_status = ServerStatus::PortBusy(port);
                        if !warned {
                            log::warn!("G HUB port {port} unavailable (is Logitech G HUB running?): {e}");
                            warned = true;
                        }
                        std::thread::sleep(Duration::from_secs(10));
                    }
                }
            }
        })
        .expect("spawn ghub thread");
}

/// With `POLYCHROME_GHUB_TRACE=<file>`, every frame both ways is appended
/// there as hex, for working out what a game sends.
fn trace(conn: u16, dir: &str, p: &[u8]) {
    let Ok(path) = std::env::var("POLYCHROME_GHUB_TRACE") else { return };
    let f = fields(p);
    let path_s = str_of(&f, 3).unwrap_or_default();
    let verb = int_of(&f, 2).unwrap_or(0);
    let hex: String = p.iter().map(|b| format!("{b:02x}")).collect();
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "#{conn} {dir} verb={verb} {path_s} len={} {hex}", p.len());
    }
}

fn serve(hub: SharedHub, stream: TcpStream) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let conn = stream.peer_addr().map(|a| a.port()).unwrap_or(0);
    let mut w = stream.try_clone()?;
    let mut r = BufReader::new(stream);
    let mut key = None;
    let mut protocol = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "sec-websocket-key" => key = Some(v.trim().to_string()),
                "sec-websocket-protocol" => protocol = v.split(',').next().map(|p| p.trim().to_string()),
                _ => {}
            }
        }
    }
    let Some(key) = key else {
        w.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")?;
        return Ok(());
    };
    let mut resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n",
        accept_key(&key)
    );
    if let Some(p) = protocol {
        resp += &format!("Sec-WebSocket-Protocol: {p}\r\n");
    }
    resp += "\r\n";
    w.write_all(resp.as_bytes())?;
    ws_send(&mut w, 2, &greeting())?;

    let mut c = Client::new();
    c.peer = crate::procs::pid_of_tcp_port(conn)
        .and_then(crate::procs::name_of_pid)
        .map(|n| format!("{} (LightSync)", n.trim_end_matches(".exe")));
    let mut session: Option<u64> = None;
    let result = (|| -> std::io::Result<()> {
        loop {
            let (op, p) = ws_read(&mut r)?;
            match op {
                8 => {
                    let _ = ws_send(&mut w, 8, &[]);
                    return Ok(());
                }
                9 => {
                    trace(conn, "<- ping", &p);
                    ws_send(&mut w, 10, &p)?
                }
                1 | 2 => {
                    trace(conn, "<-", &p);
                    let reply = c.handle(&p);
                    trace(conn, "->", &reply);
                    ws_send(&mut w, 2, &reply)?;
                    let mut h = hub.lock().unwrap();
                    if !c.active {
                        if let Some(id) = session.take() {
                            h.close(id);
                        }
                    } else if c.take_changed() {
                        let title = c.title.clone().unwrap_or_else(|| "LightSync game".into());
                        let id = *session.get_or_insert_with(|| {
                            log::info!("G HUB stand-in: {title} connected");
                            h.open(title, Source::Native)
                        });
                        for (kind, frame) in c.state.frames() {
                            h.apply(id, kind, frame);
                        }
                    }
                }
                _ => {}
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
    use chroma_types::{ChromaKind, Frame};

    fn msg(verb: u64, path: &str, type_url: &str, value: &[u8]) -> Vec<u8> {
        let mut any = Vec::new();
        put_bytes(&mut any, 1, type_url.as_bytes());
        put_bytes(&mut any, 2, value);
        let mut m = Vec::new();
        put_int(&mut m, 2, verb);
        put_bytes(&mut m, 3, path.as_bytes());
        put_bytes(&mut m, 6, &any);
        m
    }

    fn rgba(r: f32, g: f32, b: f32) -> Vec<u8> {
        let mut c = Vec::new();
        for (n, x) in [(1u32, r), (2, g), (3, b), (4, 1.0)] {
            put_varint(&mut c, (n as u64) << 3 | 5);
            c.extend_from_slice(&x.to_le_bytes());
        }
        let mut color = Vec::new();
        put_bytes(&mut color, 1, &c);
        color
    }

    fn update(queue: &[Vec<u8>]) -> Vec<u8> {
        let mut v = Vec::new();
        for q in queue {
            put_bytes(&mut v, 2, q);
        }
        msg(2, "/api/v1/lighting/master_message_update", "x/MasterUpdateMessage", &v)
    }

    fn kb(c: &Client) -> Vec<u32> {
        c.state
            .frames()
            .into_iter()
            .find_map(|(k, f)| match f {
                Frame::Colors(v) if k == ChromaKind::Keyboard => Some(v),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn handshake_key() {
        // RFC 6455's example.
        assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn session_and_lighting() {
        let mut c = Client::new();
        let mut reg = Vec::new();
        put_bytes(&mut reg, 1, br"C:\Games\GTA5_Enhanced.exe");
        put_bytes(&mut reg, 3, b"G");
        c.handle(&msg(2, "/api/v1/integration/register", "x/SDKIntegration", &reg));
        assert_eq!(c.title.as_deref(), Some("GTA5_Enhanced (LightSync)"));

        let mut inst = Vec::new();
        put_bytes(&mut inst, 1, b"c3f5856e0cdff4ab");
        let reply = c.handle(&msg(2, "/api/v1/integration/activate", "x/InstanceInfo", &inst));
        assert!(c.active);
        // The reply carries SUCCESS and an instance id.
        let rf = fields(&reply);
        assert_eq!(int_of(&fields(bytes_of(&rf, 5).unwrap()), 1), Some(RESULT_SUCCESS));
        let val = bytes_of(&fields(bytes_of(&rf, 6).unwrap()), 2).unwrap().to_vec();
        assert!(bytes_of(&fields(&val), 3).is_some());

        // Global colour, as LogiLedSetLighting(100, 50, 0) sends it.
        let mut g = Vec::new();
        put_bytes(&mut g, 1, &[1, 2, 3]);
        put_bytes(&mut g, 2, &rgba(1.0, 0.5, 0.0));
        let mut q = Vec::new();
        put_int(&mut q, 1, 2);
        put_bytes(&mut q, 4, &g);
        c.handle(&update(&[q]));
        assert!(c.take_changed());
        assert!(kb(&c).iter().all(|x| *x == keys::rgb(255, 128, 0)));

        // Key group: scan code 0x1E (A) red.
        let mut key = Vec::new();
        put_bytes(&mut key, 1, &rgba(1.0, 0.0, 0.0));
        put_int(&mut key, 2, 0x1E);
        let mut grp = Vec::new();
        put_int(&mut grp, 1, 2);
        put_bytes(&mut grp, 2, &key);
        let mut q = Vec::new();
        put_bytes(&mut q, 7, &grp);
        c.handle(&update(&[q]));
        assert_eq!(kb(&c)[3 * 22 + 2], keys::rgb(255, 0, 0));

        // Bitmap: slot 0 (Esc) blue, as b<<24 | g<<16 | r<<8 | a.
        let mut px = Vec::new();
        put_varint(&mut px, 0xFF0000FF);
        for _ in 1..126 {
            put_varint(&mut px, 0x00FF00FF);
        }
        let mut bmp = Vec::new();
        put_bytes(&mut bmp, 2, &px);
        let mut q = Vec::new();
        put_bytes(&mut q, 6, &bmp);
        c.handle(&update(&[q.clone()]));
        let k = kb(&c);
        assert_eq!(k[1], keys::rgb(0, 0, 255));
        assert_eq!(k[3 * 22 + 2], keys::rgb(0, 255, 0));

        // Mouse zone.
        let mut zc = Vec::new();
        put_int(&mut zc, 1, 2);
        put_bytes(&mut zc, 2, &rgba(0.0, 0.0, 1.0));
        let mut zt = Vec::new();
        put_int(&mut zt, 1, 256);
        put_int(&mut zt, 2, 2);
        put_bytes(&mut zt, 3, &zc);
        let mut q = Vec::new();
        put_bytes(&mut q, 5, &zt);
        c.handle(&update(&[q.clone()]));
        let mouse = c.state.frames().into_iter().find(|(k, _)| *k == ChromaKind::Mouse).unwrap().1;
        assert!(matches!(mouse, Frame::Colors(v) if v[0] == keys::rgb(0, 0, 255)));

        c.handle(&msg(2, "/api/v1/integration/deactivate", "x/InstanceInfo", &inst));
        assert!(!c.active);

        // A reconnect that goes straight to lighting still counts.
        let mut c2 = Client::new();
        c2.handle(&update(&[q]));
        assert!(c2.active && c2.take_changed());
        assert!(c2.title.as_deref().is_some_and(|t| t.ends_with("(LightSync)")));
    }
}

