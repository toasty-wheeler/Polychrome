//! Corsair iCUE / CUE SDK 2.x-3.x (games ship `CUESDK.x64_2019.dll`,
//! `CUESDK_2017.dll` and similar next to their exe; Polychrome replaces that
//! copy). The game sees one keyboard, mouse, mousepad and headset; the
//! colours it sets per LED go to the matching Chroma grids.

use crate::keys::{self, clamp8, rgb};
use chroma_types::{ChromaKind, Frame};
use core::ffi::{c_char, c_void};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const CE_SUCCESS: i32 = 0;
const CE_INVALID_ARGUMENTS: i32 = 5;

const CDT_MOUSE: i32 = 1;
const CDT_KEYBOARD: i32 = 2;
const CDT_HEADSET: i32 = 3;
const CDT_MOUSEMAT: i32 = 4;

const MOUSE_LEDS: [i32; 4] = [148, 149, 150, 151];
const HEADSET_LEDS: [i32; 2] = [152, 153];

#[repr(C)]
pub struct ProtocolDetails {
    sdk_version: *const c_char,
    server_version: *const c_char,
    sdk_protocol: i32,
    server_protocol: i32,
    breaking_changes: bool,
}

#[repr(C)]
pub struct LedColor {
    id: i32,
    r: i32,
    g: i32,
    b: i32,
}

#[repr(C)]
pub struct ChannelsInfo {
    count: i32,
    channels: *mut c_void,
}

#[repr(C)]
pub struct DeviceInfo {
    ty: i32,
    model: *const c_char,
    physical_layout: i32,
    logical_layout: i32,
    caps: i32,
    leds_count: i32,
    channels: ChannelsInfo,
    device_id: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LedPosition {
    id: i32,
    top: f64,
    left: f64,
    height: f64,
    width: f64,
}

#[repr(C)]
pub struct LedPositions {
    count: i32,
    list: *mut LedPosition,
}

struct Devices {
    info: Vec<DeviceInfo>,
    pos: Vec<LedPositions>,
}
// Built once and never changed; the game only reads it.
unsafe impl Sync for Devices {}
unsafe impl Send for Devices {}

fn leds_of(dev: usize) -> Vec<LedPosition> {
    let p = |id: i32, top: f64, left: f64| LedPosition { id, top, left, height: 18.0, width: 18.0 };
    match dev {
        0 => keys::KEYS
            .iter()
            .filter(|k| k.cue != keys::NONE)
            .map(|k| p(k.cue as i32, k.row as f64 * 19.0, k.col as f64 * 19.0))
            .collect(),
        1 => vec![p(148, 70.0, 20.0), p(149, 10.0, 20.0), p(150, 40.0, 0.0), p(151, 40.0, 40.0)],
        2 => (0..15).map(|i| p(155 + i, 0.0, i as f64 * 20.0)).collect(),
        _ => vec![p(152, 0.0, 0.0), p(153, 0.0, 120.0)],
    }
}

fn devices() -> &'static Devices {
    static D: OnceLock<Devices> = OnceLock::new();
    D.get_or_init(|| {
        let models: [(i32, &'static [u8], &'static [u8], i32, i32); 4] = [
            (CDT_KEYBOARD, b"Polychrome Keyboard\0", b"polychrome-kb\0", 1, 1),
            (CDT_MOUSE, b"Polychrome Mouse\0", b"polychrome-mouse\0", 9, 0),
            (CDT_MOUSEMAT, b"Polychrome Mousepad\0", b"polychrome-pad\0", 0, 0),
            (CDT_HEADSET, b"Polychrome Headset\0", b"polychrome-headset\0", 0, 0),
        ];
        let mut info = Vec::new();
        let mut pos = Vec::new();
        for (i, (ty, model, id, phys, logic)) in models.into_iter().enumerate() {
            let list = leds_of(i).into_boxed_slice();
            let count = list.len() as i32;
            info.push(DeviceInfo {
                ty,
                model: model.as_ptr() as *const c_char,
                physical_layout: phys,
                logical_layout: logic,
                caps: 1, // lighting
                leds_count: count,
                channels: ChannelsInfo { count: 0, channels: std::ptr::null_mut() },
                device_id: id.as_ptr() as *const c_char,
            });
            pos.push(LedPositions { count, list: Box::leak(list).as_mut_ptr() });
        }
        Devices { info, pos }
    })
}

#[derive(Default)]
struct Cue {
    colors: HashMap<i32, (u8, u8, u8)>,
    error: i32,
}

