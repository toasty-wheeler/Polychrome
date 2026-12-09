//! Stands in for iCUE on its named pipes, so games with Corsair CUE SDK 2/3
//! lighting send it to Polychrome with their own, unchanged `CUESDK*.dll`.
//! Nothing is installed per game.
//!
//! How a game's SDK DLL reaches iCUE (from public protocol notes, e.g. the
//! iCUE-ReverseEngineer project used by Aurora, and the GUID in Corsair's DLL):
//! - It opens three pipes, `\\.\pipe\CorsairUtilityEngine\{4A48E328-...}_in`,
//!   `_out` and `_callback`, sends `:pid:<pid>` on `_in`, and reads back the
//!   base name of its own three pipes (`\\.\pipe\:pid:<pid>\{guid}` + `_in`,
//!   `_out`, `_callback`) on `_out`.
//! - On its own pipes it sends requests on `_in` and reads each reply on
//!   `_out`. Every message is a 4-byte little-endian length, then UTF-8 JSON
//!   ending in a NUL: `{"method":"...","params":{...}}`.
//! - LED colours come as text, `"id,r,g,b#id,r,g,b"`, with CUE SDK 3 LED ids.
//!
//! iCUE itself owns these pipes while it runs; then Polychrome stands aside
//! and tries again every few seconds.

use chroma_types::{cue3, ChromaKind, Frame};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_GENERIC_READ,
    FILE_GENERIC_WRITE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

/// The bootstrap pipes' folder, as Corsair's SDK DLL names it.
pub const ICUE_PIPES: &str = r"CorsairUtilityEngine\{4A48E328-2134-4D19-B31F-764ADEFB844C}";

/// What the server tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A game finished the handshake.
    Open { pid: u32, title: String },
    Frames { pid: u32, frames: Vec<(ChromaKind, Frame)> },
    /// The game gave its lighting back (it keeps its connection).
    Release { pid: u32 },
    Close { pid: u32 },
}

pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Off,
    Listening,
    /// iCUE (or another program) holds the pipes.
    Busy,
}

/// The running server; dropping it doesn't stop it, `stop()` does.
pub struct Server {
    stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<Status>>,
    pub games: Arc<Mutex<Vec<(u32, String)>>>,
    prefix: String,
}

const WAIT: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Pipes
// ---------------------------------------------------------------------------

struct Pipe(HANDLE);
unsafe impl Send for Pipe {}
unsafe impl Sync for Pipe {}

impl Drop for Pipe {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn full_name(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// Pipes for the signed-in user (games run as them), SYSTEM and admins, so a
/// game can reach them even when Polychrome runs elevated.
fn security() -> *mut SECURITY_ATTRIBUTES {
    struct Sa(SECURITY_ATTRIBUTES);
    unsafe impl Send for Sa {}
    unsafe impl Sync for Sa {}
    static SA: std::sync::OnceLock<Option<Box<Sa>>> = std::sync::OnceLock::new();
    let sa = SA.get_or_init(|| unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let sddl = wide("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;GRGW;;;IU)");
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut sd, std::ptr::null_mut()) == 0 {
            return None;
        }
        Some(Box::new(Sa(SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        })))
    });
    match sa {
        Some(b) => &b.0 as *const SECURITY_ATTRIBUTES as *mut _,
        None => std::ptr::null_mut(),
    }
}

