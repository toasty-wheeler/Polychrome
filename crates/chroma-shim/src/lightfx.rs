//! Alienware LightFX 2 (games load `LightFX.dll` from their folder or System32).
//!
//! LightFX addresses lights by where they are: a 3x3x3 cube (front/middle/
//! rear x lower/middle/upper x left/centre/right). Polychrome looks at the
//! cube from the front, so each device is cut into a 3x3 grid of regions and
//! every region shows the colour of its column/row of the cube. Colours
//! collect until `LFX_Update`, as with the real runtime.

use crate::keys::rgb;
use chroma_types::{ChromaKind, Frame};
use core::ffi::c_char;
use std::sync::{Mutex, OnceLock};

type LfxResult = u32;
const OK: LfxResult = 0;
const FAILURE: LfxResult = 1;
const NOINIT: LfxResult = 2;
const NOLIGHTS: LfxResult = 4;
const BUFFSIZE: LfxResult = 5;
const DEVTYPE_DESKTOP: u8 = 0x02;

#[repr(C)]
pub struct LfxColor {
    red: u8,
    green: u8,
    blue: u8,
    brightness: u8,
}

#[repr(C)]
pub struct LfxPosition {
    x: u8,
    y: u8,
    z: u8,
}

#[derive(Default)]
struct Fx {
    init: bool,
    /// [vertical 0=lower..2=upper][horizontal 0=left..2=right]
    pending: [[Option<u32>; 3]; 3],
    shown: [[Option<u32>; 3]; 3],
}

fn st() -> std::sync::MutexGuard<'static, Fx> {
    static S: OnceLock<Mutex<Fx>> = OnceLock::new();
    S.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// 0xAARRGGBB with A = brightness. A zero brightness with a colour is taken
/// as full brightness: many games pass plain RGB.
fn from_packed(v: u32) -> u32 {
    let a = (v >> 24) as u8;
    let (r, g, b) = ((v >> 16) as u8, (v >> 8) as u8, v as u8);
    scaled(r, g, b, a)
}

fn scaled(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let a = if a == 0 { 255 } else { a as u32 };
    let s = |c: u8| (c as u32 * a / 255) as u8;
    rgb(s(r), s(g), s(b))
}

/// Regions touched by a location mask, as (vertical, horizontal).
fn regions(mask: u32) -> impl Iterator<Item = (usize, usize)> {
    (0..27).filter(move |b| mask & (1 << b) != 0).map(|b| ((b / 3) % 3, b % 3))
}

/// Colour of grid cell (row, col) of `kind` from the 3x3 regions.
fn sample(g: &[[Option<u32>; 3]; 3], kind: ChromaKind, row: usize, col: usize) -> u32 {
    let (rows, cols) = kind.grid();
    let h = col * 3 / cols;
    if rows == 1 {
        // A strip: middle row of the cube, else whichever row has a colour.
        return [1, 2, 0].iter().find_map(|&v| g[v][h]).unwrap_or(0);
    }
    let v = 2 - row * 3 / rows;
    g[v][h].unwrap_or(0)
}

impl Fx {
    fn show(&mut self) {
        self.shown = self.pending;
        let mut out = Vec::new();
        for kind in ChromaKind::ALL {
            let (rows, cols) = kind.grid();
            let mut f = Vec::with_capacity(rows * cols);
            for r in 0..rows {
                for c in 0..cols {
                    f.push(sample(&self.shown, kind, r, c));
                }
            }
            out.push((kind, Frame::Colors(f)));
        }
        crate::push(out);
    }
}

unsafe fn write_str(dst: *mut c_char, size: u32, s: &str) -> LfxResult {
    if dst.is_null() {
        return FAILURE;
    }
    if (size as usize) < s.len() + 1 {
        return BUFFSIZE;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, dst, s.len());
    *dst.add(s.len()) = 0;
    OK
}

const NAMES: [&str; 3] = ["Lower", "Middle", "Upper"];
const SIDES: [&str; 3] = ["left", "centre", "right"];

#[no_mangle]
pub extern "C" fn LFX_Initialize() -> LfxResult {
    crate::set_api("LightFX");
    st().init = true;
    OK
}

#[no_mangle]
pub extern "C" fn LFX_Release() -> LfxResult {
    *st() = Fx::default();
    crate::release_all();
    OK
}

#[no_mangle]
pub extern "C" fn LFX_Reset() -> LfxResult {
    let mut s = st();
    if !s.init {
        return NOINIT;
    }
    s.pending = [[Some(0); 3]; 3];
    OK
}

#[no_mangle]
pub extern "C" fn LFX_Update() -> LfxResult {
    let mut s = st();
    if !s.init {
        return NOINIT;
    }
    s.show();
    OK
}

#[no_mangle]
pub extern "C" fn LFX_UpdateDefault() -> LfxResult {
    let mut s = st();
    s.pending = Default::default();
    s.shown = Default::default();
    crate::release_all();
    OK
}