fn st() -> std::sync::MutexGuard<'static, Cue> {
    static S: OnceLock<Mutex<Cue>> = OnceLock::new();
    S.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl Cue {
    fn get(&self, id: i32) -> Option<u32> {
        self.colors.get(&id).map(|&(r, g, b)| rgb(r, g, b))
    }

    fn frames(&self) -> Vec<(ChromaKind, Frame)> {
        let mut out = Vec::new();
        // Keyboard
        let mut kb = vec![0u32; ChromaKind::Keyboard.len()];
        let mut any = false;
        for k in keys::KEYS.iter().filter(|k| k.cue != keys::NONE) {
            if let Some(c) = self.get(k.cue as i32) {
                kb[k.row * 22 + k.col] = c;
                any = true;
            }
        }
        if any {
            out.push((ChromaKind::Keyboard, Frame::Colors(kb)));
        }
        // Mouse: B1 logo + backlight, B2 scroll wheel, B3/B4 the sides.
        if MOUSE_LEDS.iter().any(|&id| self.colors.contains_key(&id)) {
            let mut m = vec![0u32; ChromaKind::Mouse.len()];
            let mut put = |r: usize, c: usize, v: Option<u32>| {
                if let Some(v) = v {
                    m[r * 7 + c] = v;
                }
            };
            put(7, 3, self.get(148));
            put(4, 3, self.get(148));
            put(2, 3, self.get(149));
            for r in 1..8 {
                put(r, 0, self.get(150));
                put(r, 6, self.get(151));
            }
            out.push((ChromaKind::Mouse, Frame::Colors(m)));
        }
        // Mousepad: 15 zones stretched over 20 LEDs.
        if (155..170).any(|id| self.colors.contains_key(&id)) {
            let p = (0..20).map(|i| self.get(155 + (i * 15 / 20) as i32).unwrap_or(0)).collect();
            out.push((ChromaKind::Mousepad, Frame::Colors(p)));
        }
        // Headset: left cup on the first LEDs, right cup on the rest.
        if HEADSET_LEDS.iter().any(|&id| self.colors.contains_key(&id)) {
            let (l, r) = (self.get(152).unwrap_or(0), self.get(153).unwrap_or(0));
            out.push((ChromaKind::Headset, Frame::Colors(vec![l, l, r, r, r])));
        }
        out
    }

    unsafe fn store(&mut self, size: i32, list: *const LedColor) -> bool {
        if list.is_null() || size < 0 {
            self.error = CE_INVALID_ARGUMENTS;
            return false;
        }
        for c in std::slice::from_raw_parts(list, size as usize) {
            self.colors.insert(c.id, (clamp8(c.r), clamp8(c.g), clamp8(c.b)));
        }
        self.error = CE_SUCCESS;
        true
    }

    fn flush(&self) {
        let f = self.frames();
        if !f.is_empty() {
            crate::push(f);
        }
    }
}

type Callback = Option<unsafe extern "C" fn(*mut c_void, bool, i32)>;

#[no_mangle]
pub extern "C" fn CorsairPerformProtocolHandshake() -> ProtocolDetails {
    crate::set_api("iCUE");
    st().error = CE_SUCCESS;
    ProtocolDetails {
        sdk_version: c"3.0.378".as_ptr(),
        server_version: c"3.0.378".as_ptr(),
        sdk_protocol: 16,
        server_protocol: 16,
        breaking_changes: false,
    }
}

#[no_mangle]
pub extern "C" fn CorsairGetLastError() -> i32 {
    st().error
}

#[no_mangle]
pub extern "C" fn CorsairRequestControl(_mode: i32) -> bool {
    true
}

#[no_mangle]
pub extern "C" fn CorsairReleaseControl(_mode: i32) -> bool {
    st().colors.clear();
    crate::release_all();
    true
}

#[no_mangle]
pub extern "C" fn CorsairSetLayerPriority(_p: i32) -> bool {
    true
}

#[no_mangle]
pub extern "C" fn CorsairGetDeviceCount() -> i32 {
    devices().info.len() as i32
}