impl Pipe {
    /// A server instance of `\\.\pipe\<name>`. `first` fails if anyone else
    /// already has the name.
    fn create(name: &str, inbound: bool, first: bool) -> io::Result<Pipe> {
        let mut mode = if inbound { PIPE_ACCESS_INBOUND } else { PIPE_ACCESS_OUTBOUND };
        if first {
            mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let w = wide(&full_name(name));
        let h = unsafe {
            CreateNamedPipeW(
                w.as_ptr(),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                security(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Pipe(h))
    }

    /// Wait for a client.
    fn accept(&self) -> io::Result<()> {
        if unsafe { ConnectNamedPipe(self.0, std::ptr::null_mut()) } != 0 {
            return Ok(());
        }
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn client_pid(&self) -> Option<u32> {
        let mut pid = 0;
        (unsafe { GetNamedPipeClientProcessId(self.0, &mut pid) } != 0).then_some(pid)
    }

    fn read_exact(&self, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let mut n = 0u32;
            let ok = unsafe { ReadFile(self.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) };
            if ok == 0 || n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "pipe closed"));
            }
            buf = &mut buf[n as usize..];
        }
        Ok(())
    }

    fn write_all(&self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let mut n = 0u32;
            let ok = unsafe { WriteFile(self.0, buf.as_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) };
            if ok == 0 || n == 0 {
                return Err(io::Error::last_os_error());
            }
            buf = &buf[n as usize..];
        }
        Ok(())
    }

    /// One message: 4-byte length, then text ending in a NUL.
    fn read_msg(&self) -> io::Result<String> {
        let mut len = [0u8; 4];
        loop {
            self.read_exact(&mut len)?;
            if u32::from_le_bytes(len) != 0 {
                break;
            }
        }
        let n = u32::from_le_bytes(len) as usize;
        if n > 16 << 20 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "message too long"));
        }
        let mut b = vec![0u8; n];
        self.read_exact(&mut b)?;
        while b.last() == Some(&0) {
            b.pop();
        }
        Ok(String::from_utf8_lossy(&b).into_owned())
    }

    fn write_msg(&self, s: &str) -> io::Result<()> {
        let mut b = Vec::with_capacity(s.len() + 5);
        b.extend_from_slice(&(s.len() as u32 + 1).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
        b.push(0);
        // One write, so the game never sees half a message.
        self.write_all(&b)
    }
}

