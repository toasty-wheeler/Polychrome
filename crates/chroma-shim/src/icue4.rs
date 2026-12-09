//! Corsair iCUE SDK 4 (games ship `iCUESDK.x64_2019.dll` next to their exe;
//! Polychrome replaces that copy). SDK 4 reuses SDK 3's function names with
//! other signatures, so this is built into its own DLL with the `icue4`
//! feature; without it the functions are still compiled (for the tests) but
//! not exported.
//!
//! The game sees one keyboard, mouse, mousepad and headset, like the SDK 3
//! bridge, and the colours it sets per LED go to the matching Chroma grids.
//! Written from the API description in Corsair's public SDK headers.
#![cfg_attr(not(feature = "icue4"), allow(dead_code))]

use crate::keys::{self, rgb};
use chroma_types::{ChromaKind, Frame};
use core::ffi::{c_char, c_void};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

type CorsairError = i32;
const CE_SUCCESS: CorsairError = 0;
const CE_INVALID_ARGUMENTS: CorsairError = 4;
const CE_INVALID_OPERATION: CorsairError = 5;
const CE_DEVICE_NOT_FOUND: CorsairError = 6;

const CSS_CONNECTING: i32 = 2;
const CSS_CONNECTED: i32 = 6;

const CDT_KEYBOARD: i32 = 0x01;
const CDT_MOUSE: i32 = 0x02;
const CDT_MOUSEMAT: i32 = 0x04;
const CDT_HEADSET: i32 = 0x08;

// LED groups (the high 16 bits of an LED id).
const CLG_KEYBOARD: u32 = 0;
const CLG_MOUSE: u32 = 4;
const CLG_MOUSEMAT: u32 = 5;
const CLG_HEADSET: u32 = 6;

const fn luid(group: u32, index: u32) -> u32 {
    (group << 16) | index
}

// Property ids and data types.
const CDPI_PROPERTY_ARRAY: i32 = 1;
const CDPI_PHYSICAL_LAYOUT: i32 = 6;
const CDPI_LOGICAL_LAYOUT: i32 = 7;
const CT_INT32: i32 = 1;
const CT_INT32_ARRAY: i32 = 17;
const CPF_CAN_READ: u32 = 1;

const STR_M: usize = 128;

/// USB HID usage of each keyboard LED index (CLK_Escape = 1 ... CLK_Fn = 129);
/// 0 for keys that have none (media keys, M-keys, brightness, ...).
#[rustfmt::skip]
const CLK_HID: [u8; 130] = [
    0,
    0x29, // Escape
    0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, // F1-F12
    0x35, // `
    0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, // 1-0
    0x2D, 0x2E, 0x2A, // - = Backspace
    0x2B, // Tab
    0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, // Q-P
    0x2F, 0x30, // [ ]
    0x39, // Caps Lock
    0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, // A-L
    0x33, 0x34, 0x31, 0x28, // ; ' \ Enter
    0xE1, 0x64, // Left Shift, non-US backslash
    0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, // Z-M
    0x36, 0x37, 0x38, 0xE5, // , . / Right Shift
    0xE0, 0xE3, 0xE2, 0x2C, 0xE6, 0xE7, 0x65, 0xE4, // bottom row
    0,    // LED programming
    0x90, 0x91, // Lang1, Lang2
    0x87, 0x88, 0x89, 0x8A, 0x8B, // International1-5
    0x46, 0x47, 0x48, // Print Screen, Scroll Lock, Pause
    0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, // Insert Home PgUp Delete End PgDn
    0x52, 0x50, 0x51, 0x4F, // Up Left Down Right
    0x32, // non-US tilde
    0, 0, 0, 0, 0, 0, 0, // brightness, win lock, media keys
    0x53, 0x54, 0x55, 0x56, // Num Lock, / * -
    0x5F, 0x60, 0x61, 0x57, // 7 8 9 +
    0x5C, 0x5D, 0x5E, // 4 5 6
    0x59, 0x5A, 0x5B, // 1 2 3
    0x85, 0x58, 0x62, 0x63, // comma, Enter, 0, .
    0, 0, 0, 0, 0, 0, 0, // volume, MR, M1-M3, Fn
];