#[no_mangle]
pub unsafe extern "C" fn LFX_GetNumDevices(n: *mut u32) -> LfxResult {
    if n.is_null() {
        return FAILURE;
    }
    *n = 1;
    OK
}

#[no_mangle]
pub unsafe extern "C" fn LFX_GetDeviceDescription(dev: u32, desc: *mut c_char, size: u32, ty: *mut u8) -> LfxResult {
    if dev != 0 {
        return FAILURE;
    }
    if !ty.is_null() {
        *ty = DEVTYPE_DESKTOP;
    }
    write_str(desc, size, "Polychrome")
}

#[no_mangle]
pub unsafe extern "C" fn LFX_GetNumLights(dev: u32, n: *mut u32) -> LfxResult {
    if dev != 0 || n.is_null() {
        return FAILURE;
    }
    *n = 9;
    OK
}

/// Light i sits at row i / 3 (from the bottom), column i % 3.
#[no_mangle]
pub unsafe extern "C" fn LFX_GetLightDescription(dev: u32, light: u32, desc: *mut c_char, size: u32) -> LfxResult {
    if dev != 0 || light >= 9 {
        return NOLIGHTS;
    }
    let l = light as usize;
    write_str(desc, size, &format!("{} {}", NAMES[l / 3], SIDES[l % 3]))
}

#[no_mangle]
pub unsafe extern "C" fn LFX_GetLightLocation(dev: u32, light: u32, pos: *mut LfxPosition) -> LfxResult {
    if dev != 0 || light >= 9 || pos.is_null() {
        return NOLIGHTS;
    }
    *pos = LfxPosition { x: (light % 3) as u8, y: (light / 3) as u8, z: 0 };
    OK
}

#[no_mangle]
pub unsafe extern "C" fn LFX_GetLightColor(dev: u32, light: u32, col: *mut LfxColor) -> LfxResult {
    if dev != 0 || light >= 9 || col.is_null() {
        return NOLIGHTS;
    }
    let c = st().shown[light as usize / 3][light as usize % 3].unwrap_or(0);
    *col = LfxColor { red: c as u8, green: (c >> 8) as u8, blue: (c >> 16) as u8, brightness: 255 };
    OK
}

#[no_mangle]
pub unsafe extern "C" fn LFX_SetLightColor(dev: u32, light: u32, col: *const LfxColor) -> LfxResult {
    if dev != 0 || light >= 9 || col.is_null() {
        return NOLIGHTS;
    }
    let c = &*col;
    st().pending[light as usize / 3][light as usize % 3] = Some(scaled(c.red, c.green, c.blue, c.brightness));
    OK
}

#[no_mangle]
pub extern "C" fn LFX_Light(mask: u32, color: u32) -> LfxResult {
    let mut s = st();
    if !s.init {
        return NOINIT;
    }
    let c = from_packed(color);
    for (v, h) in regions(mask) {
        s.pending[v][h] = Some(c);
    }
    OK
}

// Morph and pulse are shown as their (first) colour.
#[no_mangle]
pub unsafe extern "C" fn LFX_SetLightActionColor(dev: u32, light: u32, _action: u32, col: *const LfxColor) -> LfxResult {
    LFX_SetLightColor(dev, light, col)
}
#[no_mangle]
pub unsafe extern "C" fn LFX_SetLightActionColorEx(dev: u32, light: u32, _action: u32, col: *const LfxColor, _col2: *const LfxColor) -> LfxResult {
    LFX_SetLightColor(dev, light, col)
}
#[no_mangle]
pub extern "C" fn LFX_ActionColor(mask: u32, _action: u32, color: u32) -> LfxResult {
    LFX_Light(mask, color)
}
#[no_mangle]
pub extern "C" fn LFX_ActionColorEx(mask: u32, _action: u32, color: u32, _color2: u32) -> LfxResult {
    LFX_Light(mask, color)
}
#[no_mangle]
pub extern "C" fn LFX_SetTiming(_ms: i32) -> LfxResult {
    OK
}
#[no_mangle]
pub unsafe extern "C" fn LFX_GetVersion(buf: *mut c_char, size: u32) -> LfxResult {
    write_str(buf, size, "2.0.0.0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_map_to_regions() {
        // LFX_ALL_LEFT hits the left column on every row.
        let r: Vec<_> = regions(0x0124_9249).collect();
        assert!(r.iter().all(|&(_, h)| h == 0) && r.len() == 9);
        let mut g = [[None; 3]; 3];
        g[2][2] = Some(7); // upper right
        assert_eq!(sample(&g, ChromaKind::Keyboard, 0, 21), 7);
        assert_eq!(sample(&g, ChromaKind::Keyboard, 5, 21), 0);
        assert_eq!(sample(&g, ChromaKind::Mousepad, 0, 19), 7);
        assert_eq!(from_packed(0x00FF_0000), rgb(255, 0, 0));
        assert_eq!(from_packed(0x80FF_0000), rgb(128, 0, 0));
    }
}
