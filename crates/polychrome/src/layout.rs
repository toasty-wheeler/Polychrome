//! Where every device and LED sits on the shared canvas.
//!
//! World units are key widths (about 19 mm). A device is placed by an anchor
//! (`Placement`) plus a quarter-turn rotation around that anchor; its LEDs sit
//! at their device-local centres, which the user can override per LED. Moving
//! LEDs never moves the anchor, so the rest of the device stays put.

use crate::devices::DeviceDesc;
use crate::settings::DeviceSettings;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    /// Quarter turns clockwise (0..=3).
    #[serde(default)]
    pub rot: u8,
}

/// Rotate a vector by `rot` quarter turns clockwise (y points down).
/// Size of a screen's box on the canvas, in key units.
pub const SCREEN_W: f32 = 8.0;
pub const SCREEN_H: f32 = 4.25;

pub fn rotate(rot: u8, x: f32, y: f32) -> (f32, f32) {
    match rot & 3 {
        0 => (x, y),
        1 => (-y, x),
        2 => (-x, -y),
        _ => (y, -x),
    }
}

/// Inverse of [`rotate`]: world delta to device-local delta.
pub fn unrotate(rot: u8, x: f32, y: f32) -> (f32, f32) {
    rotate((4 - (rot & 3)) & 3, x, y)
}

/// LED centres in device-local units (user override or the device's layout).
pub fn local_centres(desc: &DeviceDesc, s: &DeviceSettings) -> Vec<(f32, f32)> {
    desc.leds
        .iter()
        .map(|l| match s.led_pos.get(&l.name) {
            Some(p) => (p[0], p[1]),
            None => (l.x + l.w / 2.0, l.y + 0.5),
        })
        .collect()
}

/// What a device looks like behind its LEDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Keyboard,
    Pump,
    Board,
    Gpu,
    Mouse,
    Mousemat,
    Headset,
    Keypad,
    Laptop,
    Ram,
    /// A monitor behind an ambilight frame.
    Monitor,
}

/// Box around a device's LEDs at their default positions (device-local).
fn led_box(desc: &DeviceDesc) -> Option<(f32, f32, f32, f32)> {
    let mut b: Option<(f32, f32, f32, f32)> = None;
    for l in &desc.leds {
        let (cx, cy) = default_centre(l);
        let (w, h) = led_size(l);
        b = Some(union(b, (cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0)));
    }
    b
}

/// Grows `b` to at least `w` x `h` around its centre.
fn at_least(b: (f32, f32, f32, f32), w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (cx, cy) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
    let (hw, hh) = (((b.2 - b.0) / 2.0).max(w / 2.0), ((b.3 - b.1) / 2.0).max(h / 2.0));
    (cx - hw, cy - hh, cx + hw, cy + hh)
}

/// Outlines picked by the device's Chroma type (mice, mats, headsets,
/// keypads), Blade laptops and RAM sticks.
fn typed_body(desc: &DeviceDesc) -> Option<(BodyKind, (f32, f32, f32, f32))> {
    use crate::devices::Shape;
    use chroma_types::ChromaKind;
    let b = led_box(desc)?;
    let keys = desc.leds.iter().any(|l| l.shape == Shape::Key);
    match desc.kind {
        ChromaKind::Mouse => Some((BodyKind::Mouse, at_least((b.0 - 0.3, b.1 - 1.35, b.2 + 0.3, b.3 + 0.4), 3.6, 5.6))),
        ChromaKind::Mousepad => Some((BodyKind::Mousemat, at_least((b.0 - 0.6, b.1 - 0.6, b.2 + 0.6, b.3 + 0.6), 8.0, 6.0))),
        ChromaKind::Headset => Some((BodyKind::Headset, at_least((b.0 - 0.6, b.1 - 0.5, b.2 + 0.6, b.3 + 0.9), 6.0, 4.6))),
        ChromaKind::Keypad if keys => Some((BodyKind::Keypad, (b.0 - 0.5, b.1 - 0.5, b.2 + 2.2, b.3 + 4.0))),
        ChromaKind::Keyboard if keys && desc.name.to_ascii_lowercase().contains("blade") => {
            Some((BodyKind::Laptop, (b.0 - 0.8, b.1 - 7.6, b.2 + 0.8, b.3 + 4.4)))
        }
        _ if crate::devices::skydimo::is_frame(desc) => Some((BodyKind::Monitor, (b.0, b.1, b.2, b.3 + 2.6))),
        _ if desc.leds.iter().all(|l| l.name.starts_with("DIMM ")) => Some((BodyKind::Ram, (b.0 - 0.15, b.1 - 0.35, b.2 + 0.15, b.3 + 2.2))),
        _ => None,
    }
}

fn default_centre(l: &crate::devices::Led) -> (f32, f32) {
    (l.x + l.w / 2.0, l.y + 0.5)
}