/// Keyboard LED index for a HID usage.
fn clk_of_hid(usage: u32) -> Option<u32> {
    CLK_HID
        .iter()
        .position(|&h| h != 0 && h as u32 == usage)
        .map(|i| i as u32)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Version {
    major: i32,
    minor: i32,
    patch: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SessionDetails {
    client: Version,
    server: Version,
    server_host: Version,
}

#[repr(C)]
pub struct SessionStateChanged {
    state: i32,
    details: SessionDetails,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeviceInfo {
    ty: i32,
    id: [c_char; STR_M],
    serial: [c_char; STR_M],
    model: [c_char; STR_M],
    led_count: i32,
    channel_count: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LedPosition {
    id: u32,
    cx: f64,
    cy: f64,
}

#[repr(C)]
pub struct DeviceFilter {
    type_mask: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LedColor {
    id: u32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Int32Array {
    items: *mut i32,
    count: u32,
}

/// The value union is 16 bytes (a pointer and a count) and pointer-aligned.
#[repr(C)]
pub union DataValue {
    boolean: bool,
    int32: i32,
    float64: f64,
    int32_array: Int32Array,
}

#[repr(C)]
pub struct Property {
    ty: i32,
    value: DataValue,
}

fn details() -> SessionDetails {
    SessionDetails {
        client: Version { major: 4, minor: 0, patch: 84 },
        server: Version { major: 4, minor: 0, patch: 84 },
        server_host: Version { major: 5, minor: 0, patch: 0 },
    }
}

fn cstr<const N: usize>(s: &str) -> [c_char; N] {
    let mut a = [0 as c_char; N];
    for (d, b) in a.iter_mut().zip(s.bytes().take(N - 1)) {
        *d = b as c_char;
    }
    a
}

struct Dev {
    info: DeviceInfo,
    leds: Vec<LedPosition>,
}

const IDS: [&str; 4] = ["polychrome-kb", "polychrome-mouse", "polychrome-pad", "polychrome-headset"];

fn devices() -> &'static [Dev] {
    static D: OnceLock<Vec<Dev>> = OnceLock::new();
    D.get_or_init(|| {
        let p = |id: u32, cx: f64, cy: f64| LedPosition { id, cx, cy };
        let kb: Vec<LedPosition> = keys::KEYS
            .iter()
            .filter_map(|k| {
                let i = clk_of_hid(k.hid)?;
                Some(p(luid(CLG_KEYBOARD, i), k.col as f64 * 19.0 + 9.0, k.row as f64 * 19.0 + 9.0))
            })
            .collect();
        // Mouse: 1 logo, 2 scroll wheel, 3 left side, 4 right side.
        let mouse = vec![
            p(luid(CLG_MOUSE, 1), 30.0, 80.0),
            p(luid(CLG_MOUSE, 2), 30.0, 20.0),
            p(luid(CLG_MOUSE, 3), 10.0, 50.0),
            p(luid(CLG_MOUSE, 4), 50.0, 50.0),
        ];
        let pad = (1..=15).map(|i| p(luid(CLG_MOUSEMAT, i), i as f64 * 20.0, 5.0)).collect();
        let headset = vec![p(luid(CLG_HEADSET, 1), 0.0, 0.0), p(luid(CLG_HEADSET, 2), 120.0, 0.0)];
        let list = [
            (CDT_KEYBOARD, "Polychrome Keyboard", kb),
            (CDT_MOUSE, "Polychrome Mouse", mouse),
            (CDT_MOUSEMAT, "Polychrome Mousepad", pad),
            (CDT_HEADSET, "Polychrome Headset", headset),
        ];
        list.into_iter()
            .zip(IDS)
            .map(|((ty, model, leds), id)| Dev {
                info: DeviceInfo {
                    ty,
                    id: cstr(id),
                    serial: cstr(id),
                    model: cstr(model),
                    led_count: leds.len() as i32,
                    channel_count: 0,
                },
                leds,
            })
            .collect()
    })
}

unsafe fn find(id: *const c_char) -> Option<&'static Dev> {
    if id.is_null() {
        return None;
    }
    let want = core::ffi::CStr::from_ptr(id).to_bytes();
    devices().iter().zip(IDS).find(|(_, i)| i.as_bytes() == want).map(|(d, _)| d)
}

#[derive(Default)]
struct Cue {
    colors: HashMap<u32, (u8, u8, u8)>,
}

fn st() -> std::sync::MutexGuard<'static, Cue> {
    static S: OnceLock<Mutex<Cue>> = OnceLock::new();
    S.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

impl Cue {
    fn get(&self, id: u32) -> Option<u32> {
        self.colors.get(&id).map(|&(r, g, b)| rgb(r, g, b))
    }

    fn has_group(&self, g: u32) -> bool {
        self.colors.keys().any(|id| id >> 16 == g)
    }

    fn frames(&self) -> Vec<(ChromaKind, Frame)> {
        let mut out = Vec::new();
        if self.has_group(CLG_KEYBOARD) {
            let mut kb = vec![0u32; ChromaKind::Keyboard.len()];
            for k in keys::KEYS {
                if let Some(c) = clk_of_hid(k.hid).and_then(|i| self.get(luid(CLG_KEYBOARD, i))) {
                    kb[k.row * 22 + k.col] = c;
                }
            }
            out.push((ChromaKind::Keyboard, Frame::Colors(kb)));
        }
        if self.has_group(CLG_MOUSE) {
            let m_ = |i| self.get(luid(CLG_MOUSE, i));
            let mut m = vec![0u32; ChromaKind::Mouse.len()];
            let mut put = |r: usize, c: usize, v: Option<u32>| {
                if let Some(v) = v {
                    m[r * 7 + c] = v;
                }
            };
            put(7, 3, m_(1));
            put(4, 3, m_(1));
            put(2, 3, m_(2));
            for r in 1..8 {
                put(r, 0, m_(3));
                put(r, 6, m_(4));
            }
            out.push((ChromaKind::Mouse, Frame::Colors(m)));
        }
        if self.has_group(CLG_MOUSEMAT) {
            let p = (0..20)
                .map(|i| self.get(luid(CLG_MOUSEMAT, 1 + i * 15 / 20)).unwrap_or(0))
                .collect();
            out.push((ChromaKind::Mousepad, Frame::Colors(p)));
        }
        if self.has_group(CLG_HEADSET) {
            let l = self.get(luid(CLG_HEADSET, 1)).unwrap_or(0);
            let r = self.get(luid(CLG_HEADSET, 2)).unwrap_or(0);
            out.push((ChromaKind::Headset, Frame::Colors(vec![l, l, r, r, r])));
        }
        out
    }

    /// Alpha is the colour's opacity; it is blended over black.
    unsafe fn store(&mut self, size: i32, list: *const LedColor) -> CorsairError {
        if list.is_null() || size < 0 {
            return CE_INVALID_ARGUMENTS;
        }
        let k = |v: u8, a: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
        for c in std::slice::from_raw_parts(list, size as usize) {
            self.colors.insert(c.id, (k(c.r, c.a), k(c.g, c.a), k(c.b, c.a)));
        }
        CE_SUCCESS
    }
}

fn flush() {
    let f = st().frames();
    if !f.is_empty() {
        crate::push(f);
    }
}

type StateHandler = Option<unsafe extern "C" fn(*mut c_void, *const SessionStateChanged)>;
type AsyncCallback = Option<unsafe extern "C" fn(*mut c_void, CorsairError)>;

/// The game waits for "connected" on the SDK's own thread, as with iCUE.
#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairConnect(cb: StateHandler, ctx: *mut c_void) -> CorsairError {
    let Some(cb) = cb else { return CE_INVALID_ARGUMENTS };
    crate::set_api("iCUE");
    let ctx = ctx as usize;
    let spawned = std::thread::Builder::new().name("icue4-session".into()).spawn(move || {
        for state in [CSS_CONNECTING, CSS_CONNECTED] {
            let ev = SessionStateChanged { state, details: details() };
            cb(ctx as *mut c_void, &ev);
        }
    });
    if spawned.is_err() {
        return CE_INVALID_OPERATION;
    }
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetSessionDetails(d: *mut SessionDetails) -> CorsairError {
    if d.is_null() {
        return CE_INVALID_ARGUMENTS;
    }
    *d = details();
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairDisconnect() -> CorsairError {
    st().colors.clear();
    crate::release_all();
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetDevices(
    filter: *const DeviceFilter,
    size_max: i32,
    out: *mut DeviceInfo,
    size: *mut i32,
) -> CorsairError {
    if filter.is_null() || out.is_null() || size.is_null() || size_max < 0 {
        return CE_INVALID_ARGUMENTS;
    }
    let mask = (*filter).type_mask;
    let mut n = 0;
    for d in devices().iter().filter(|d| d.info.ty & mask != 0).take(size_max as usize) {
        *out.add(n) = d.info;
        n += 1;
    }
    *size = n as i32;
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetDeviceInfo(id: *const c_char, out: *mut DeviceInfo) -> CorsairError {
    if out.is_null() {
        return CE_INVALID_ARGUMENTS;
    }
    match find(id) {
        Some(d) => {
            *out = d.info;
            CE_SUCCESS
        }
        None => CE_DEVICE_NOT_FOUND,
    }
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetLedPositions(
    id: *const c_char,
    size_max: i32,
    out: *mut LedPosition,
    size: *mut i32,
) -> CorsairError {
    if out.is_null() || size.is_null() || size_max < 0 {
        return CE_INVALID_ARGUMENTS;
    }
    let Some(d) = find(id) else { return CE_DEVICE_NOT_FOUND };
    let n = d.leds.len().min(size_max as usize);
    std::ptr::copy_nonoverlapping(d.leds.as_ptr(), out, n);
    *size = n as i32;
    CE_SUCCESS
}

// Events: no G-keys or hot-plugging to report.
#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairSubscribeForEvents(_cb: *const c_void, _ctx: *mut c_void) -> CorsairError {
    CE_SUCCESS
}
#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairUnsubscribeFromEvents() -> CorsairError {
    CE_SUCCESS
}
#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairConfigureKeyEvent(_id: *const c_char, _cfg: *const c_void) -> CorsairError {
    CE_SUCCESS
}

/// The keyboard answers its layout (US) and which properties it has.
unsafe fn property(id: *const c_char, prop: i32) -> Result<(i32, Option<i32>), CorsairError> {
    let d = find(id).ok_or(CE_DEVICE_NOT_FOUND)?;
    let kb = d.info.ty == CDT_KEYBOARD;
    match prop {
        CDPI_PROPERTY_ARRAY => Ok((CT_INT32_ARRAY, None)),
        CDPI_PHYSICAL_LAYOUT if kb => Ok((CT_INT32, Some(1))),
        CDPI_LOGICAL_LAYOUT if kb => Ok((CT_INT32, Some(2))),
        _ => Err(CE_INVALID_OPERATION),
    }
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetDevicePropertyInfo(
    id: *const c_char,
    prop: i32,
    _index: u32,
    ty: *mut i32,
    flags: *mut u32,
) -> CorsairError {
    if ty.is_null() || flags.is_null() {
        return CE_INVALID_ARGUMENTS;
    }
    match property(id, prop) {
        Ok((t, _)) => {
            *ty = t;
            *flags = CPF_CAN_READ;
            CE_SUCCESS
        }
        Err(e) => e,
    }
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairReadDeviceProperty(
    id: *const c_char,
    prop: i32,
    _index: u32,
    out: *mut Property,
) -> CorsairError {
    if out.is_null() {
        return CE_INVALID_ARGUMENTS;
    }
    match property(id, prop) {
        Ok((CT_INT32, Some(v))) => {
            *out = Property { ty: CT_INT32, value: DataValue { int32: v } };
            CE_SUCCESS
        }
        Ok(_) => {
            let kb = find(id).is_some_and(|d| d.info.ty == CDT_KEYBOARD);
            let list: Box<[i32]> = if kb {
                Box::new([CDPI_PHYSICAL_LAYOUT, CDPI_LOGICAL_LAYOUT])
            } else {
                Box::new([])
            };
            let count = list.len() as u32;
            let items = if count == 0 { std::ptr::null_mut() } else { Box::into_raw(list) as *mut i32 };
            *out = Property { ty: CT_INT32_ARRAY, value: DataValue { int32_array: Int32Array { items, count } } };
            CE_SUCCESS
        }
        Err(e) => e,
    }
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairWriteDeviceProperty(_id: *const c_char, _p: i32, _i: u32, _v: *const Property) -> CorsairError {
    CE_INVALID_OPERATION
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairFreeProperty(p: *mut Property) -> CorsairError {
    if p.is_null() {
        return CE_INVALID_ARGUMENTS;
    }
    if (*p).ty == CT_INT32_ARRAY {
        let a = (*p).value.int32_array;
        if !a.items.is_null() {
            let slice = std::ptr::slice_from_raw_parts_mut(a.items, a.count as usize);
            drop(Box::from_raw(slice));
        }
        (*p).value.int32_array = Int32Array { items: std::ptr::null_mut(), count: 0 };
    }
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairSetLedColors(id: *const c_char, size: i32, list: *const LedColor) -> CorsairError {
    let e = CorsairSetLedColorsBuffer(id, size, list);
    if e == CE_SUCCESS {
        flush();
    }
    e
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairSetLedColorsBuffer(id: *const c_char, size: i32, list: *const LedColor) -> CorsairError {
    if find(id).is_none() {
        return CE_DEVICE_NOT_FOUND;
    }
    st().store(size, list)
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairSetLedColorsFlushBufferAsync(cb: AsyncCallback, ctx: *mut c_void) -> CorsairError {
    flush();
    if let Some(cb) = cb {
        cb(ctx, CE_SUCCESS);
    }
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetLedColors(id: *const c_char, size: i32, list: *mut LedColor) -> CorsairError {
    if list.is_null() || size < 0 {
        return CE_INVALID_ARGUMENTS;
    }
    if find(id).is_none() {
        return CE_DEVICE_NOT_FOUND;
    }
    let s = st();
    for c in std::slice::from_raw_parts_mut(list, size as usize) {
        (c.r, c.g, c.b) = s.colors.get(&c.id).copied().unwrap_or_default();
        c.a = 255;
    }
    CE_SUCCESS
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairSetLayerPriority(_p: u32) -> CorsairError {
    CE_SUCCESS
}

/// Letter keys, US layout.
#[cfg_attr(feature = "icue4", no_mangle)]
pub unsafe extern "C" fn CorsairGetLedLuidForKeyName(id: *const c_char, name: c_char, out: *mut u32) -> CorsairError {
    if out.is_null() {
        return CE_INVALID_ARGUMENTS;
    }
    *out = 0;
    match find(id) {
        Some(d) if d.info.ty == CDT_KEYBOARD => {}
        Some(_) => return CE_INVALID_OPERATION,
        None => return CE_DEVICE_NOT_FOUND,
    }
    let ch = (name as u8).to_ascii_uppercase();
    if !ch.is_ascii_uppercase() {
        return CE_INVALID_ARGUMENTS;
    }
    match clk_of_hid(0x04 + (ch - b'A') as u32) {
        Some(i) => {
            *out = luid(CLG_KEYBOARD, i);
            CE_SUCCESS
        }
        None => CE_INVALID_ARGUMENTS,
    }
}

#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairRequestControl(_id: *const c_char, _level: i32) -> CorsairError {
    CE_SUCCESS
}

/// Hands the lights back to the user's own lighting.
#[cfg_attr(feature = "icue4", no_mangle)]
pub extern "C" fn CorsairReleaseControl(_id: *const c_char) -> CorsairError {
    CorsairDisconnect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn layouts_match_the_header() {
        assert_eq!(std::mem::size_of::<DeviceInfo>(), 4 + 3 * 128 + 8);
        assert_eq!(std::mem::size_of::<LedPosition>(), 24);
        assert_eq!(std::mem::size_of::<LedColor>(), 8);
        assert_eq!(std::mem::size_of::<SessionStateChanged>(), 40);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<Property>(), 24);
        // Spot checks against the LED id list.
        assert_eq!(clk_of_hid(0x04), Some(42)); // A
        assert_eq!(clk_of_hid(0x3D), Some(5)); // F4
        assert_eq!(clk_of_hid(0x2C), Some(71)); // Space
        assert_eq!(clk_of_hid(0x4C), Some(90)); // Delete
        assert_eq!(clk_of_hid(0x62), Some(121)); // Keypad 0
        assert_eq!(clk_of_hid(0x63), Some(122)); // Keypad .
    }

    unsafe extern "C" fn on_state(ctx: *mut c_void, ev: *const SessionStateChanged) {
        let tx = &*(ctx as *const mpsc::Sender<i32>);
        let _ = tx.send((*ev).state);
    }

    #[test]
    fn session_devices_and_colours() {
        unsafe {
            let (tx, rx) = mpsc::channel::<i32>();
            assert_eq!(CorsairConnect(Some(on_state), &tx as *const _ as *mut c_void), CE_SUCCESS);
            let t = std::time::Duration::from_secs(2);
            assert_eq!(rx.recv_timeout(t), Ok(CSS_CONNECTING));
            assert_eq!(rx.recv_timeout(t), Ok(CSS_CONNECTED));

            let filter = DeviceFilter { type_mask: -1 }; // CDT_All
            let mut list = [DeviceInfo { ty: 0, id: [0; 128], serial: [0; 128], model: [0; 128], led_count: 0, channel_count: 0 }; 64];
            let mut n = 0;
            assert_eq!(CorsairGetDevices(&filter, 64, list.as_mut_ptr(), &mut n), CE_SUCCESS);
            assert_eq!(n, 4);
            let kb = list[0];
            assert_eq!(kb.ty, CDT_KEYBOARD);
            let mut pos = vec![LedPosition { id: 0, cx: 0.0, cy: 0.0 }; 512];
            let mut np = 0;
            assert_eq!(CorsairGetLedPositions(kb.id.as_ptr(), 512, pos.as_mut_ptr(), &mut np), CE_SUCCESS);
            assert_eq!(np, kb.led_count);
            assert!(np > 100);

            let mut a = 0;
            assert_eq!(CorsairGetLedLuidForKeyName(kb.id.as_ptr(), b'a' as c_char, &mut a), CE_SUCCESS);
            assert_eq!(a, 42);
            assert!(pos[..np as usize].iter().any(|p| p.id == a));

            let mut prop = Property { ty: 0, value: DataValue { int32: 0 } };
            assert_eq!(CorsairReadDeviceProperty(kb.id.as_ptr(), CDPI_PROPERTY_ARRAY, 0, &mut prop), CE_SUCCESS);
            assert_eq!(prop.value.int32_array.count, 2);
            assert_eq!(CorsairFreeProperty(&mut prop), CE_SUCCESS);

            let bogus = c"nope";
            assert_eq!(CorsairSetLedColors(bogus.as_ptr(), 0, [].as_ptr()), CE_DEVICE_NOT_FOUND);
        }

        // Colours land on the Chroma grids (alpha blended over black).
        let mut c = Cue::default();
        let leds = [
            LedColor { id: 42, r: 255, g: 0, b: 0, a: 255 },
            LedColor { id: luid(CLG_MOUSE, 2), r: 0, g: 0, b: 200, a: 128 },
        ];
        assert_eq!(unsafe { c.store(2, leds.as_ptr()) }, CE_SUCCESS);
        let f = c.frames();
        let kbf = f.iter().find(|(k, _)| *k == ChromaKind::Keyboard).unwrap();
        let a_key = keys::by_hid(0x04).unwrap();
        let Frame::Colors(kbc) = &kbf.1 else { panic!() };
        assert_eq!(kbc[a_key.row * 22 + a_key.col], rgb(255, 0, 0));
        let mf = f.iter().find(|(k, _)| *k == ChromaKind::Mouse).unwrap();
        let Frame::Colors(mc) = &mf.1 else { panic!() };
        assert_eq!(mc[2 * 7 + 3], rgb(0, 0, 100));
    }
}