/// Unblock a thread waiting in `accept` by connecting to its pipe.
fn poke(name: &str, inbound: bool) {
    let w = wide(&full_name(name));
    let access = if inbound { FILE_GENERIC_WRITE } else { FILE_GENERIC_READ };
    let h = unsafe { CreateFileW(w.as_ptr(), access, 0, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
    if h != INVALID_HANDLE_VALUE {
        unsafe { CloseHandle(h) };
    }
}

/// A slot another thread fills with a connected pipe.
#[derive(Default)]
struct Slot {
    pipe: Mutex<Option<Arc<Pipe>>>,
    ready: Condvar,
}

impl Slot {
    fn put(&self, p: Pipe) {
        *self.pipe.lock().unwrap() = Some(Arc::new(p));
        self.ready.notify_all();
    }
    fn wait(&self, t: Duration) -> Option<Arc<Pipe>> {
        let g = self.pipe.lock().unwrap();
        let (g, _) = self.ready.wait_timeout_while(g, t, |p| p.is_none()).unwrap();
        g.clone()
    }
}

/// Bootstrap `_out` / `_callback` connections waiting for their game's
/// `:pid:` message, by client process id.
#[derive(Default)]
struct Pending {
    pipes: Mutex<HashMap<(u32, bool), Vec<Pipe>>>,
    ready: Condvar,
}

impl Pending {
    fn put(&self, pid: u32, callback: bool, p: Pipe) {
        self.pipes.lock().unwrap().entry((pid, callback)).or_default().push(p);
        self.ready.notify_all();
    }
    fn take(&self, pid: u32, callback: bool, t: Duration) -> Option<Pipe> {
        let deadline = Instant::now() + t;
        let mut g = self.pipes.lock().unwrap();
        loop {
            if let Some(v) = g.get_mut(&(pid, callback)) {
                if !v.is_empty() {
                    return Some(v.remove(0));
                }
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            g = self.ready.wait_timeout(g, left).unwrap().0;
        }
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

/// Start answering on the iCUE pipes (`prefix` is [`ICUE_PIPES`] outside tests).
pub fn start(prefix: &str, sink: Sink) -> Server {
    let srv = Server {
        stop: Arc::new(AtomicBool::new(false)),
        status: Arc::default(),
        games: Arc::default(),
        prefix: prefix.to_string(),
    };
    let (stop, status, games, prefix) = (srv.stop.clone(), srv.status.clone(), srv.games.clone(), srv.prefix.clone());
    std::thread::Builder::new()
        .name("icue-pipes".into())
        .spawn(move || run(prefix, sink, stop, status, games))
        .expect("spawn icue thread");
    srv
}

impl Server {
    /// Stop taking new games and free the pipe names (games already connected
    /// keep going until they quit).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if *self.status.lock().unwrap() == Status::Listening {
            poke(&format!("{}_in", self.prefix), true);
            poke(&format!("{}_out", self.prefix), false);
            poke(&format!("{}_callback", self.prefix), false);
        }
    }
}

fn run(prefix: String, sink: Sink, stop: Arc<AtomicBool>, status: Arc<Mutex<Status>>, games: Arc<Mutex<Vec<(u32, String)>>>) {
    let names = [format!("{prefix}_in"), format!("{prefix}_out"), format!("{prefix}_callback")];
    let mut warned = false;
    while !stop.load(Ordering::SeqCst) {
        // Claim all three names first; if iCUE has them, wait.
        let first: io::Result<Vec<Pipe>> = names.iter().enumerate().map(|(i, n)| Pipe::create(n, i == 0, true)).collect();
        let first = match first {
            Ok(p) => p,
            Err(e) => {
                if !warned {
                    log::info!("iCUE pipes are in use ({e}); is iCUE running? Trying again every {}s", RETRY.as_secs());
                    warned = true;
                }
                *status.lock().unwrap() = Status::Busy;
                std::thread::sleep(RETRY);
                continue;
            }
        };
        *status.lock().unwrap() = Status::Listening;
        log::info!("answering iCUE games on \\\\.\\pipe\\{prefix}");
        let pending = Arc::new(Pending::default());
        let mut threads = Vec::new();
        for (i, (name, pipe)) in names.iter().cloned().zip(first).enumerate() {
            let (stop, pending, sink, games) = (stop.clone(), pending.clone(), sink.clone(), games.clone());
            threads.push(std::thread::spawn(move || {
                let mut next = Some(pipe);
                while let Some(p) = next.take() {
                    let ok = p.accept().is_ok();
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    // Next instance before handling this one, so the next game can connect.
                    next = Pipe::create(&name, i == 0, false).ok();
                    if !ok {
                        continue;
                    }
                    match i {
                        0 => {
                            let (pending, sink, games) = (pending.clone(), sink.clone(), games.clone());
                            std::thread::spawn(move || bootstrap(p, pending, sink, games));
                        }
                        _ => match p.client_pid() {
                            Some(pid) => pending.put(pid, i == 2, p),
                            None => drop(p),
                        },
                    }
                }
            }));
        }
        for t in threads {
            let _ = t.join();
        }
    }
    *status.lock().unwrap() = Status::Off;
    log::info!("stopped answering iCUE games");
}

fn parse_pid(msg: &str) -> Option<u32> {
    msg.trim().strip_prefix(":pid:")?.trim().parse().ok()
}

fn random_guid() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut x = t as u64 ^ ((std::process::id() as u64) << 32) ^ 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let (a, b) = (next(), next());
    format!(
        "{{{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}}}",
        a as u32,
        (a >> 32) as u16,
        (a >> 48) as u16 & 0xFFF,
        (b as u16 & 0x3FFF) | 0x8000,
        b >> 16 & 0xFFFF_FFFF_FFFF
    )
}

/// A game opened the bootstrap pipes: give it pipes of its own and serve it.
fn bootstrap(boot_in: Pipe, pending: Arc<Pending>, sink: Sink, games: Arc<Mutex<Vec<(u32, String)>>>) {
    let Ok(msg) = boot_in.read_msg() else { return };
    let Some(pid) = parse_pid(&msg).or_else(|| boot_in.client_pid()) else {
        log::debug!("iCUE: unexpected first message {msg:?}");
        return;
    };
    let Some(boot_out) = pending.take(pid, false, WAIT) else {
        log::debug!("iCUE: game {pid} never opened the reply pipe");
        return;
    };
    let base = format!(":pid:{pid}\\{}", random_guid());
    let made = (|| -> io::Result<[Pipe; 3]> {
        Ok([
            Pipe::create(&format!("{base}_in"), true, true)?,
            Pipe::create(&format!("{base}_out"), false, true)?,
            Pipe::create(&format!("{base}_callback"), false, true)?,
        ])
    })();
    let [g_in, g_out, g_cb] = match made {
        Ok(p) => p,
        Err(e) => {
            log::warn!("iCUE: could not open pipes for game {pid}: {e}");
            return;
        }
    };
    let out = Arc::new(Slot::default());
    let cb = Arc::new(Slot::default());
    for (pipe, slot) in [(g_out, out.clone()), (g_cb, cb.clone())] {
        std::thread::spawn(move || {
            if pipe.accept().is_ok() {
                slot.put(pipe);
            }
        });
    }
    if boot_out.write_msg(&full_name(&base)).is_err() {
        return;
    }
    // The callback pipe from bootstrap isn't used for anything we send, but the
    // game expects it to stay open while it's connected.
    let boot_cb = pending.take(pid, true, Duration::from_millis(500));
    if g_in.accept().is_err() {
        return;
    }
    let title = game_title(pid);
    let mut game = Game { pid, colors: HashMap::new(), touched: Vec::new(), open: false, title, sink: sink.clone() };
    loop {
        let Ok(req) = g_in.read_msg() else { break };
        let reply = game.handle(&req);
        if game.open && !games.lock().unwrap().iter().any(|(p, _)| *p == pid) {
            games.lock().unwrap().push((pid, game.title.clone()));
        }
        let Some(o) = out.wait(WAIT) else {
            log::debug!("iCUE: game {pid} never opened its reply pipe");
            break;
        };
        if o.write_msg(&reply).is_err() {
            break;
        }
    }
    if game.open {
        sink(Event::Close { pid });
    }
    games.lock().unwrap().retain(|(p, _)| *p != pid);
    drop((boot_out, boot_cb, cb));
}

/// "game (iCUE)" from the game's exe name.
fn game_title(pid: u32) -> String {
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut name = None;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                let p = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                name = p.file_stem().map(|s| s.to_string_lossy().into_owned());
            }
            CloseHandle(h);
        }
    }
    format!("{} (iCUE)", name.unwrap_or_else(|| format!("Game {pid}")))
}

