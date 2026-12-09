//! Drop-in replacement for Razer's `RzChromaSDK64.dll` / `RzChromaSDK.dll`.
//!
//! Games load this DLL and call the regular Chroma SDK C API. Every effect is
//! turned into a whole-device colour frame and sent over loopback TCP to the
//! Polychrome app, which maps it onto the real devices.
//!
//! The app does not have to be running: calls always succeed, frames are
//! dropped while it is unreachable, and the bridge reconnects every 2 s.
#![allow(non_snake_case, clippy::missing_safety_doc)]

use chroma_types::{
    fit_grid, mouse_rzled_cell, overlay_keys, solid, BridgeMsg, ChromaKind, Frame, BRIDGE_PORT,
};
use std::collections::HashMap;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type RZRESULT = i32;
const RZRESULT_SUCCESS: RZRESULT = 0;
const RZRESULT_INVALID_PARAMETER: RZRESULT = 87;
const RZRESULT_NOT_FOUND: RZRESULT = 1168;

/// Marker so the app can tell its own DLL from Razer's before deleting one.
#[used]
#[no_mangle]
pub static POLYCHROME_BRIDGE_MARKER: [u8; 24] = *b"PolychromeBridge-v1\0\0\0\0\0";

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct GUID {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

#[repr(C)]
pub struct DeviceInfo {
    device_type: i32,
    connected: u32,
}

#[repr(C)]
pub struct AppInfo {
    title: [u16; 256],
    description: [u16; 1024],
    author_name: [u16; 256],
    author_contact: [u16; 256],
    supported_device: u32,
    category: u32,
}

struct State {
    title: String,
    conn: Option<TcpStream>,
    last_attempt: Option<Instant>,
    effects: HashMap<GUID, Vec<(ChromaKind, Frame)>>,
    counter: u64,
    /// Last frame per kind, resent after a reconnect.
    current: HashMap<ChromaKind, Frame>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| {
        let title = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Chroma app".into());
        Mutex::new(State {
            title,
            conn: None,
            last_attempt: None,
            effects: HashMap::new(),
            counter: 0,
            current: HashMap::new(),
        })
    })
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

// SDK 3 and iCUE SDK 4 share function names, so each build exports one of them.
#[cfg(not(feature = "icue4"))]
mod corsair;
mod icue4;
use chroma_types::keys;
mod lightfx;
mod logitech;

/// Send frames from one of the other SDK wrappers.
pub(crate) fn push(list: Vec<(ChromaKind, Frame)>) {
    lock().apply(list);
}

/// Hand every device this app lit back to the user's lighting.
pub(crate) fn release_all() {
    let mut s = lock();
    let kinds: Vec<ChromaKind> = s.current.keys().copied().collect();
    s.apply(kinds.into_iter().map(|k| (k, Frame::Release)).collect());
}

/// Tag the app name with the SDK it uses ("game (LightSync)"), before the
/// first frame goes out.
pub(crate) fn set_api(api: &str) {
    let mut s = lock();
    if s.conn.is_none() && !s.title.ends_with(')') {
        s.title = format!("{} ({api})", s.title);
    }
}

pub(crate) fn set_title(name: &str) {
    let mut s = lock();
    if s.conn.is_none() && !name.trim().is_empty() {
        s.title = name.trim().to_string();
    }
}

impl State {
    fn connect(&mut self) -> bool {
        if self.conn.is_some() {
            return true;
        }
        if let Some(t) = self.last_attempt {
            if t.elapsed() < Duration::from_secs(2) {
                return false;
            }
        }
        self.last_attempt = Some(Instant::now());
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, bridge_port()));
        let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(100)) else {
            return false;
        };
        let _ = s.set_nodelay(true);
        let _ = s.set_write_timeout(Some(Duration::from_millis(250)));
        self.conn = Some(s);
        let hello = BridgeMsg::Hello(self.title.clone());
        if !self.send_raw(&hello) {
            return false;
        }
        let resend: Vec<_> = self.current.iter().map(|(k, f)| (*k, f.clone())).collect();
        for (k, f) in resend {
            self.send_frame(k, &f);
        }
        true
    }

    fn send_raw(&mut self, msg: &BridgeMsg) -> bool {
        let Some(c) = self.conn.as_mut() else {
            return false;
        };
        if c.write_all(&msg.encode()).is_err() {
            self.conn = None;
            return false;
        }
        true
    }

    fn send_frame(&mut self, kind: ChromaKind, f: &Frame) {
        let msg = match f {
            Frame::Colors(c) => BridgeMsg::Frame(kind, c.clone()),
            Frame::Release => BridgeMsg::Release(kind),
        };
        self.send_raw(&msg);
    }

    fn apply(&mut self, list: Vec<(ChromaKind, Frame)>) {
        for (k, f) in &list {
            self.current.insert(*k, f.clone());
        }
        if !self.connect() {
            return;
        }
        for (k, f) in list {
            self.send_frame(k, &f);
        }
    }

    fn new_id(&mut self) -> GUID {
        self.counter += 1;
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let pid = std::process::id();
        let mut d4 = (t ^ self.counter.rotate_left(32)).to_le_bytes();
        d4[0] = (d4[0] & 0x3F) | 0x80;
        GUID {
            d1: pid ^ (t as u32),
            d2: (self.counter >> 16) as u16,
            d3: 0x4000 | (self.counter as u16 & 0x0FFF),
            d4,
        }
    }

    /// Either store the effect under a new id or, with a null id pointer, apply it now.
    unsafe fn create(&mut self, list: Vec<(ChromaKind, Frame)>, out: *mut GUID) -> RZRESULT {
        if out.is_null() {
            self.apply(list);
        } else {
            let id = self.new_id();
            self.effects.insert(id, list);
            *out = id;
        }
        RZRESULT_SUCCESS
    }
}

