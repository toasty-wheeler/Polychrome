//! Rendering: the user's own effects and mapping game (Chroma SDK) frames onto
//! a device's LEDs.

use crate::devices::{DeviceDesc, Hint};
use crate::settings::{Color, DeviceSettings, EffectKind, Fx};
use chroma_types::{ChromaKind, Rgb};

pub fn rgb(c: [u8; 3]) -> Rgb {
    Rgb::new(c[0], c[1], c[2])
}

/// Normalised (0..1) position of every LED within the device layout.
#[cfg(test)]
pub fn normalised(desc: &DeviceDesc) -> Vec<(f32, f32)> {
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for l in &desc.leds {
        x0 = x0.min(l.x);
        x1 = x1.max(l.x);
        y0 = y0.min(l.y);
        y1 = y1.max(l.y);
    }
    let n = |v: f32, a: f32, b: f32| if b - a < 1e-3 { 0.5 } else { (v - a) / (b - a) };
    desc.leds
        .iter()
        .map(|l| (n(l.x, x0, x1), n(l.y, y0, y1)))
        .collect()
}

fn hash(i: usize, k: u64) -> f32 {
    let mut x =
        (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ k.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 29;
    (x & 0xFFFF) as f32 / 65535.0
}

/// Live inputs for the reactive effects, gathered once per frame.
#[derive(Default)]
pub struct Live {
    /// Key presses as world points: x, y, age in seconds, press number.
    pub presses: Vec<(f32, f32, f32, u32)>,
    pub audio: Option<crate::inputs::audio::Level>,
    pub screen: Option<crate::inputs::screen::Grid>,
    /// Smoothed temperatures for the Temperature effect, by the effect's
    /// sensor setting ("" = the CPU).
    pub temps: std::collections::HashMap<String, f32>,
}

/// Where `t` sits between `lo` and `hi`, 0..1.
pub fn temp_frac(t: f32, lo: f32, hi: f32) -> f32 {
    ((t - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0)
}

/// Colour at `u` along the palette. Cyclic palettes wrap from the last
/// colour back to the first; others clamp at both ends.
pub fn pal(p: &[Color], u: f32, cyclic: bool) -> Rgb {
    match p.len() {
        0 => Rgb::BLACK,
        1 => rgb(p[0]),
        n => {
            let (seg, f) = if cyclic {
                let x = u.rem_euclid(1.0) * n as f32;
                (x.floor() as usize % n, x.fract())
            } else {
                let x = u.clamp(0.0, 1.0) * (n - 1) as f32;
                let i = (x.floor() as usize).min(n - 2);
                (i, x - i as f32)
            };
            let a = rgb(p[seg]);
            let b = rgb(p[(seg + 1) % n]);
            a.lerp(b, f)
        }
    }
}

/// Smooth 1D value noise, roughly 0..1.
fn noise(x: f32, k: u64) -> f32 {
    let i = x.floor();
    let f = x - i;
    let f = f * f * (3.0 - 2.0 * f);
    let a = hash(i as i64 as usize, k);
    let b = hash((i as i64 + 1) as usize, k);
    a + (b - a) * f
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Render `fx` onto the LEDs `idx` (world centres `world`) into `out`.
pub fn render_fx(fx: &Fx, idx: &[usize], world: &[(f32, f32)], rings: &[u16], t: f32, live: &Live, out: &mut [Rgb]) {
    render_fx_in(fx, idx, world, rings, t, live, out, None)
}

/// [`render_fx`] measured against `frame` (x0, y0, x1, y1) instead of the
/// LEDs' own extent, so several devices inside one box share one effect.
#[allow(clippy::too_many_arguments)]
pub fn render_fx_in(fx: &Fx, idx: &[usize], world: &[(f32, f32)], rings: &[u16], t: f32, live: &Live, out: &mut [Rgb], frame: Option<(f32, f32, f32, f32)>) {
    if idx.is_empty() {
        return;
    }
    let p = fx.palette();
    let bg = rgb(fx.color2);
    let sp = fx.speed.max(0.05);
    let size = fx.size.max(0.05);
    let pts: Vec<(f32, f32)> = idx.iter().map(|&i| world.get(i).copied().unwrap_or_default()).collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in &pts {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    if let Some(f) = frame {
        (x0, y0, x1, y1) = f;
    }
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let a = fx.direction.to_radians();
    let dir = (a.cos(), a.sin());
    // Extent of the LEDs along the direction, for effects measured 0..1.
    let proj = |x: f32, y: f32| x * dir.0 + y * dir.1;
    let (mut p0, mut p1) = (f32::MAX, f32::MIN);
    for (x, y) in frame.map(|_| vec![(x0, y0), (x1, y0), (x0, y1), (x1, y1)]).as_ref().unwrap_or(&pts) {
        let v = proj(*x, *y);
        p0 = p0.min(v);
        p1 = p1.max(v);
    }
    let along = |x: f32, y: f32| -> Option<f32> {
        if p1 - p0 < 0.5 {
            None
        } else {
            Some((proj(x, y) - p0) / (p1 - p0))
        }
    };
    let mut put = |k: usize, c: Rgb| {
        if let Some(o) = out.get_mut(idx[k]) {
            *o = c;
        }
    };
    match fx.effect {
        EffectKind::Off => (0..idx.len()).for_each(|k| put(k, Rgb::BLACK)),
        EffectKind::Static | EffectKind::Custom => (0..idx.len()).for_each(|k| put(k, rgb(p[0]))),
        EffectKind::Breathing => {
            let cycle = 4.0 / sp;
            let n = (t / cycle).floor() as usize;
            let phase = (t / cycle).fract();
            let v = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
            let c = bg.lerp(rgb(p[n % p.len()]), v);
            (0..idx.len()).for_each(|k| put(k, c));
        }
        EffectKind::Spectrum => {
            let c = pal(&p, t * sp * 0.08 * 6.0 / p.len().max(1) as f32, true);
            (0..idx.len()).for_each(|k| put(k, c));
        }
        EffectKind::Wave => {
            // Runs across the whole canvas, so it flows from device to device.
            let len = 28.0 * size;
            for (k, (x, y)) in pts.iter().enumerate() {
                put(k, pal(&p, proj(*x, *y) / len - t * sp * 0.25, true));
            }
        }
        EffectKind::Wheel => {
            let spokes = size.round().max(1.0);
            let spread = fx.spread.clamp(0.05, 1.0);
            let turn = if fx.reverse { -1.0 } else { 1.0 };
            // "Each fan": every ring spins around its own centre.
            let mut centres: std::collections::HashMap<u16, (f32, f32, f32)> = Default::default();
            if fx.variant == 1 {
                for (k, (x, y)) in pts.iter().enumerate() {
                    let r = rings.get(idx[k]).copied().unwrap_or(0);
                    if r != 0 {
                        let e = centres.entry(r).or_default();
                        *e = (e.0 + x, e.1 + y, e.2 + 1.0);
                    }
                }
            }
            for (k, (x, y)) in pts.iter().enumerate() {
                let r = rings.get(idx[k]).copied().unwrap_or(0);
                let (ox, oy) = match centres.get(&r) {
                    Some((sx, sy, n)) => (sx / n, sy / n),
                    None => (cx, cy),
                };
                let ang = (y - oy).atan2(x - ox) / std::f32::consts::TAU;
                put(k, pal(&p, ang * spokes * spread - turn * t * sp * 0.25 * spread.max(0.3), true));
            }
        }
        EffectKind::Tidal => {
            let flow = if fx.reverse { -1.0 } else { 1.0 };
            for (k, (x, y)) in pts.iter().enumerate() {
                let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
                put(k, pal(&p, d / (10.0 * size) - flow * t * sp * 0.3, true));
            }
        }
        EffectKind::Ripple => {
            let v = 18.0 * sp; // world units per second
            let w = 1.4 * size;
            for (k, (x, y)) in pts.iter().enumerate() {
                let mut best = (0.0f32, Rgb::BLACK);
                for (px, py, age, n) in &live.presses {
                    let r = age * v;
                    let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                    let fade = (1.0 - age / 2.5).clamp(0.0, 1.0);
                    let e = (-((d - r) / w).powi(2)).exp() * fade;
                    if e > best.0 {
                        best = (e, rgb(p[*n as usize % p.len()]));
                    }
                }
                put(k, bg.lerp(best.1, best.0));
            }
        }
        EffectKind::Reactive => {
            let dur = 1.5 / sp;
            let r = 0.9 * size;
            for (k, (x, y)) in pts.iter().enumerate() {
                let mut best = (0.0f32, Rgb::BLACK);
                for (px, py, age, n) in &live.presses {
                    let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                    let e = (1.0 - age / dur).clamp(0.0, 1.0).powf(1.5)
                        * (1.0 - smoothstep(r * 0.4, r, d));
                    if e > best.0 {
                        best = (e, rgb(p[*n as usize % p.len()]));
                    }
                }
                put(k, bg.lerp(best.1, best.0));
            }
        }
        EffectKind::Starlight => {
            let cycle = 3.0 / sp;
            for (k, &i) in idx.iter().enumerate() {
                // Each LED may twinkle once per cycle, at its own moment.
                let off = hash(i, 7) * cycle;
                let n = ((t + off) / cycle).floor() as u64;
                let phase = ((t + off) % cycle) / cycle;
                let lit = hash(i, n) < fx.density.clamp(0.02, 1.0);
                let v = if lit { (phase * std::f32::consts::PI).sin().powi(2) } else { 0.0 };
                let c = rgb(p[(hash(i, n.wrapping_add(99)) * p.len() as f32) as usize % p.len()]);
                put(k, bg.lerp(c, v));
            }
        }
        EffectKind::Fire => {
            // Height 0 at the base, 1 at the tip side; flames flicker sideways.
            let perp = (-dir.1, dir.0);
            for (k, (x, y)) in pts.iter().enumerate() {
                let h = along(*x, *y).map(|h| 1.0 - h);
                let lat = x * perp.0 + y * perp.1;
                let n = noise(lat * 0.7 + 13.0, 1) * 0.6 + noise(lat * 1.9 - t * sp * 2.0, 2) * 0.4;
                let flick = noise(t * sp * 6.0 + lat * 0.5, 3);
                let heat = match h {
                    Some(h) => {
                        let top = (0.35 + 0.65 * n) * size;
                        (1.0 - h / top.max(0.05)).clamp(0.0, 1.0) * (0.75 + 0.25 * flick)
                    }
                    None => 0.45 + 0.5 * flick * n,
                };
                put(k, pal(&p, heat, false));
            }
        }
        EffectKind::AudioMeter => {
            let lv = live.audio.unwrap_or_default();
            let gain = size;
            let perp = (-dir.1, dir.0);
            let (mut q0, mut q1) = (f32::MAX, f32::MIN);
            for (x, y) in &pts {
                let v = x * perp.0 + y * perp.1;
                q0 = q0.min(v);
                q1 = q1.max(v);
            }
            let bars = q1 - q0 >= 2.0 && p1 - p0 >= 1.5;
            for (k, (x, y)) in pts.iter().enumerate() {
                let (h, level) = if bars {
                    let b = ((x * perp.0 + y * perp.1 - q0) / (q1 - q0) * (crate::inputs::audio::BANDS - 1) as f32)
                        .round() as usize;
                    let h = along(*x, *y).unwrap_or(0.0);
                    (h, lv.bands[b.min(crate::inputs::audio::BANDS - 1)])
                } else {
                    // A strip or ring: fill along its longest side.
                    let h = along(*x, *y).unwrap_or_else(|| {
                        if x1 - x0 >= y1 - y0 {
                            (x - x0) / (x1 - x0).max(1e-3)
                        } else {
                            1.0 - (y - y0) / (y1 - y0).max(1e-3)
                        }
                    });
                    (h, lv.level)
                };
                let level = (level * gain).clamp(0.0, 1.0);
                put(k, if h <= level + 1e-3 && level > 0.02 { pal(&p, h, false) } else { bg });
            }
        }
        EffectKind::Temperature => {
            let Some(&temp) = live.temps.get(&fx.temp_sensor) else {
                // No reading yet: a dim grey, so a missing sensor never looks "cool".
                (0..idx.len()).for_each(|k| put(k, Rgb::new(24, 24, 24)));
                return;
            };
            let u = temp_frac(temp, fx.temp_lo, fx.temp_hi);
            if fx.variant == 1 {
                for (k, (x, y)) in pts.iter().enumerate() {
                    let h = along(*x, *y).unwrap_or_else(|| {
                        if x1 - x0 >= y1 - y0 {
                            (x - x0) / (x1 - x0).max(1e-3)
                        } else {
                            1.0 - (y - y0) / (y1 - y0).max(1e-3)
                        }
                    });
                    put(k, if h <= u + 1e-3 { pal(&p, h, false) } else { bg });
                }
            } else {
                let c = pal(&p, u, false);
                (0..idx.len()).for_each(|k| put(k, c));
            }
        }
        EffectKind::Visor => {
            // A band sweeps from one end to the other and back. Across the
            // band the colour blends from the leading colour to the trailing
            // one; on each reversal the two swap, so the same colour leads.
            let (c0, c1) = (rgb(p[0]), rgb(p[1 % p.len()]));
            let width = (0.22 * size).clamp(0.03, 1.5);
            let phase = t * sp * 0.45;
            let pass = phase.floor() as i64;
            let f = phase.fract();
            let f = f * f * (3.0 - 2.0 * f); // ease at the ends
            let forward = pass.rem_euclid(2) == 0;
            let pos = if forward { f } else { 1.0 - f };
            let (lead, trail) = if pass.rem_euclid(2) == 0 { (c0, c1) } else { (c1, c0) };
            // The band travels far enough to leave the device completely.
            let centre = -width / 2.0 + pos * (1.0 + width);
            for (k, (x, y)) in pts.iter().enumerate() {
                let u = along(*x, *y).unwrap_or(0.5);
                // 0 at the trailing edge, 1 at the leading edge.
                let d = (u - centre) / width;
                let d = if forward { d } else { -d } + 0.5;
                if !(0.0..=1.0).contains(&d) {
                    put(k, bg);
                    continue;
                }
                let edge = 1.0 - (2.0 * d - 1.0).abs().powi(4);
                put(k, bg.lerp(trail.lerp(lead, d), edge));
            }
        }
        EffectKind::Lightning => {
            // Each slot of time may hold one strike: a bright flash with a
            // weaker second stroke, both decaying quickly.
            let slot = 1.4 / sp;
            let chance = fx.density.clamp(0.02, 1.0);
            let strike = |seed: usize| -> (f32, Rgb) {
                let n = (t / slot).floor() as i64;
                let mut best = (0.0f32, Rgb::BLACK);
                for m in [n - 1, n] {
                    if m < 0 {
                        continue;
                    }
                    let m = m as u64;
                    if hash(seed, m * 4 + 1) > chance {
                        continue;
                    }
                    let age = t - (m as f32 + hash(seed, m * 4 + 2) * 0.85) * slot;
                    if age < 0.0 {
                        continue;
                    }
                    let mut v = (-age * 9.0).exp();
                    if age > 0.11 {
                        v = v.max(0.75 * (-(age - 0.11) * 7.0).exp());
                    }
                    if v > best.0 {
                        best = (v, rgb(p[(hash(seed, m * 4 + 3) * p.len() as f32) as usize % p.len()]));
                    }
                }
                best
            };
            if fx.variant == 1 {
                for (k, &i) in idx.iter().enumerate() {
                    let (v, c) = strike(i + 1);
                    put(k, bg.lerp(c, v));
                }
            } else {
                // Same seed everywhere: every device flashes together.
                let (v, c) = strike(0);
                (0..idx.len()).for_each(|k| put(k, bg.lerp(c, v)));
            }
        }
        EffectKind::Plasma => {
            // Overlapping travelling sine fields over world positions, so
            // one field flows across all devices.
            let s = 4.0 * size;
            let tt = t * sp * 0.7;
            for (k, (x, y)) in pts.iter().enumerate() {
                let (u, v) = (x / s, y / s);
                let mut f = (u + tt).sin()
                    + (v * 1.3 - tt * 0.8).sin()
                    + ((u + v) * 0.7 + tt * 1.2).sin();
                let (dx, dy) = (u - 3.0 * (tt * 0.31).sin(), v - 2.0 * (tt * 0.23).cos());
                f += ((dx * dx + dy * dy).sqrt() * 1.6 - tt).sin();
                put(k, pal(&p, f / 8.0 + 0.5 + tt * 0.05, true));
            }
        }
        EffectKind::Ambient => {
            let Some(g) = &live.screen else {
                (0..idx.len()).for_each(|k| put(k, Rgb::BLACK));
                return;
            };
            let sat = 1.0 + fx.density.clamp(0.0, 1.0) * 1.5;
            let boost = |c: Rgb| {
                let l = 0.299 * c.r as f32 + 0.587 * c.g as f32 + 0.114 * c.b as f32;
                let f = |v: u8| (l + (v as f32 - l) * sat).clamp(0.0, 255.0) as u8;
                Rgb::new(f(c.r), f(c.g), f(c.b))
            };
            let avg = boost(g.average());
            // Screen edges: the colour of a band along the screen edge nearest
            // the LED, `depth` deep.
            let depth = (0.12 * size).clamp(0.02, 0.5);
            let edge = |u: f32, v: f32| -> Rgb {
                let d = [u, 1.0 - u, v, 1.0 - v];
                let e = (0..4).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0);
                let mut s = [0.0f32; 3];
                let mut n = 0.0;
                for i in 0..4 {
                    let k = (i as f32 + 0.5) / 4.0 * depth;
                    for j in [-0.03f32, 0.0, 0.03] {
                        let (uu, vv) = match e {
                            0 => (k, v + j),
                            1 => (1.0 - k, v + j),
                            2 => (u + j, k),
                            _ => (u + j, 1.0 - k),
                        };
                        let c = g.at(uu, vv);
                        s[0] += c.r as f32;
                        s[1] += c.g as f32;
                        s[2] += c.b as f32;
                        n += 1.0;
                    }
                }
                boost(Rgb::new((s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8))
            };
            for (k, (x, y)) in pts.iter().enumerate() {
                let c = if fx.variant == 1 {
                    avg
                } else if fx.variant == 2 {
                    let u = if x1 - x0 < 1e-3 { 0.5 } else { (x - x0) / (x1 - x0) };
                    // A straight strip (no height) takes the top edge.
                    let v = if y1 - y0 < 1e-3 { 0.0 } else { (y - y0) / (y1 - y0) };
                    edge(u, v)
                } else {
                    let u = if x1 - x0 < 1e-3 { 0.5 } else { (x - x0) / (x1 - x0) };
                    let v = if y1 - y0 < 1e-3 { 0.5 } else { (y - y0) / (y1 - y0) };
                    boost(g.at(u, v))
                };
                put(k, c);
            }
        }
    }
}

/// Render the device's own effect plus its zones at time `t` (seconds).
/// Returns per-LED colours (before brightness) and the hardware hint.
pub fn render_user(desc: &DeviceDesc, world: &[(f32, f32)], s: &DeviceSettings, t: f32, live: &Live) -> (Vec<Rgb>, Hint) {
    let n = desc.leds.len();
    let rings: Vec<u16> = desc.leds.iter().map(|l| l.ring).collect();
    let all: Vec<usize> = (0..n).collect();
    let mut out = vec![Rgb::BLACK; n];
    let fx = &s.fx;
    if fx.effect == EffectKind::Custom {
        let bg = rgb(fx.color2);
        for (i, l) in desc.leds.iter().enumerate() {
            out[i] = s.custom.get(&l.name).map(|c| rgb(*c)).unwrap_or(bg);
        }
    } else {
        render_fx(fx, &all, world, &rings, t, live, &mut out);
    }
    let mut zoned = false;
    for z in &s.zones {
        let idx: Vec<usize> = desc
            .leds
            .iter()
            .enumerate()
            .filter(|(_, l)| z.leds.contains(&l.name))
            .map(|(i, _)| i)
            .collect();
        zoned |= !idx.is_empty();
        render_fx(&z.fx, &idx, world, &rings, t, live, &mut out);
    }
    let p = fx.palette();
    let uniform = || out.first().filter(|c| out.iter().all(|x| x == *c)).copied();
    let hint = if zoned {
        Hint::Frame
    } else {
        match fx.effect {
            EffectKind::Off => Hint::Off,
            EffectKind::Static => Hint::Static(rgb(p[0])),
            EffectKind::Breathing if p.len() == 1 && fx.color2 == [0, 0, 0] => Hint::Breathing(rgb(p[0]), fx.speed.max(0.05)),
            EffectKind::Spectrum if p == crate::settings::RAINBOW => Hint::Spectrum(fx.speed.max(0.05)),
            EffectKind::Custom => uniform().map(Hint::Static).unwrap_or(Hint::Frame),
            _ => Hint::Frame,
        }
    };
    (out, hint)
}

/// Sample a Chroma grid at a normalised position (nearest cell).
fn sample(kind: ChromaKind, grid: &[u32], x: f32, y: f32) -> Rgb {
    let (rows, cols) = kind.grid();
    let (r0, r1, c0, c1) = match kind {
        // Skip the macro column / empty edges so the main block spans the device.
        ChromaKind::Keyboard => (0, 5, 1, 20),
        _ => (0, rows - 1, 0, cols - 1),
    };
    let r = r0 + ((r1 - r0) as f32 * y).round() as usize;
    let c = c0 + ((c1 - c0) as f32 * x).round() as usize;
    Rgb::from_colorref(grid.get(r * cols + c).copied().unwrap_or(0))
}

/// For mirroring the keyboard onto other devices: the brightest colour in the
/// keyboard column under the LED, so sparse highlights still show up.
fn keyboard_column(grid: &[u32], x: f32) -> Rgb {
    let c = 1 + (19.0 * x).round() as usize;
    let mut best = Rgb::BLACK;
    let mut best_v = -1i32;
    for r in 0..6 {
        let px = Rgb::from_colorref(grid.get(r * 22 + c).copied().unwrap_or(0));
        let v = px.r as i32 + px.g as i32 + px.b as i32;
        if v > best_v {
            best_v = v;
            best = px;
        }
    }
    best
}

/// Map a game frame of category `kind` onto the device's LEDs.
pub fn map_game(desc: &DeviceDesc, pos: &[(f32, f32)], kind: ChromaKind, grid: &[u32]) -> Vec<Rgb> {
    desc.leds
        .iter()
        .zip(pos)
        .map(|(l, (x, y))| {
            if kind == desc.kind {
                if let Some(i) = l.chroma {
                    return Rgb::from_colorref(grid.get(i).copied().unwrap_or(0));
                }
            }
            if kind == ChromaKind::Keyboard && desc.kind != ChromaKind::Keyboard {
                keyboard_column(grid, *x)
            } else {
                sample(kind, grid, *x, *y)
            }
        })
        .collect()
}

pub fn scale(colors: &mut [Rgb], f: f32) {
    if f < 0.999 {
        for c in colors {
            *c = c.scale(f);
        }
    }
}

/// Preview of a device's built-in effect (the device animates it itself;
/// this only approximates it on screen) plus the hint that selects it.
pub fn render_hw(desc: &DeviceDesc, world: &[(f32, f32)], hw: &crate::settings::HwFx, t: f32) -> (Vec<Rgb>, Hint) {
    let n = desc.leds.len();
    let rings: Vec<u16> = desc.leds.iter().map(|l| l.ring).collect();
    let all: Vec<usize> = (0..n).collect();
    let mut out = vec![Rgb::BLACK; n];
    let name = hw.mode.to_ascii_lowercase();
    let user = if hw.colors.is_empty() { vec![[255, 0, 0]] } else { hw.colors.clone() };
    let rainbow = crate::settings::RAINBOW.to_vec();
    let speed = 0.3 + hw.speed.clamp(0.0, 1.0) * 2.2;
    let mut fx = Fx { speed, ..Fx::default() };
    let has = |k: &str| name.contains(k);
    if has("wave") || has("rainbow") {
        fx.set_effect(EffectKind::Wave);
        fx.colors = rainbow;
    } else if has("cycle") {
        fx.set_effect(EffectKind::Spectrum);
        fx.colors = rainbow;
    } else if has("shift") {
        fx.set_effect(EffectKind::Spectrum);
        fx.colors = user.clone();
    } else if has("pulse") || has("breath") || has("flash") {
        fx.set_effect(EffectKind::Breathing);
        fx.colors = user.clone();
        fx.color2 = [0, 0, 0];
        if has("flash") {
            fx.speed *= 3.0;
        }
    } else if has("gradient") || has("tricolor") || user.len() > 1 {
        // Colours laid across the device, not moving.
        for (k, &i) in all.iter().enumerate() {
            let u = if n > 1 { k as f32 / (n - 1) as f32 } else { 0.0 };
            let j = ((u * user.len() as f32) as usize).min(user.len() - 1);
            let c = if has("gradient") { pal(&user, u, false) } else { rgb(user[j]) };
            out[i] = c;
        }
        return (out, hint_for(desc, hw, &user));
    } else {
        fx.set_effect(EffectKind::Static);
        fx.colors = user.clone();
        fx.color = user[0];
    }
    render_fx(&fx, &all, world, &rings, t, &Live::default(), &mut out);
    (out, hint_for(desc, hw, &user))
}

fn hint_for(desc: &DeviceDesc, hw: &crate::settings::HwFx, user: &[Color]) -> Hint {
    Hint::Hardware {
        mode: hw.mode.clone(),
        speed: hw.speed,
        colors: user.iter().map(|c| rgb(*c)).collect(),
        reverse: desc.leds.iter().map(|l| hw.reversed.contains(&l.name)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Led;

    fn desc(leds: Vec<Led>, kind: ChromaKind) -> DeviceDesc {
        DeviceDesc {
            hw_modes: Vec::new(),
            argb_headers: 0,
            key: "t".into(),
            name: "t".into(),
            vendor: "".into(),
            backend: "test",
            kind,
            leds,
            firmware: None,
            serial: None,
            notes: vec![],
        }
    }

    #[test]
    fn mirror_keyboard_onto_strip() {
        let d = desc(
            (0..10).map(|i| Led::at("x", i as f32, 0.0)).collect(),
            ChromaKind::ChromaLink,
        );
        let pos = normalised(&d);
        let mut grid = vec![0u32; 132];
        grid[3 * 22 + 1] = 0x0000FF; // red on the far left
        let out = map_game(&d, &pos, ChromaKind::Keyboard, &grid);
        assert_eq!(out[0], Rgb::new(255, 0, 0));
        assert_eq!(out[9], Rgb::BLACK);
    }

    #[test]
    fn explicit_cells() {
        let mut l = Led::at("Logo", 0.0, 0.0);
        l.chroma = Some(7 * 7 + 3);
        let d = desc(vec![l], ChromaKind::Mouse);
        let mut grid = vec![0u32; 63];
        grid[7 * 7 + 3] = 0x00FF00;
        assert_eq!(
            map_game(&d, &normalised(&d), ChromaKind::Mouse, &grid)[0],
            Rgb::new(0, 255, 0)
        );
    }

    #[test]
    fn zones_override_their_leds() {
        let d = desc(
            (0..4).map(|i| Led::at(&format!("L{i}"), i as f32, 0.0)).collect(),
            ChromaKind::ChromaLink,
        );
        let mut s = DeviceSettings::default();
        s.fx.set_effect(EffectKind::Static);
        s.fx.colors = vec![[0, 0, 255]];
        let mut fx = s.fx.clone();
        fx.colors = vec![[255, 0, 0]];
        s.zones.push(crate::settings::Zone { name: "z".into(), leds: vec!["L1".into(), "L2".into()], fx });
        let pos = normalised(&d);
        let (c, hint) = render_user(&d, &pos, &s, 0.0, &Live::default());
        assert_eq!(c, vec![Rgb::new(0, 0, 255), Rgb::new(255, 0, 0), Rgb::new(255, 0, 0), Rgb::new(0, 0, 255)]);
        assert_eq!(hint, Hint::Frame);
    }

    #[test]
    fn cyclic_palette_wraps() {
        let p = [[255, 0, 0], [0, 0, 255]];
        assert_eq!(pal(&p, 0.0, true), Rgb::new(255, 0, 0));
        assert_eq!(pal(&p, 0.5, true), Rgb::new(0, 0, 255));
        assert_eq!(pal(&p, 1.0, true), Rgb::new(255, 0, 0));
        assert_eq!(pal(&p, 1.0, false), Rgb::new(0, 0, 255));
    }

    #[test]
    fn effects_render_every_led() {
        let d = desc(
            (0..5).map(|i| Led::at("x", i as f32, 0.0)).collect(),
            ChromaKind::ChromaLink,
        );
        let pos = normalised(&d);
        for e in EffectKind::ALL {
            let mut s = DeviceSettings::default();
            s.fx.set_effect(e);
            assert_eq!(render_user(&d, &pos, &s, 1.3, &Live::default()).0.len(), 5);
        }
    }

    #[test]
    fn ambilight_takes_the_nearest_screen_edge() {
        use crate::devices::skydimo;
        // Left half of the screen red, right half blue.
        let (w, h) = (crate::inputs::screen::W, crate::inputs::screen::H);
        let px = (0..w * h).map(|i| if i % w < w / 2 { [255.0, 0.0, 0.0] } else { [0.0, 0.0, 255.0] }).collect();
        let live = Live { screen: Some(crate::inputs::screen::Grid { px }), ..Live::default() };
        let leds = skydimo::leds(&skydimo::preview_layout());
        let world: Vec<(f32, f32)> = leds.iter().map(|l| (l.x + l.w / 2.0, l.y + 0.5)).collect();
        let mut fx = Fx::default();
        fx.set_effect(EffectKind::Ambient);
        fx.variant = 2;
        fx.density = 0.0;
        let idx: Vec<usize> = (0..leds.len()).collect();
        let mut out = vec![Rgb::BLACK; leds.len()];
        render_fx(&fx, &idx, &world, &[], 0.0, &live, &mut out);
        for (l, c) in leds.iter().zip(&out) {
            if l.name.starts_with("Right ") {
                assert_eq!(*c, Rgb::new(0, 0, 255), "{}", l.name);
            }
            if l.name.starts_with("Left ") {
                assert_eq!(*c, Rgb::new(255, 0, 0), "{}", l.name);
            }
        }
    }

    #[test]
    fn wheel_spins_each_fan_on_its_own() {
        // Two 8-LED rings side by side.
        let leds = crate::devices::aura::board_layout(0, &[(16, 2)]);
        let world: Vec<(f32, f32)> = leds.iter().map(|l| (l.x + l.w / 2.0, l.y + 0.5)).collect();
        let rings: Vec<u16> = leds.iter().map(|l| l.ring).collect();
        assert_eq!(rings.iter().filter(|r| **r == 1).count(), 8);
        let mut fx = Fx::default();
        fx.set_effect(EffectKind::Wheel);
        fx.variant = 1;
        fx.spread = 0.25;
        let idx: Vec<usize> = (0..16).collect();
        let mut out = vec![Rgb::BLACK; 16];
        render_fx(&fx, &idx, &world, &rings, 0.0, &Live::default(), &mut out);
        // Same spot on both fans, same colour.
        for k in 0..8 {
            let (a, b) = (out[k], out[k + 8]);
            let d = (a.r as i32 - b.r as i32).abs() + (a.g as i32 - b.g as i32).abs() + (a.b as i32 - b.b as i32).abs();
            assert!(d <= 3, "LED {k}: {a:?} vs {b:?}");
        }
    }

    #[test]
    fn background_is_one_field_across_devices() {
        use crate::settings::Background;
        let mut bg = Background { on: true, rect: [0.0, 0.0, 20.0, 4.0], ..Background::default() };
        bg.fx.set_effect(EffectKind::Wave);
        // Two "devices" side by side and one LED where both have one.
        let a = [(2.0, 1.0), (6.0, 1.0), (9.0, 2.0)];
        let b = [(9.0, 2.0), (14.0, 3.0)];
        let mut ca = vec![Rgb::BLACK; 3];
        let mut cb = vec![Rgb::BLACK; 2];
        render_fx_in(&bg.fx, &[0, 1, 2], &a, &[0; 3], 0.7, &Live::default(), &mut ca, bg.frame());
        render_fx_in(&bg.fx, &[0, 1], &b, &[0; 2], 0.7, &Live::default(), &mut cb, bg.frame());
        assert_eq!(ca[2], cb[0], "same spot, same colour, whichever device");
        assert_ne!(ca[0], cb[1]);
        // Coverage: most LEDs inside.
        assert!(bg.covers(&a));
        assert!(!bg.covers(&[(1.0, 1.0), (25.0, 1.0), (30.0, 1.0)]));
        assert!(!bg.covers(&[]));
        bg.on = false;
        assert!(!bg.covers(&a));
    }
}