/// The device outline in device-local units, from its default LED layout.
pub fn body(desc: &DeviceDesc) -> Option<(BodyKind, (f32, f32, f32, f32))> {
    use crate::devices::Shape;
    let has = |s: Shape| desc.leds.iter().any(|l| l.shape == s);
    let lname = desc.name.to_ascii_lowercase();
    if let Some(t) = typed_body(desc) {
        return Some(t);
    }
    if has(Shape::Logo) || has(Shape::Ring) {
        let ring: Vec<(f32, f32)> = desc
            .leds
            .iter()
            .filter(|l| l.shape == Shape::Ring)
            .map(default_centre)
            .collect();
        let c = match desc.leds.iter().find(|l| l.shape == Shape::Logo) {
            Some(l) => default_centre(l),
            None => {
                let n = ring.len().max(1) as f32;
                (
                    ring.iter().map(|p| p.0).sum::<f32>() / n,
                    ring.iter().map(|p| p.1).sum::<f32>() / n,
                )
            }
        };
        let r = ring
            .iter()
            .map(|p| ((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt())
            .fold(1.2_f32, f32::max)
            + 0.9;
        return Some((BodyKind::Pump, (c.0 - r, c.1 - r, c.0 + r, c.1 + r)));
    }
    if has(Shape::Fan)
        || ["geforce", "radeon", "rtx", "gtx"]
            .iter()
            .any(|g| lname.contains(g))
    {
        use crate::devices::openrgb::{CARD_H, CARD_W};
        return Some((BodyKind::Gpu, (0.0, 0.0, CARD_W, CARD_H)));
    }
    if desc
        .leds
        .iter()
        .any(|l| l.shape == Shape::Dot && l.name.starts_with("Board "))
    {
        use crate::devices::aura::{BOARD_H, BOARD_W};
        return Some((BodyKind::Board, (0.0, 0.0, BOARD_W, BOARD_H)));
    }
    if has(Shape::Key) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for l in desc.leds.iter().filter(|l| l.shape == Shape::Key) {
            b = (
                b.0.min(l.x),
                b.1.min(l.y),
                b.2.max(l.x + l.w),
                b.3.max(l.y + 1.0),
            );
        }
        return Some((
            BodyKind::Keyboard,
            (b.0 - 0.35, b.1 - 0.35, b.2 + 0.35, b.3 + 0.35),
        ));
    }
    None
}

/// Canvas size of an LED (before rotation).
pub fn led_size(l: &crate::devices::Led) -> (f32, f32) {
    use crate::devices::Shape;
    match l.shape {
        Shape::Fan => (3.5, 3.5),
        Shape::Logo => (2.0, 2.0),
        Shape::Dot => (l.w, l.w),
        _ => (l.w, 1.0),
    }
}

/// Map a device-local box to world (axis-aligned; rotations are quarter turns).
pub fn local_rect_to_world(p: Placement, r: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let (ax, ay) = rotate(p.rot, r.0, r.1);
    let (bx, by) = rotate(p.rot, r.2, r.3);
    (
        p.x + ax.min(bx),
        p.y + ay.min(by),
        p.x + ax.max(bx),
        p.y + ay.max(by),
    )
}

/// A device's LEDs in world units.
#[derive(Clone, Debug)]
pub struct Geom {
    /// Outline (world units), when the device has one.
    pub body: Option<(BodyKind, (f32, f32, f32, f32))>,
    pub place: Placement,
    pub centres: Vec<(f32, f32)>,
    /// Width/height of each LED (swapped when rotated a quarter turn).
    pub sizes: Vec<(f32, f32)>,
    /// (x0, y0, x1, y1) around all LEDs.
    pub bbox: (f32, f32, f32, f32),
}

pub fn geom_at(desc: &DeviceDesc, s: &DeviceSettings, p: Placement) -> Geom {
    if desc.leds.is_empty() && desc.backend == "Screen" {
        // Screens are a fixed 320×170 box and don't rotate.
        return Geom {
            centres: Vec::new(),
            sizes: Vec::new(),
            bbox: (p.x, p.y, p.x + SCREEN_W, p.y + SCREEN_H),
            body: None,
            place: p,
        };
    }
    let centres: Vec<(f32, f32)> = local_centres(desc, s)
        .into_iter()
        .map(|(x, y)| {
            let (rx, ry) = rotate(p.rot, x, y);
            (p.x + rx, p.y + ry)
        })
        .collect();
    let sizes: Vec<(f32, f32)> = desc
        .leds
        .iter()
        .map(|l| {
            let (w, h) = led_size(l);
            if p.rot & 1 == 1 {
                (h, w)
            } else {
                (w, h)
            }
        })
        .collect();
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for ((x, y), (w, h)) in centres.iter().zip(&sizes) {
        b.0 = b.0.min(x - w / 2.0);
        b.1 = b.1.min(y - h / 2.0);
        b.2 = b.2.max(x + w / 2.0);
        b.3 = b.3.max(y + h / 2.0);
    }
    let body = body(desc).map(|(k, r)| (k, local_rect_to_world(p, r)));
    if let Some((_, r)) = body {
        b = union((!centres.is_empty()).then_some(b), r);
    } else if centres.is_empty() {
        b = (p.x, p.y, p.x + 1.0, p.y + 1.0);
    }
    Geom {
        centres,
        sizes,
        bbox: b,
        body,
        place: p,
    }
}

/// World geometry using the device's saved placement (origin if none yet).
pub fn geom(desc: &DeviceDesc, s: &DeviceSettings) -> Geom {
    geom_at(desc, s, s.place.unwrap_or_default())
}

/// LED positions normalised (0..1) within the device's own extent, for
/// mapping game frames. Uses world orientation, so a strip turned upright
/// reads as a column.
pub fn normalise(g: &Geom) -> Vec<(f32, f32)> {
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for (x, y) in &g.centres {
        x0 = x0.min(*x);
        x1 = x1.max(*x);
        y0 = y0.min(*y);
        y1 = y1.max(*y);
    }
    let n = |v: f32, a: f32, b: f32| if b - a < 1e-3 { 0.5 } else { (v - a) / (b - a) };
    g.centres
        .iter()
        .map(|(x, y)| (n(*x, x0, x1), n(*y, y0, y1)))
        .collect()
}

/// Union of bounding boxes.
pub fn union(a: Option<(f32, f32, f32, f32)>, b: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    match a {
        None => b,
        Some(a) => (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)),
    }
}