#[no_mangle]
pub extern "C" fn CorsairGetDeviceInfo(i: i32) -> *const DeviceInfo {
    match devices().info.get(i as usize) {
        Some(d) if i >= 0 => d,
        _ => std::ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn CorsairGetLedPositions() -> *const LedPositions {
    &devices().pos[0]
}

#[no_mangle]
pub extern "C" fn CorsairGetLedPositionsByDeviceIndex(i: i32) -> *const LedPositions {
    match devices().pos.get(i as usize) {
        Some(p) if i >= 0 => p,
        _ => std::ptr::null(),
    }
}

/// Letter keys only, like Corsair's own.
#[no_mangle]
pub extern "C" fn CorsairGetLedIdForKeyName(name: c_char) -> i32 {
    let ch = (name as u8).to_ascii_uppercase();
    if !ch.is_ascii_uppercase() {
        return 0;
    }
    // HID usage 0x04 is 'A'.
    keys::by_hid(0x04 + (ch - b'A') as u32)
        .map(|k| k.cue as i32)
        .unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn CorsairSetLedsColors(size: i32, list: *const LedColor) -> bool {
    let mut s = st();
    let ok = s.store(size, list);
    if ok {
        s.flush();
    }
    ok
}

#[no_mangle]
pub unsafe extern "C" fn CorsairSetLedsColorsAsync(size: i32, list: *const LedColor, cb: Callback, ctx: *mut c_void) -> bool {
    let ok = CorsairSetLedsColors(size, list);
    if let Some(cb) = cb {
        cb(ctx, ok, if ok { CE_SUCCESS } else { CE_INVALID_ARGUMENTS });
    }
    ok
}

#[no_mangle]
pub unsafe extern "C" fn CorsairSetLedsColorsBufferByDeviceIndex(_dev: i32, size: i32, list: *const LedColor) -> bool {
    st().store(size, list)
}

#[no_mangle]
pub extern "C" fn CorsairSetLedsColorsFlushBuffer() -> bool {
    st().flush();
    true
}

#[no_mangle]
pub unsafe extern "C" fn CorsairSetLedsColorsFlushBufferAsync(cb: Callback, ctx: *mut c_void) -> bool {
    st().flush();
    if let Some(cb) = cb {
        cb(ctx, true, CE_SUCCESS);
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn CorsairGetLedsColors(size: i32, list: *mut LedColor) -> bool {
    if list.is_null() || size < 0 {
        return false;
    }
    let s = st();
    for c in std::slice::from_raw_parts_mut(list, size as usize) {
        let (r, g, b) = s.colors.get(&c.id).copied().unwrap_or_default();
        (c.r, c.g, c.b) = (r as i32, g as i32, b as i32);
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn CorsairGetLedsColorsByDeviceIndex(_dev: i32, size: i32, list: *mut LedColor) -> bool {
    CorsairGetLedsColors(size, list)
}

// Input events and properties: none to report.
#[no_mangle]
pub extern "C" fn CorsairRegisterKeypressCallback(_cb: *const c_void, _ctx: *mut c_void) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn CorsairSubscribeForEvents(_cb: *const c_void, _ctx: *mut c_void) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn CorsairUnsubscribeFromEvents() -> bool {
    true
}
#[no_mangle]
pub extern "C" fn CorsairGetBoolPropertyValue(_id: *const c_char, _prop: i32, v: *mut bool) -> bool {
    if !v.is_null() {
        unsafe { *v = false };
    }
    false
}
#[no_mangle]
pub extern "C" fn CorsairGetBoolPropertyValueByDeviceIndex(_i: i32, _prop: i32, v: *mut bool) -> bool {
    CorsairGetBoolPropertyValue(std::ptr::null(), 0, v)
}
#[no_mangle]
pub extern "C" fn CorsairGetInt32PropertyValue(_id: *const c_char, _prop: i32, v: *mut i32) -> bool {
    if !v.is_null() {
        unsafe { *v = 0 };
    }
    false
}
#[no_mangle]
pub extern "C" fn CorsairGetInt32PropertyValueByDeviceIndex(_i: i32, _prop: i32, v: *mut i32) -> bool {
    CorsairGetInt32PropertyValue(std::ptr::null(), 0, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_and_frames() {
        assert_eq!(CorsairGetDeviceCount(), 4);
        let kb = unsafe { &*CorsairGetDeviceInfo(0) };
        assert_eq!(kb.ty, CDT_KEYBOARD);
        let pos = unsafe { &*CorsairGetLedPositions() };
        assert_eq!(pos.count, kb.leds_count);
        assert_eq!(CorsairGetLedIdForKeyName(b'a' as c_char), 38);
        let mut c = Cue::default();
        let list = [LedColor { id: 38, r: 255, g: 0, b: 0 }, LedColor { id: 149, r: 0, g: 0, b: 255 }];
        assert!(unsafe { c.store(2, list.as_ptr()) });
        let f = c.frames();
        let kbf = f.iter().find(|(k, _)| *k == ChromaKind::Keyboard).unwrap();
        assert_eq!(kbf.1, Frame::Colors({
            let mut v = vec![0; 132];
            v[3 * 22 + 2] = rgb(255, 0, 0);
            v
        }));
        assert!(f.iter().any(|(k, _)| *k == ChromaKind::Mouse));
    }
}
