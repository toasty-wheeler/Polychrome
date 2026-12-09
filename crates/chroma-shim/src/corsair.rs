//! Corsair iCUE / CUE SDK 2.x-3.x (games ship `CUESDK.x64_2019.dll`,
//! `CUESDK_2017.dll` and similar next to their exe; Polychrome replaces that
//! copy). The game sees one keyboard, mouse, mousepad and headset; the
//! colours it sets per LED go to the matching Chroma grids.

use crate::keys::clamp8;
use chroma_types::cue3;
#[cfg(test)]
use chroma_types::{cue3::CDT_KEYBOARD, keys::rgb, ChromaKind, Frame};
use core::ffi::{c_char, c_void};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const CE_SUCCESS: i32 = 0;
const CE_INVALID_ARGUMENTS: i32 = 5;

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
    cue3::leds_of(dev)
        .into_iter()
        .map(|l| LedPosition { id: l.id, top: l.top, left: l.left, height: l.height, width: l.width })
        .collect()
}

fn devices() -> &'static Devices {
    static D: OnceLock<Devices> = OnceLock::new();
    D.get_or_init(|| {
        let cstr = |s: &str| Box::leak(format!("{s}\0").into_boxed_str()).as_ptr() as *const c_char;
        let mut info = Vec::new();
        let mut pos = Vec::new();
        for (i, d) in cue3::DEVICES.iter().enumerate() {
            let list = leds_of(i).into_boxed_slice();
            let count = list.len() as i32;
            info.push(DeviceInfo {
                ty: d.ty,
                model: cstr(d.model),
                physical_layout: d.physical_layout,
                logical_layout: d.logical_layout,
                caps: 1, // lighting
                leds_count: count,
                channels: ChannelsInfo { count: 0, channels: std::ptr::null_mut() },
                device_id: cstr(d.id),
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
    #[cfg(test)]
    fn frames(&self) -> Vec<(ChromaKind, Frame)> {
        cue3::frames(&self.colors)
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
        let f = cue3::frames(&self.colors);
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
    cue3::led_for_letter(name as u8).unwrap_or(0)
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