/// Anchor that puts the device's top-left corner at (x, y).
pub fn anchor_for_corner(
    desc: &DeviceDesc,
    s: &DeviceSettings,
    rot: u8,
    x: f32,
    y: f32,
) -> Placement {
    let g = geom_at(
        desc,
        s,
        Placement {
            x: 0.0,
            y: 0.0,
            rot,
        },
    );
    Placement {
        x: x - g.bbox.0,
        y: y - g.bbox.1,
        rot,
    }
}

/// Lay devices out in rows, left to right, wrapping at `row_width` units.
pub fn arrange(devs: &[(&DeviceDesc, &DeviceSettings)], row_width: f32) -> Vec<Placement> {
    const GAP: f32 = 3.0;
    let (mut x, mut y, mut row_h) = (0.0f32, 0.0f32, 0.0f32);
    let mut out = Vec::new();
    for (d, s) in devs {
        let rot = s.place.map(|p| p.rot).unwrap_or(0);
        let g = geom_at(
            d,
            s,
            Placement {
                x: 0.0,
                y: 0.0,
                rot,
            },
        );
        let (w, h) = (g.bbox.2 - g.bbox.0, g.bbox.3 - g.bbox.1);
        if x > 0.0 && x + w > row_width {
            x = 0.0;
            y += row_h + GAP;
            row_h = 0.0;
        }
        out.push(anchor_for_corner(d, s, rot, x, y));
        x += w + GAP;
        row_h = row_h.max(h);
    }
    out
}

/// Round to a grid step.
pub fn snap(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Led;
    use chroma_types::ChromaKind;

    fn strip(n: usize) -> DeviceDesc {
        DeviceDesc {
            hw_modes: Vec::new(),
            argb_headers: 0,
            key: "s".into(),
            name: "s".into(),
            vendor: "".into(),
            backend: "test",
            kind: ChromaKind::ChromaLink,
            leds: (0..n)
                .map(|i| Led::at(format!("L{i}"), i as f32, 0.0))
                .collect(),
            firmware: None,
            serial: None,
            notes: vec![],
        }
    }

    #[test]
    fn rotation_round_trips() {
        for r in 0..4 {
            let (x, y) = rotate(r, 3.0, -1.5);
            assert_eq!(unrotate(r, x, y), (3.0, -1.5));
        }
    }

    #[test]
    fn upright_strip_is_a_column() {
        let d = strip(5);
        let mut s = DeviceSettings::default();
        s.place = Some(Placement {
            x: 10.0,
            y: 0.0,
            rot: 1,
        });
        let g = geom(&d, &s);
        assert!(g
            .centres
            .iter()
            .all(|(x, _)| (*x - g.centres[0].0).abs() < 1e-4));
        let n = normalise(&g);
        assert_eq!(n[0].1, 0.0);
        assert_eq!(n[4].1, 1.0);
    }

    #[test]
    fn led_override_moves_only_that_led() {
        let d = strip(3);
        let mut s = DeviceSettings::default();
        s.led_pos.insert("L1".into(), [1.5, 4.5]);
        let g = geom(&d, &s);
        assert_eq!(g.centres[0], (0.5, 0.5));
        assert_eq!(g.centres[1], (1.5, 4.5));
    }

    #[test]
    fn arrange_wraps_rows() {
        let (a, b) = (strip(20), strip(20));
        let s = DeviceSettings::default();
        let p = arrange(&[(&a, &s), (&b, &s)], 30.0);
        assert_eq!((p[0].x, p[0].y), (0.0, 0.0));
        assert!(p[1].y > 0.5 && p[1].x == 0.0);
    }
}