struct Game {
    pid: u32,
    colors: HashMap<i32, (u8, u8, u8)>,
    touched: Vec<ChromaKind>,
    open: bool,
    title: String,
    sink: Sink,
}

const OK: &str = r#"{"result":true,"errorCode":0}"#;

impl Game {
    fn handle(&mut self, req: &str) -> String {
        let v: Value = serde_json::from_str(req).unwrap_or(Value::Null);
        let method = v["method"].as_str().unwrap_or("");
        #[cfg(test)]
        if std::env::var_os("POLYCHROME_ICUE_TRACE").is_some() {
            eprintln!("game> {req}");
        }
        let p = &v["params"];
        log::debug!("iCUE game {}: {method}", self.pid);
        match method {
            // Corsair's spelling.
            "CorsiarHandshakeMethod" | "CorsairHandshakeMethod" => {
                if !self.open {
                    self.open = true;
                    (self.sink)(Event::Open { pid: self.pid, title: self.title.clone() });
                }
                json!({"serverProtocolVersion": 16, "serverVersion": "5.30.90", "breakingChanges": false}).to_string()
            }
            "CorsairGetDeviceCount" => json!({"result": cue3::DEVICES.len()}).to_string(),
            "CorsairGetDeviceInfo" => {
                let i = p["deviceIndex"].as_u64().unwrap_or(0) as usize;
                match cue3::DEVICES.get(i) {
                    Some(d) => json!({"result": {
                        "type": d.ty,
                        "ledsCount": cue3::leds_of(i).len(),
                        "logicalLayout": d.logical_layout,
                        "physicalLayout": d.physical_layout,
                        "model": d.model,
                        "deviceId": d.id,
                        "capsMask": 1,
                    }})
                    .to_string(),
                    None => r#"{"errorCode":5}"#.into(),
                }
            }
            "CorsairGetLedPositions" => leds_json(0),
            "CorsairGetLedPositionsByDeviceIndex" => {
                let i = p["deviceIndex"].as_u64().unwrap_or(0) as usize;
                if i < cue3::DEVICES.len() {
                    leds_json(i)
                } else {
                    r#"{"errorCode":5}"#.into()
                }
            }
            "CorsairSetLedsColors" => {
                if let Some(s) = p["ledsColors"].as_str() {
                    self.set(s);
                }
                self.flush();
                OK.into()
            }
            "CorsairSetLedsColorsFlushBuffer" => {
                for d in p["ledsColorsByDeviceIndex"].as_array().into_iter().flatten() {
                    if let Some(s) = d["ledColors"].as_str().or_else(|| d["ledsColors"].as_str()) {
                        self.set(s);
                    }
                }
                self.flush();
                OK.into()
            }
            "CorsiarReleaseControlMethod" | "CorsairReleaseControlMethod" => {
                self.colors.clear();
                self.touched.clear();
                (self.sink)(Event::Release { pid: self.pid });
                OK.into()
            }
            // Access mode, layer priority, events: nothing to do.
            _ => OK.into(),
        }
    }