fn bridge_port() -> u16 {
    std::env::var("POLYCHROME_BRIDGE_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(BRIDGE_PORT)
}

unsafe fn read_u32s(p: *const core::ffi::c_void, n: usize) -> Vec<u32> {
    std::slice::from_raw_parts(p as *const u32, n).to_vec()
}

unsafe fn grid(p: *const core::ffi::c_void, kind: ChromaKind, rows: usize, cols: usize) -> Frame {
    let v = read_u32s(p, rows * cols);
    Frame::Colors(fit_grid(kind, &v, rows, cols))
}

unsafe fn grid_with_keys(
    p: *const core::ffi::c_void,
    kind: ChromaKind,
    rows: usize,
    cols: usize,
) -> Frame {
    let v = read_u32s(p, rows * cols * 2);
    let mut base = fit_grid(kind, &v[..rows * cols], rows, cols);
    let keys = fit_grid_raw(kind, &v[rows * cols..], rows, cols);
    overlay_keys(&mut base, &keys);
    Frame::Colors(base)
}

/// Like `fit_grid` but keeps the high byte (the key flag).
fn fit_grid_raw(kind: ChromaKind, src: &[u32], src_rows: usize, src_cols: usize) -> Vec<u32> {
    let (rows, cols) = kind.grid();
    let mut out = vec![0u32; rows * cols];
    for r in 0..rows.min(src_rows) {
        for c in 0..cols.min(src_cols) {
            out[r * cols + c] = src[r * src_cols + c];
        }
    }
    out
}

unsafe fn first_color(p: *const core::ffi::c_void, offset_words: usize) -> u32 {
    if p.is_null() {
        return 0;
    }
    *(p as *const u32).add(offset_words)
}

/// Decode a device-specific effect. `None` = unsupported effect type: the call
/// still succeeds but nothing changes.
unsafe fn decode(kind: ChromaKind, effect: i32, p: *const core::ffi::c_void) -> Option<Frame> {
    use ChromaKind::*;
    if effect == 0 {
        return Some(Frame::Release);
    }
    let needs_param = |f: Frame| if p.is_null() { None } else { Some(f) };
    match (kind, effect) {
        // Keyboard: 1 breathing, 2 custom, 3 reactive, 4 static, 5 spectrum,
        // 6 wave, 8 custom_key, 9 custom2 (8x24 with key layer)
        (Keyboard, 2) => needs_param(grid(p, kind, 6, 22)),
        (Keyboard, 8) => needs_param(grid_with_keys(p, kind, 6, 22)),
        (Keyboard, 9) => needs_param(grid_with_keys(p, kind, 8, 24)),
        (Keyboard, 4) => Some(solid(kind, first_color(p, 0))),
        (Keyboard, 1) => Some(solid(kind, first_color(p, 1))), // {type, color1, color2}
        (Keyboard, 3) => Some(solid(kind, first_color(p, 1))), // {duration, color}
        // Mouse: 1 blinking, 2 breathing, 3 custom, 4 reactive, 5 spectrum,
        // 6 static {led, color}, 7 wave, 8 custom2 (9x7)
        (Mouse, 8) => needs_param(grid(p, kind, 9, 7)),
        (Mouse, 6) => Some(mouse_led(first_color(p, 0), first_color(p, 1))),
        (Mouse, 3) => Some(mouse_led(first_color(p, 0), first_color(p, 1))),
        (Mouse, 1) | (Mouse, 2) => Some(mouse_led(first_color(p, 0), first_color(p, 2))),
        // Mousepad: 1 breathing, 2 custom (15), 3 spectrum, 4 static, 5 wave, 6 custom2 (20)
        (Mousepad, 2) => needs_param(grid(p, kind, 1, 15)),
        (Mousepad, 6) => needs_param(grid(p, kind, 1, 20)),
        (Mousepad, 4) => Some(solid(kind, first_color(p, 0))),
        // Headset: 1 static, 2 breathing, 3 spectrum, 4 custom (5)
        (Headset, 4) => needs_param(grid(p, kind, 1, 5)),
        (Headset, 1) => Some(solid(kind, first_color(p, 0))),
        // Keypad: 1 breathing, 2 custom (4x5), 3 reactive, 4 spectrum, 5 static, 6 wave
        (Keypad, 2) => needs_param(grid(p, kind, 4, 5)),
        (Keypad, 5) => Some(solid(kind, first_color(p, 0))),
        // Chroma Link: 1 custom (5), 2 static
        (ChromaLink, 1) => needs_param(grid(p, kind, 1, 5)),
        (ChromaLink, 2) => Some(solid(kind, first_color(p, 0))),
        _ => None,
    }
}

fn mouse_led(led: u32, color: u32) -> Frame {
    // RZLED_ALL (0xFFFF) or an unknown id lights the whole mouse.
    match mouse_rzled_cell(led as usize) {
        Some((r, c)) => {
            let mut v = vec![0u32; ChromaKind::Mouse.len()];
            v[r * 7 + c] = color & 0xFF_FFFF;
            Frame::Colors(v)
        }
        None => solid(ChromaKind::Mouse, color),
    }
}

unsafe fn create_for(
    kind: ChromaKind,
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    let list = match decode(kind, effect, p) {
        Some(f) => vec![(kind, f)],
        None => Vec::new(),
    };
    lock().create(list, out)
}

// ---------------------------------------------------------------------------
// Exported Chroma SDK API
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn Init() -> RZRESULT {
    lock().connect();
    RZRESULT_SUCCESS
}

#[no_mangle]
pub unsafe extern "C" fn InitSDK(info: *const AppInfo) -> RZRESULT {
    if !info.is_null() {
        let t = &(*info).title;
        let n = t.iter().position(|c| *c == 0).unwrap_or(t.len());
        let title = String::from_utf16_lossy(&t[..n]);
        if !title.trim().is_empty() {
            let mut s = lock();
            s.title = title;
            if s.conn.is_some() {
                let hello = BridgeMsg::Hello(s.title.clone());
                s.send_raw(&hello);
            }
        }
    }
    Init()
}

#[no_mangle]
pub extern "C" fn UnInit() -> RZRESULT {
    let mut s = lock();
    s.send_raw(&BridgeMsg::Bye);
    s.conn = None;
    s.effects.clear();
    s.current.clear();
    RZRESULT_SUCCESS
}

#[no_mangle]
pub unsafe extern "C" fn CreateEffect(
    _device: GUID,
    effect: i32,
    _param: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    // Generic device effects target devices by Razer GUID. We only honour
    // CHROMA_NONE (release everything); colours need a device category.
    let list = if effect == 0 {
        ChromaKind::ALL
            .iter()
            .map(|k| (*k, Frame::Release))
            .collect()
    } else {
        Vec::new()
    };
    lock().create(list, out)
}

#[no_mangle]
pub unsafe extern "C" fn CreateKeyboardEffect(
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    create_for(ChromaKind::Keyboard, effect, p, out)
}
#[no_mangle]
pub unsafe extern "C" fn CreateMouseEffect(
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    create_for(ChromaKind::Mouse, effect, p, out)
}
#[no_mangle]
pub unsafe extern "C" fn CreateMousepadEffect(
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    create_for(ChromaKind::Mousepad, effect, p, out)
}
#[no_mangle]
pub unsafe extern "C" fn CreateHeadsetEffect(
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    create_for(ChromaKind::Headset, effect, p, out)
}
#[no_mangle]
pub unsafe extern "C" fn CreateKeypadEffect(
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    create_for(ChromaKind::Keypad, effect, p, out)
}
#[no_mangle]
pub unsafe extern "C" fn CreateChromaLinkEffect(
    effect: i32,
    p: *const core::ffi::c_void,
    out: *mut GUID,
) -> RZRESULT {
    create_for(ChromaKind::ChromaLink, effect, p, out)
}

#[no_mangle]
pub extern "C" fn SetEffect(id: GUID) -> RZRESULT {
    let mut s = lock();
    match s.effects.get(&id).cloned() {
        Some(list) => {
            s.apply(list);
            RZRESULT_SUCCESS
        }
        None => RZRESULT_NOT_FOUND,
    }
}

#[no_mangle]
pub extern "C" fn DeleteEffect(id: GUID) -> RZRESULT {
    match lock().effects.remove(&id) {
        Some(_) => RZRESULT_SUCCESS,
        None => RZRESULT_NOT_FOUND,
    }
}

#[no_mangle]
pub unsafe extern "C" fn QueryDevice(_device: GUID, info: *mut DeviceInfo) -> RZRESULT {
    if info.is_null() {
        return RZRESULT_INVALID_PARAMETER;
    }
    (*info).device_type = 0;
    (*info).connected = 1;
    RZRESULT_SUCCESS
}

#[no_mangle]
pub extern "C" fn RegisterEventNotification(_hwnd: *mut core::ffi::c_void) -> RZRESULT {
    RZRESULT_SUCCESS
}
#[no_mangle]
pub extern "C" fn UnregisterEventNotification() -> RZRESULT {
    RZRESULT_SUCCESS
}
#[no_mangle]
pub extern "C" fn SetEventName(_name: *const u16) -> RZRESULT {
    RZRESULT_SUCCESS
}
#[no_mangle]
pub extern "C" fn UseIdleAnimation(_on: i32) -> RZRESULT {
    RZRESULT_SUCCESS
}
#[no_mangle]
pub extern "C" fn UseForwardChromaEvents(_on: i32) -> RZRESULT {
    RZRESULT_SUCCESS
}
#[no_mangle]
pub extern "C" fn SetIdleAnimationName(_name: *const u16) -> RZRESULT {
    RZRESULT_SUCCESS
}
