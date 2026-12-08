//! Logitech LED SDK (LightSync / "Logitech G" game lighting).
//!
//! Games link Logitech's small static library, which loads the DLL named in
//! the registry (CLSID {a6519e67-7632-4375-afdf-caa889744403}\ServerBinary)
//! and calls these functions in it. Polychrome can point that entry at this
//! DLL; the lighting logic itself is shared with Polychrome's G HUB stand-in
//! (`chroma_types::logi`).

use chroma_types::keys;
use chroma_types::logi::{pct_color, LogiState, BITMAP_BYTES};
use std::sync::{Mutex, OnceLock};

fn st() -> std::sync::MutexGuard<'static, LogiState> {
    static S: OnceLock<Mutex<LogiState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(LogiState::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Run `f` on the state and show the result.
fn update(f: impl FnOnce(&mut LogiState) -> bool) -> bool {
    let mut s = st();
    let ok = f(&mut s);
    if ok {
        let frames = s.frames();
        if !frames.is_empty() {
            crate::push(frames);
        }
    }
    ok
}

#[no_mangle]
pub extern "C" fn LogiLedInit() -> bool {
    crate::set_api("LightSync");
    true
}

#[no_mangle]
pub unsafe extern "C" fn LogiLedInitWithName(name: *const core::ffi::c_char) -> bool {
    if !name.is_null() {
        let n = std::ffi::CStr::from_ptr(name).to_string_lossy().into_owned();
        crate::set_title(&n);
    }
    LogiLedInit()
}

#[no_mangle]
pub unsafe extern "C" fn LogiLedGetSdkVersion(major: *mut i32, minor: *mut i32, build: *mut i32) -> bool {
    for (p, v) in [(major, 9), (minor, 0), (build, 0)] {
        if !p.is_null() {
            *p = v;
        }
    }
    true
}

// Config options belong to Logitech's own app; the game keeps its defaults.
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionNumber(_: *const u16, _: *mut f64) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionBool(_: *const u16, _: *mut bool) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionColor(_: *const u16, _: *mut i32, _: *mut i32, _: *mut i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionRect(_: *const u16, _: *mut i32, _: *mut i32, _: *mut i32, _: *mut i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionString(_: *const u16, _: *mut u16, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionKeyInput(_: *const u16, _: *mut u16, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionSelect(_: *const u16, _: *mut u16, _: *mut i32, _: *const u16, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedGetConfigOptionRange(_: *const u16, _: *mut i32, _: i32, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiLedSetConfigOptionLabel(_: *const u16, _: *const u16) -> bool {
    true
}

// The LED SDK's static library looks these up under the shorter "LogiGet..."
// names (GTA V does), so export them under both.
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionNumber(_: *const u16, _: *mut f64) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionBool(_: *const u16, _: *mut bool) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionColor(_: *const u16, _: *mut i32, _: *mut i32, _: *mut i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionRect(_: *const u16, _: *mut i32, _: *mut i32, _: *mut i32, _: *mut i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionString(_: *const u16, _: *mut u16, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionKeyInput(_: *const u16, _: *mut u16, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionSelect(_: *const u16, _: *mut u16, _: *mut i32, _: *const u16, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiGetConfigOptionRange(_: *const u16, _: *mut i32, _: i32, _: i32) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn LogiSetConfigOptionLabel(_: *const u16, _: *const u16) -> bool {
    true
}

#[no_mangle]
pub extern "C" fn LogiLedSetTargetDevice(target: i32) -> bool {
    st().target = target;
    true
}

#[no_mangle]
pub extern "C" fn LogiLedSaveCurrentLighting() -> bool {
    st().save();
    true
}

#[no_mangle]
pub extern "C" fn LogiLedRestoreLighting() -> bool {
    update(|s| s.restore());
    true
}

#[no_mangle]
pub extern "C" fn LogiLedSetLighting(r: i32, g: i32, b: i32) -> bool {
    update(|s| {
        s.set_all(pct_color(r, g, b));
        true
    })
}

// Effects are shown as their colour; Polychrome doesn't animate on the game's behalf.
#[no_mangle]
pub extern "C" fn LogiLedFlashLighting(r: i32, g: i32, b: i32, _ms: i32, _interval: i32) -> bool {
    LogiLedSetLighting(r, g, b)
}
#[no_mangle]
pub extern "C" fn LogiLedPulseLighting(r: i32, g: i32, b: i32, _ms: i32, _interval: i32) -> bool {
    LogiLedSetLighting(r, g, b)
}
#[no_mangle]
pub extern "C" fn LogiLedStopEffects() -> bool {
    true
}

#[no_mangle]
pub unsafe extern "C" fn LogiLedSetLightingFromBitmap(bitmap: *const u8) -> bool {
    if bitmap.is_null() {
        return false;
    }
    let b = std::slice::from_raw_parts(bitmap, BITMAP_BYTES);
    update(|s| {
        s.set_bitmap_bgra(b);
        true
    })
}

fn set_key_name(name: u32, r: i32, g: i32, b: i32) -> bool {
    update(|s| s.set_key(name, pct_color(r, g, b)))
}

#[no_mangle]
pub extern "C" fn LogiLedSetLightingForKeyWithKeyName(key: u32, r: i32, g: i32, b: i32) -> bool {
    set_key_name(key, r, g, b)
}
#[no_mangle]
pub extern "C" fn LogiLedSetLightingForKeyWithScanCode(code: i32, r: i32, g: i32, b: i32) -> bool {
    set_key_name(keys::dik_to_logi(code as u32), r, g, b)
}
#[no_mangle]
pub extern "C" fn LogiLedSetLightingForKeyWithHidCode(code: i32, r: i32, g: i32, b: i32) -> bool {
    match keys::by_hid(code as u32) {
        Some(k) => set_key_name(k.logi, r, g, b),
        None => false,
    }
}
#[no_mangle]
pub extern "C" fn LogiLedSetLightingForKeyWithQuartzCode(_code: i32, _r: i32, _g: i32, _b: i32) -> bool {
    false // macOS key codes; no Windows game sends these
}

#[no_mangle]
pub extern "C" fn LogiLedSaveLightingForKey(key: u32) -> bool {
    st().save_key(key)
}

#[no_mangle]
pub extern "C" fn LogiLedRestoreLightingForKey(key: u32) -> bool {
    update(|s| s.restore_key(key))
}

#[no_mangle]
pub unsafe extern "C" fn LogiLedExcludeKeysFromBitmap(list: *const u32, n: i32) -> bool {
    let names: &[u32] = if !list.is_null() && n > 0 {
        std::slice::from_raw_parts(list, n as usize)
    } else {
        &[]
    };
    st().exclude(names);
    true
}

#[no_mangle]
pub extern "C" fn LogiLedFlashSingleKey(key: u32, r: i32, g: i32, b: i32, _ms: i32, _interval: i32) -> bool {
    set_key_name(key, r, g, b)
}
#[no_mangle]
pub extern "C" fn LogiLedPulseSingleKey(
    key: u32,
    _r0: i32,
    _g0: i32,
    _b0: i32,
    r: i32,
    g: i32,
    b: i32,
    _ms: i32,
    _infinite: bool,
) -> bool {
    set_key_name(key, r, g, b)
}
#[no_mangle]
pub extern "C" fn LogiLedStopEffectsOnKey(_key: u32) -> bool {
    true
}

#[no_mangle]
pub extern "C" fn LogiLedSetLightingForTargetZone(device: i32, zone: i32, r: i32, g: i32, b: i32) -> bool {
    update(|s| s.set_zone(device, zone, pct_color(r, g, b)))
}

#[no_mangle]
pub extern "C" fn LogiLedShutdown() {
    st().reset();
    crate::release_all();
}