    fn set(&mut self, s: &str) {
        for (id, rgb) in parse_colors(s) {
            self.colors.insert(id, rgb);
        }
    }

    fn flush(&mut self) {
        let frames = cue3::frames(&self.colors);
        if frames.is_empty() {
            return;
        }
        for (k, _) in &frames {
            if !self.touched.contains(k) {
                self.touched.push(*k);
            }
        }
        (self.sink)(Event::Frames { pid: self.pid, frames });
    }
}

fn leds_json(dev: usize) -> String {
    let leds: Vec<Value> = cue3::leds_of(dev)
        .iter()
        .map(|l| json!({"ledId": l.id, "top": l.top, "left": l.left, "height": l.height, "width": l.width}))
        .collect();
    json!({ "result": leds }).to_string()
}

/// `"id,r,g,b#id,r,g,b"` -> (id, rgb); bad entries are skipped.
fn parse_colors(s: &str) -> Vec<(i32, (u8, u8, u8))> {
    s.split('#')
        .filter_map(|e| {
            let mut it = e.split(',').map(|v| v.trim().parse::<i64>().ok());
            let id = it.next()??;
            let mut c = || it.next().flatten().map(|v| v.clamp(0, 255) as u8);
            Some((id as i32, (c()?, c()?, c()?)))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The app's server
// ---------------------------------------------------------------------------

struct Control {
    sink: Sink,
    server: Option<Server>,
}

static CONTROL: Mutex<Option<Control>> = Mutex::new(None);

/// Games' lighting goes to the hub like a bridge DLL's.
fn hub_sink(hub: crate::sdk::SharedHub) -> Sink {
    let ids: Mutex<HashMap<u32, (u64, Vec<ChromaKind>)>> = Mutex::default();
    Arc::new(move |e| {
        let mut ids = ids.lock().unwrap();
        let mut h = hub.lock().unwrap();
        match e {
            Event::Open { pid, title } => {
                let id = h.open(title, crate::sdk::Source::Native);
                ids.insert(pid, (id, Vec::new()));
            }
            Event::Frames { pid, frames } => {
                if let Some((id, kinds)) = ids.get_mut(&pid) {
                    for (k, f) in frames {
                        if !kinds.contains(&k) {
                            kinds.push(k);
                        }
                        h.apply(*id, k, f);
                    }
                }
            }
            Event::Release { pid } => {
                if let Some((id, kinds)) = ids.get_mut(&pid) {
                    for k in kinds.drain(..) {
                        h.apply(*id, k, Frame::Release);
                    }
                }
            }
            Event::Close { pid } => {
                if let Some((id, _)) = ids.remove(&pid) {
                    h.close(id);
                }
            }
        }
    })
}

/// Called once at startup.
pub fn init(hub: crate::sdk::SharedHub, enabled: bool) {
    *CONTROL.lock().unwrap() = Some(Control { sink: hub_sink(hub), server: None });
    set_enabled(enabled);
}

/// Start or stop answering on the iCUE pipes.
pub fn set_enabled(on: bool) {
    let mut c = CONTROL.lock().unwrap();
    let Some(c) = c.as_mut() else { return };
    match (on, c.server.is_some()) {
        (true, false) => c.server = Some(start(ICUE_PIPES, c.sink.clone())),
        (false, true) => {
            if let Some(s) = c.server.take() {
                s.stop();
            }
        }
        _ => {}
    }
}

/// For the Games tab: the server's state and the games connected now.
pub fn status() -> (Status, Vec<String>) {
    let c = CONTROL.lock().unwrap();
    match c.as_ref().and_then(|c| c.server.as_ref()) {
        Some(s) => (*s.status.lock().unwrap(), s.games.lock().unwrap().iter().map(|(_, t)| t.clone()).collect()),
        None => (Status::Off, Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn colour_text() {
        assert_eq!(parse_colors("38,255,0,0#149,0,0,255"), vec![(38, (255, 0, 0)), (149, (0, 0, 255))]);
        assert_eq!(parse_colors("1,2,3#x#5,300,-4,9"), vec![(5, (255, 0, 9))]);
        assert_eq!(parse_pid(":pid:1234"), Some(1234));
        let g = random_guid();
        assert_eq!(g.len(), 38);
        assert!(g.starts_with('{') && g.ends_with('}'));
    }

    /// A client doing what Corsair's DLL does.
    struct Client(HANDLE);
    impl Client {
        fn open(name: &str, write: bool) -> Client {
            let w = wide(&full_name(name));
            let access = if write { FILE_GENERIC_WRITE } else { FILE_GENERIC_READ };
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let h = unsafe { CreateFileW(w.as_ptr(), access, 0, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
                if h != INVALID_HANDLE_VALUE {
                    return Client(h);
                }
                assert!(Instant::now() < deadline, "could not open {name}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        fn pipe(&self) -> std::mem::ManuallyDrop<Pipe> {
            std::mem::ManuallyDrop::new(Pipe(self.0))
        }
    }
    impl Drop for Client {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    #[test]
    fn game_session_over_pipes() {
        let prefix = format!(r"PolychromeTest\icue-{}", std::process::id());
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let srv = start(&prefix, Arc::new(move |e| tx.lock().unwrap().send(e).unwrap()));

        let b_out = Client::open(&format!("{prefix}_out"), false);
        let b_cb = Client::open(&format!("{prefix}_callback"), false);
        let b_in = Client::open(&format!("{prefix}_in"), true);
        let me = std::process::id();
        b_in.pipe().write_msg(&format!(":pid:{me}")).unwrap();
        let base = b_out.pipe().read_msg().unwrap();
        assert!(base.starts_with(&format!(r"\\.\pipe\:pid:{me}\{{")), "{base}");
        let base = base.trim_start_matches(r"\\.\pipe\");

        let g_out = Client::open(&format!("{base}_out"), false);
        let _g_cb = Client::open(&format!("{base}_callback"), false);
        let g_in = Client::open(&format!("{base}_in"), true);
        let call = |m: &str| -> Value {
            g_in.pipe().write_msg(m).unwrap();
            serde_json::from_str(&g_out.pipe().read_msg().unwrap()).unwrap()
        };
        let hs = call(r#"{"method":"CorsiarHandshakeMethod","params":{"sdkProtocolVersion":16}}"#);
        assert_eq!(hs["serverProtocolVersion"], 16);
        assert!(matches!(rx.recv_timeout(WAIT).unwrap(), Event::Open { pid, .. } if pid == me));
        assert_eq!(call(r#"{"method":"CorsairGetDeviceCount"}"#)["result"], 4);
        assert_eq!(call(r#"{"method":"CorsairGetDeviceInfo","params":{"deviceIndex":0}}"#)["result"]["type"], 2);
        let leds = call(r#"{"method":"CorsairGetLedPositionsByDeviceIndex","params":{"deviceIndex":1}}"#);
        assert_eq!(leds["result"].as_array().unwrap().len(), 4);
        let ok = call(r#"{"method":"CorsairSetLedsColors","params":{"ledsColors":"38,255,0,0"}}"#);
        assert_eq!(ok["errorCode"], 0);
        match rx.recv_timeout(WAIT).unwrap() {
            Event::Frames { frames, .. } => assert_eq!(frames[0].0, ChromaKind::Keyboard),
            e => panic!("{e:?}"),
        }
        let ok = call(r#"{"method":"CorsairSetLedsColorsFlushBuffer","params":{"ledsColorsByDeviceIndex":[{"deviceIndex":1,"ledColors":"149,0,0,255"}]}}"#);
        assert_eq!(ok["result"], true);
        match rx.recv_timeout(WAIT).unwrap() {
            Event::Frames { frames, .. } => assert!(frames.iter().any(|(k, _)| *k == ChromaKind::Mouse)),
            e => panic!("{e:?}"),
        }
        drop(g_in);
        assert!(matches!(rx.recv_timeout(WAIT).unwrap(), Event::Close { pid } if pid == me));
        drop((b_in, b_out, b_cb));
        srv.stop();
        let deadline = Instant::now() + WAIT;
        while *srv.status.lock().unwrap() != Status::Off {
            assert!(Instant::now() < deadline, "server didn't stop");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Corsair's own SDK DLL against this server: set POLYCHROME_CUESDK_DLL to a
/// CUESDK.x64_2019.dll from Corsair's SDK (not shipped here) and run with
/// `--ignored --nocapture` (POLYCHROME_ICUE_TRACE=1 prints each request).
/// iCUE and Polychrome must not be running.
#[cfg(test)]
mod real_dll {
    use super::*;
    use core::ffi::{c_char, c_void};
    use std::sync::mpsc;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    #[repr(C)]
    struct ProtocolDetails {
        sdk_version: *const c_char,
        server_version: *const c_char,
        sdk_protocol: i32,
        server_protocol: i32,
        breaking_changes: bool,
    }
    #[repr(C)]
    struct DeviceInfo {
        ty: i32,
        model: *const c_char,
        physical_layout: i32,
        logical_layout: i32,
        caps: i32,
        leds_count: i32,
        channels_count: i32,
        channels: *mut c_void,
        device_id: *const c_char,
    }
    #[repr(C)]
    struct LedPosition {
        id: i32,
        top: f64,
        left: f64,
        height: f64,
        width: f64,
    }
    #[repr(C)]
    struct LedPositions {
        count: i32,
        list: *const LedPosition,
    }
    #[repr(C)]
    struct LedColor {
        id: i32,
        r: i32,
        g: i32,
        b: i32,
    }

    unsafe fn s(p: *const c_char) -> String {
        if p.is_null() {
            "(null)".into()
        } else {
            core::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }

    #[test]
    #[ignore]
    fn corsair_dll_talks_to_us() {
        let Some(path) = std::env::var_os("POLYCHROME_CUESDK_DLL") else { return };
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let srv = start(ICUE_PIPES, Arc::new(move |e| tx.lock().unwrap().send(e).unwrap()));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*srv.status.lock().unwrap(), Status::Listening, "is iCUE or Polychrome running?");
        let w: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
        unsafe {
            let h = LoadLibraryW(w.as_ptr());
            assert!(!h.is_null(), "load failed");
            let get = |n: &str| GetProcAddress(h, format!("{n}\0").as_ptr()).unwrap_or_else(|| panic!("no {n}"));
            let handshake: unsafe extern "C" fn() -> ProtocolDetails = std::mem::transmute(get("CorsairPerformProtocolHandshake"));
            let last_error: unsafe extern "C" fn() -> i32 = std::mem::transmute(get("CorsairGetLastError"));
            let request: unsafe extern "C" fn(i32) -> bool = std::mem::transmute(get("CorsairRequestControl"));
            let count: unsafe extern "C" fn() -> i32 = std::mem::transmute(get("CorsairGetDeviceCount"));
            let info: unsafe extern "C" fn(i32) -> *const DeviceInfo = std::mem::transmute(get("CorsairGetDeviceInfo"));
            let positions: unsafe extern "C" fn(i32) -> *const LedPositions =
                std::mem::transmute(get("CorsairGetLedPositionsByDeviceIndex"));
            let set: unsafe extern "C" fn(i32, *const LedColor) -> bool = std::mem::transmute(get("CorsairSetLedsColors"));
            let buffer: unsafe extern "C" fn(i32, i32, *const LedColor) -> bool =
                std::mem::transmute(get("CorsairSetLedsColorsBufferByDeviceIndex"));
            let flush: unsafe extern "C" fn() -> bool = std::mem::transmute(get("CorsairSetLedsColorsFlushBuffer"));
            let release: unsafe extern "C" fn(i32) -> bool = std::mem::transmute(get("CorsairReleaseControl"));

            let d = handshake();
            eprintln!(
                "handshake: sdk {} server {} protocol {}/{} breaking {} error {}",
                s(d.sdk_version), s(d.server_version), d.sdk_protocol, d.server_protocol, d.breaking_changes, last_error()
            );
            assert_eq!(last_error(), 0);
            assert_eq!(d.server_protocol, 16);
            assert!(matches!(rx.recv_timeout(WAIT), Ok(Event::Open { .. })));
            eprintln!("request control: {} (error {})", request(0), last_error());
            let n = count();
            eprintln!("devices: {n}");
            assert_eq!(n, 4);
            for i in 0..n {
                let di = &*info(i);
                let p = positions(i);
                let leds = if p.is_null() { -1 } else { (*p).count };
                eprintln!("  {i}: type {} {} id {} leds {} positions {leds}", di.ty, s(di.model), s(di.device_id), di.leds_count);
            }
            let kb = &*positions(0);
            assert!(kb.count > 100);
            let first = (*kb.list).id;
            assert!(set(1, &LedColor { id: first, r: 255, g: 0, b: 0 }), "set error {}", last_error());
            match rx.recv_timeout(WAIT) {
                Ok(Event::Frames { frames, .. }) => assert_eq!(frames[0].0, ChromaKind::Keyboard),
                e => panic!("{e:?}"),
            }
            assert!(buffer(1, 1, &LedColor { id: 149, r: 0, g: 0, b: 255 }));
            assert!(flush(), "flush error {}", last_error());
            match rx.recv_timeout(WAIT) {
                Ok(Event::Frames { frames, .. }) => assert!(frames.iter().any(|(k, _)| *k == ChromaKind::Mouse)),
                e => panic!("{e:?}"),
            }
            eprintln!("release: {}", release(0));
        }
        srv.stop();
    }
}
