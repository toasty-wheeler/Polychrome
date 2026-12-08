//! The Lighting panel: effect picker and per-effect settings (own spectrum,
//! speed, size, direction...). With LEDs selected on the canvas the panel
//! edits only those LEDs; they keep their own effect on top of the
//! device's. Devices with built-in effects (OpenRGB modes) can run those.

use super::*;
use crate::devices::HwMode;
use crate::settings::{Color, DeviceSettings, Fx, Header, HwFx, Zone, PRESETS};
use egui::{Pos2, Rect};

/// User-saved colour lists, by name.
pub type Saved = Vec<(String, Vec<Color>)>;

/// Paint a horizontal gradient of the palette into `r`.
fn gradient(p: &egui::Painter, r: Rect, colors: &[Color], cyclic: bool) {
    let steps = 48;
    let mut mesh = egui::Mesh::default();
    for i in 0..=steps {
        let u = i as f32 / steps as f32;
        let c = crate::effects::pal(colors, if cyclic { u * (colors.len() as f32 - 1.0) / colors.len().max(1) as f32 } else { u }, cyclic);
        let x = r.left() + r.width() * u;
        mesh.colored_vertex(egui::pos2(x, r.top()), Color32::from_rgb(c.r, c.g, c.b));
        mesh.colored_vertex(egui::pos2(x, r.bottom()), Color32::from_rgb(c.r, c.g, c.b));
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    p.add(mesh);
}

/// A small clickable gradient chip; true when clicked.
fn chip(ui: &mut egui::Ui, colors: &[Color], selected: bool, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(46.0, 14.0), Sense::click());
    ui.painter().rect_filled(r, 4.0, Color32::BLACK);
    gradient(ui.painter(), r.shrink(1.0), colors, false);
    if selected {
        ui.painter().rect_stroke(r.expand(1.5), 5.0, Stroke::new(1.5_f32, Color32::WHITE), StrokeKind::Outside);
    }
    resp.on_hover_text(tip)
}

/// Editable list of colours (between `min` and `max` of them) with presets
/// and the user's saved spectrums.
fn spectrum_editor(ui: &mut egui::Ui, colors: &mut Vec<Color>, cyclic: bool, saved: &mut Saved, min: usize, max: usize) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(330.0), 14.0), Sense::hover());
    ui.painter().rect_filled(r, 7.0, Color32::BLACK);
    gradient(&ui.painter().with_clip_rect(r.shrink(0.5)), r, colors, cyclic);
    ui.horizontal_wrapped(|ui| {
        let mut remove = None;
        let n = colors.len();
        for (i, c) in colors.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                egui::color_picker::color_edit_button_srgb(ui, c);
                if n > min.max(1)
                    && ui
                        .add(egui::Button::new(RichText::new("×").size(11.0).color(MUTED)).frame(false))
                        .on_hover_text("Remove this colour")
                        .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            colors.remove(i);
        }
        if colors.len() < max && ui.button("+").on_hover_text("Add a colour").clicked() {
            // Something between the last and first colour.
            let a = *colors.last().unwrap_or(&[255, 255, 255]);
            let b = colors.first().copied().unwrap_or(a);
            let mix = |k: usize| ((a[k] as u16 + b[k] as u16) / 2) as u8;
            colors.push(if a == b { [255 - a[0], 255 - a[1], 255 - a[2]] } else { [mix(0), mix(1), mix(2)] });
        }
    });
    let fits = |p: &[Color]| p.len() >= min && p.len() <= max;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for (name, preset) in PRESETS.iter().filter(|(_, p)| fits(p)) {
            if chip(ui, preset, colors.as_slice() == *preset, name).clicked() {
                *colors = preset.to_vec();
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        ui.label(RichText::new("Yours").color(MUTED).size(12.0));
        let mut delete = None;
        for (i, (name, p)) in saved.iter().enumerate().filter(|(_, (_, p))| fits(p)) {
            let resp = chip(ui, p, colors == p, &format!("{name} (right-click to delete)"));
            if resp.clicked() {
                *colors = p.clone();
            }
            resp.context_menu(|ui| {
                if ui.button("Delete").clicked() {
                    delete = Some(i);
                    ui.close_menu();
                }
            });
        }
        if let Some(i) = delete {
            saved.remove(i);
        }
        let already = saved.iter().any(|(_, p)| p == colors);
        if ui
            .add_enabled(!already, egui::Button::new("Save"))
            .on_hover_text(if already { "Already saved" } else { "Keep these colours to reuse on any device" })
            .clicked()
        {
            let mut k = saved.len() + 1;
            while saved.iter().any(|(n, _)| *n == format!("Mine {k}")) {
                k += 1;
            }
            saved.push((format!("Mine {k}"), colors.clone()));
        }
    });
}

/// A small dial for a direction in degrees (0 = right, 90 = down). Snaps
/// to 45° unless Alt is held.
fn direction_dial(ui: &mut egui::Ui, deg: &mut f32) {
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click_and_drag());
        let c = r.center();
        let p = ui.painter();
        p.circle_filled(c, 21.0, Color32::from_white_alpha(14));
        p.circle_stroke(c, 21.0, Stroke::new(1.0_f32, Color32::from_white_alpha(40)));
        for k in 0..8 {
            let a = (k as f32 * 45.0_f32).to_radians();
            p.circle_filled(c + Vec2::new(a.cos(), a.sin()) * 17.0, 1.3, Color32::from_white_alpha(70));
        }
        let a = deg.to_radians();
        let tip = c + Vec2::new(a.cos(), a.sin()) * 15.0;
        p.line_segment([c - (tip - c) * 0.6, tip], Stroke::new(2.2_f32, ACCENT));
        let side = Vec2::new(-(a.sin()), a.cos()) * 4.5;
        let back = tip - (tip - c).normalized() * 6.0;
        p.add(egui::Shape::convex_polygon(vec![tip, back + side, back - side], ACCENT, Stroke::NONE));
        if let Some(pp) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.clicked() {
                let v = pp - c;
                if v.length() > 3.0 {
                    let mut d = v.y.atan2(v.x).to_degrees().rem_euclid(360.0);
                    if !ui.input(|i| i.modifiers.alt) {
                        d = (d / 45.0).round() * 45.0 % 360.0;
                    }
                    *deg = d;
                }
            }
        }
        let name = match (*deg).round() as i32 {
            0 | 360 => "Right",
            45 => "Down-right",
            90 => "Down",
            135 => "Down-left",
            180 => "Left",
            225 => "Up-left",
            270 => "Up",
            315 => "Up-right",
            _ => "",
        };
        ui.label(RichText::new(if name.is_empty() { format!("{deg:.0}°") } else { name.to_string() }).color(MUTED));
    });
}

/// Points along a circular arc (angles in radians, clockwise from +x since y points down).
fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let n = ((a1 - a0).abs() * r / 2.0).ceil().max(4.0) as usize;
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        c + Vec2::new(a.cos(), a.sin()) * r
    }).collect()
}

/// A small line drawing for an effect, inside a square around `c` of half-size `r`.
fn effect_icon(p: &egui::Painter, c: Pos2, r: f32, kind: EffectKind, col: Color32) {
    use std::f32::consts::{PI, TAU};
    let s = Stroke::new(1.7_f32, col);
    let faded = |a: f32| col.gamma_multiply(a);
    let line = |pts: Vec<Pos2>, st: Stroke| {
        p.add(egui::Shape::line(pts, st));
    };
    match kind {
        EffectKind::Static => {
            p.circle_filled(c, r * 0.5, col);
            p.circle_stroke(c, r * 0.85, s);
        }
        EffectKind::Breathing => {
            p.circle_filled(c, r * 0.95, faded(0.28));
            p.circle_filled(c, r * 0.72, faded(0.45));
            p.circle_filled(c, r * 0.48, col);
        }
        EffectKind::Spectrum => {
            for i in 0..6 {
                let a = -PI / 2.0 + i as f32 * TAU / 6.0;
                line(arc(c, r * 0.8, a + 0.16, a + TAU / 6.0 - 0.16), Stroke::new(2.4_f32, faded(0.35 + 0.13 * i as f32)));
            }
            p.circle_filled(c, r * 0.18, col);
        }
        EffectKind::Wave => {
            for (dy, a) in [(-0.38, 1.0), (0.38, 0.5)] {
                let pts = (0..=24)
                    .map(|i| {
                        let t = i as f32 / 24.0;
                        c + Vec2::new((t * 2.0 - 1.0) * r, (dy + 0.28 * (t * TAU * 1.25).sin()) * r)
                    })
                    .collect();
                line(pts, Stroke::new(1.7_f32, faded(a)));
            }
        }
        EffectKind::Wheel => {
            p.circle_stroke(c, r * 0.9, s);
            for i in 0..4 {
                let a = i as f32 * TAU / 4.0;
                let pts = (0..=8)
                    .map(|k| {
                        let t = k as f32 / 8.0;
                        let (rr, aa) = (r * 0.9 * t, a + t * 1.3);
                        c + Vec2::new(aa.cos(), aa.sin()) * rr
                    })
                    .collect();
                line(pts, s);
            }
        }
        EffectKind::Tidal => {
            p.circle_stroke(c, r * 0.22, s);
            p.circle_stroke(c, r * 0.55, Stroke::new(1.7_f32, faded(0.7)));
            p.circle_stroke(c, r * 0.9, Stroke::new(1.5_f32, faded(0.4)));
        }
        EffectKind::Ripple => {
            let o = c + Vec2::new(-r * 0.75, r * 0.0);
            p.circle_filled(o, r * 0.2, col);
            for (k, a) in [(0.6, 1.0), (1.05, 0.65), (1.5, 0.35)] {
                line(arc(o, r * k, -0.9, 0.9), Stroke::new(1.7_f32, faded(a)));
            }
        }
        EffectKind::Reactive => {
            let key = Rect::from_center_size(c + Vec2::new(0.0, r * 0.25), Vec2::splat(r * 0.9));
            p.rect_stroke(key, 2.0, s, egui::StrokeKind::Middle);
            for a in [-PI / 2.0, -PI / 2.0 - 0.75, -PI / 2.0 + 0.75, PI, 0.0] {
                let d = Vec2::new(a.cos(), a.sin());
                let o = c + Vec2::new(0.0, r * 0.25);
                p.line_segment([o + d * r * 0.72, o + d * r * 1.05], s);
            }
        }
        EffectKind::Starlight => {
            let star = |o: Pos2, k: f32, cc: Color32| {
                let pts: Vec<Pos2> = (0..8)
                    .map(|i| {
                        let a = i as f32 * TAU / 8.0 - PI / 2.0;
                        let rr = if i % 2 == 0 { k } else { k * 0.28 };
                        o + Vec2::new(a.cos(), a.sin()) * rr
                    })
                    .collect();
                p.add(egui::Shape::convex_polygon(pts, cc, Stroke::NONE));
            };
            star(c + Vec2::new(-r * 0.25, r * 0.15), r * 0.75, col);
            star(c + Vec2::new(r * 0.62, -r * 0.55), r * 0.38, faded(0.6));
            star(c + Vec2::new(r * 0.6, r * 0.65), r * 0.25, faded(0.4));
        }
        EffectKind::Temperature => {
            // A thermometer: a tube and a filled bulb.
            let top = c + Vec2::new(0.0, -r * 0.85);
            let bulb = c + Vec2::new(0.0, r * 0.55);
            p.line_segment([top, bulb], Stroke::new(r * 0.5, faded(0.35)));
            p.circle_filled(top, r * 0.25, faded(0.35));
            p.line_segment([c + Vec2::new(0.0, -r * 0.2), bulb], Stroke::new(r * 0.24, col));
            p.circle_filled(bulb, r * 0.4, col);
            for k in 0..3 {
                let y = -r * 0.65 + k as f32 * r * 0.3;
                p.line_segment([c + Vec2::new(r * 0.38, y), c + Vec2::new(r * 0.62, y)], Stroke::new(1.2_f32, faded(0.6)));
            }
        }
        EffectKind::Fire => {
            let pt = |x: f32, y: f32| c + Vec2::new(x * r, y * r);
            let outer = vec![
                pt(0.0, -1.0), pt(0.35, -0.5), pt(0.62, -0.05), pt(0.7, 0.4), pt(0.5, 0.78), pt(0.0, 0.95),
                pt(-0.5, 0.78), pt(-0.7, 0.4), pt(-0.6, -0.05), pt(-0.35, 0.15), pt(-0.3, -0.35), pt(0.0, -1.0),
            ];
            line(outer, s);
            let inner = vec![pt(0.0, 0.05), pt(0.25, 0.4), pt(0.22, 0.68), pt(0.0, 0.78), pt(-0.22, 0.68), pt(-0.25, 0.4)];
            p.add(egui::Shape::convex_polygon(inner, faded(0.8), Stroke::NONE));
        }
        EffectKind::Visor => {
            // A slot with a bright band partway along it and a fading trail.
            let slot = Rect::from_center_size(c, Vec2::new(r * 1.9, r * 0.75));
            p.rect_stroke(slot, r * 0.37, s, egui::StrokeKind::Middle);
            let band = |x0: f32, x1: f32, a: f32| {
                let b = Rect::from_min_max(Pos2::new(c.x + x0 * r, c.y - r * 0.2), Pos2::new(c.x + x1 * r, c.y + r * 0.2));
                p.rect_filled(b, r * 0.2, faded(a));
            };
            band(-0.75, -0.35, 0.25);
            band(-0.4, -0.05, 0.5);
            band(-0.1, 0.45, 1.0);
            line(vec![c + Vec2::new(r * 0.62, -r * 0.62), c + Vec2::new(r * 0.92, -r * 0.62)], Stroke::new(1.4_f32, faded(0.6)));
            line(vec![c + Vec2::new(r * 0.8, -r * 0.75), c + Vec2::new(r * 0.95, -r * 0.62), c + Vec2::new(r * 0.8, -r * 0.49)], Stroke::new(1.4_f32, faded(0.6)));
        }
        EffectKind::Lightning => {
            let q = |x: f32, y: f32| c + Vec2::new(x * r, y * r);
            p.add(egui::Shape::convex_polygon(vec![q(0.2, -1.0), q(-0.55, 0.15), q(-0.05, 0.15)], col, Stroke::NONE));
            p.add(egui::Shape::convex_polygon(vec![q(0.2, -1.0), q(-0.05, 0.15), q(0.08, -0.12)], col, Stroke::NONE));
            p.add(egui::Shape::convex_polygon(vec![q(0.08, -0.12), q(0.55, -0.12), q(-0.2, 1.0), q(-0.05, 0.15)], col, Stroke::NONE));
            for (x, y) in [(-0.75, -0.6), (0.7, 0.45)] {
                p.circle_filled(q(x, y), r * 0.09, faded(0.5));
            }
        }
        EffectKind::Plasma => {
            for (k, a) in [(-1.0f32, 0.45f32), (0.0, 1.0), (1.0, 0.65)] {
                let pts: Vec<Pos2> = (0..=20)
                    .map(|i| {
                        let x = i as f32 / 20.0 * 2.0 - 1.0;
                        c + Vec2::new(x * r * 0.95, k * r * 0.45 + (x * PI * 1.5 + k * 1.3).sin() * r * 0.22)
                    })
                    .collect();
                line(pts, Stroke::new(1.7_f32, faded(a)));
            }
        }
        EffectKind::AudioMeter => {
            for (i, h) in [0.45, 0.9, 1.4, 0.75, 1.15].iter().enumerate() {
                let x = c.x + (i as f32 - 2.0) * r * 0.42;
                let b = Rect::from_min_max(Pos2::new(x - r * 0.13, c.y + r * 0.8 - h * r), Pos2::new(x + r * 0.13, c.y + r * 0.8));
                p.rect_filled(b, 1.0, col);
            }
        }
        EffectKind::Ambient => {
            let scr = Rect::from_center_size(c + Vec2::new(0.0, -r * 0.15), Vec2::new(r * 1.3, r * 0.9));
            p.rect_stroke(scr, 2.0, s, egui::StrokeKind::Middle);
            p.line_segment([c + Vec2::new(0.0, r * 0.3), c + Vec2::new(0.0, r * 0.62)], s);
            p.line_segment([c + Vec2::new(-r * 0.35, r * 0.62), c + Vec2::new(r * 0.35, r * 0.62)], s);
            for (a, b) in [((-1.0, -0.6), (-0.85, -0.45)), ((1.0, -0.6), (0.85, -0.45)), ((-1.0, 0.3), (-0.85, 0.15)), ((1.0, 0.3), (0.85, 0.15))] {
                p.line_segment([c + Vec2::new(a.0 * r, a.1 * r), c + Vec2::new(b.0 * r, b.1 * r)], Stroke::new(1.5_f32, faded(0.5)));
            }
        }
        EffectKind::Custom => {
            for y in 0..3 {
                for x in 0..3 {
                    let o = c + Vec2::new((x as f32 - 1.0) * r * 0.6, (y as f32 - 1.0) * r * 0.6);
                    let a = if (x + y) % 2 == 0 { 1.0 } else { 0.4 };
                    p.rect_filled(Rect::from_center_size(o, Vec2::splat(r * 0.42)), 1.5, faded(a));
                }
            }
        }
        EffectKind::Off => {
            line(arc(c, r * 0.75, -PI / 2.0 + 0.7, PI * 1.5 - 0.7), Stroke::new(2.0_f32, col));
            p.line_segment([c + Vec2::new(0.0, -r * 0.95), c + Vec2::new(0.0, -r * 0.1)], Stroke::new(2.0_f32, col));
        }
    }
}

/// What a tile's icon shows: one of Polychrome's effects, or a picture for a
/// device's built-in (firmware) mode that has no Polychrome equivalent.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Icon {
    Fx(EffectKind),
    Flash,
    DualFlash,
    Chase,
    Gradient,
    Tricolor,
    ColorShift,
    Temperature,
    Generic,
}

impl Icon {
    /// Picks an icon for a firmware mode from words in its name.
    fn for_mode(name: &str) -> Icon {
        let n = name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        use EffectKind as E;
        if n == "off" || has(&["off "]) || n.ends_with(" off") {
            Icon::Fx(E::Off)
        } else if has(&["direct", "custom", "per-led", "per led"]) {
            Icon::Fx(E::Custom)
        } else if has(&["music", "audio", "sound", "beat", "equali"]) {
            Icon::Fx(E::AudioMeter)
        } else if has(&["temp", "thermal"]) {
            Icon::Temperature
        } else if has(&["tricolor", "tri-color", "tri color", "triple"]) {
            Icon::Tricolor
        } else if has(&["dual flash", "double flash", "double blink"]) {
            Icon::DualFlash
        } else if has(&["flash", "strobe", "blink", "flicker", "lightning"]) {
            Icon::Flash
        } else if has(&["chase", "comet", "marquee", "meteor", "running", "scan", "wipe", "snake", "train"]) {
            Icon::Chase
        } else if has(&["ripple"]) {
            Icon::Fx(E::Ripple)
        } else if has(&["react", "press", "keystroke"]) {
            Icon::Fx(E::Reactive)
        } else if has(&["star", "twinkle", "sparkle", "random", "glitter"]) {
            Icon::Fx(E::Starlight)
        } else if has(&["fire", "flame", "lava"]) {
            Icon::Fx(E::Fire)
        } else if has(&["wave"]) {
            Icon::Fx(E::Wave)
        } else if has(&["breath", "pulse", "fade"]) {
            Icon::Fx(E::Breathing)
        } else if has(&["gradient"]) {
            Icon::Gradient
        } else if has(&["shift"]) {
            Icon::ColorShift
        } else if has(&["spectrum", "cycle", "rainbow", "loop"]) {
            Icon::Fx(E::Spectrum)
        } else if has(&["wheel", "spin", "rotat", "spiral", "swirl"]) {
            Icon::Fx(E::Wheel)
        } else if has(&["tidal", "tide"]) {
            Icon::Fx(E::Tidal)
        } else if has(&["static", "fixed", "solid", "steady", "constant"]) {
            Icon::Fx(E::Static)
        } else if has(&["ambient", "screen"]) {
            Icon::Fx(E::Ambient)
        } else {
            Icon::Generic
        }
    }
}

/// Draws `icon` in a square of half-size `r` around `c`.
fn draw_icon(p: &egui::Painter, c: Pos2, r: f32, icon: Icon, col: Color32) {
    use std::f32::consts::{PI, TAU};
    let s = Stroke::new(1.7_f32, col);
    let faded = |a: f32| col.gamma_multiply(a);
    let pt = |x: f32, y: f32| c + Vec2::new(x * r, y * r);
    let bolt = |o: Vec2, k: f32, cc: Color32| {
        let q = |x: f32, y: f32| c + o + Vec2::new(x * r * k, y * r * k);
        p.add(egui::Shape::convex_polygon(vec![q(0.15, -1.0), q(-0.5, 0.15), q(-0.05, 0.15), q(-0.15, 1.0)], cc, Stroke::NONE));
        p.add(egui::Shape::convex_polygon(vec![q(-0.05, 0.15), q(-0.15, 1.0), q(0.5, -0.15), q(0.05, -0.15)], cc, Stroke::NONE));
        p.add(egui::Shape::convex_polygon(vec![q(0.15, -1.0), q(-0.05, 0.15), q(0.05, -0.15)], cc, Stroke::NONE));
    };
    match icon {
        Icon::Fx(kind) => effect_icon(p, c, r, kind, col),
        Icon::Flash => bolt(Vec2::ZERO, 1.0, col),
        Icon::DualFlash => {
            bolt(Vec2::new(-r * 0.42, 0.0), 0.8, col);
            bolt(Vec2::new(r * 0.42, 0.0), 0.8, faded(0.55));
        }
        Icon::Chase => {
            for i in 0..4 {
                p.circle_filled(pt(-0.85 + i as f32 * 0.45, 0.0), r * (0.12 + 0.04 * i as f32), faded(0.25 + 0.25 * i as f32));
            }
            p.add(egui::Shape::line(vec![pt(0.55, -0.4), pt(0.95, 0.0), pt(0.55, 0.4)], s));
        }
        Icon::Gradient => {
            let bar = Rect::from_center_size(c, Vec2::new(r * 1.9, r * 1.1));
            let n = 10;
            for i in 0..n {
                let x0 = bar.left() + bar.width() * i as f32 / n as f32;
                let seg = Rect::from_min_max(Pos2::new(x0, bar.top()), Pos2::new(x0 + bar.width() / n as f32 + 0.5, bar.bottom()));
                p.rect_filled(seg, 0.0, faded(0.12 + 0.88 * i as f32 / (n - 1) as f32));
            }
            p.rect_stroke(bar, 2.0, Stroke::new(1.2_f32, col), egui::StrokeKind::Outside);
        }
        Icon::Tricolor => {
            for (k, a) in [(0, 1.0), (1, 0.6), (2, 0.3)] {
                let a0 = -PI / 2.0 + k as f32 * TAU / 3.0;
                let mut pts = vec![c];
                pts.extend(arc(c, r * 0.9, a0, a0 + TAU / 3.0));
                p.add(egui::Shape::convex_polygon(pts, faded(a), Stroke::NONE));
            }
            p.circle_stroke(c, r * 0.9, Stroke::new(1.2_f32, col));
        }
        Icon::ColorShift => {
            p.circle_filled(pt(-0.32, 0.0), r * 0.58, faded(0.35));
            p.circle_stroke(pt(0.32, 0.0), r * 0.58, s);
            p.add(egui::Shape::line(arc(c, r * 1.0, -PI * 0.8, -PI * 0.2), Stroke::new(1.4_f32, faded(0.7))));
            p.add(egui::Shape::line(vec![pt(0.62, -0.95), pt(0.82, -0.6), pt(0.42, -0.55)], Stroke::new(1.4_f32, faded(0.7))));
        }
        Icon::Temperature => {
            p.circle_filled(pt(0.0, 0.62), r * 0.34, col);
            let tube = Rect::from_min_max(pt(-0.2, -1.0), pt(0.2, 0.5));
            p.rect_stroke(tube, r * 0.2, s, egui::StrokeKind::Middle);
            p.line_segment([pt(0.0, 0.4), pt(0.0, -0.3)], Stroke::new(r * 0.18, col));
            for y in [-0.7, -0.35, 0.0] {
                p.line_segment([pt(0.4, y), pt(0.65, y)], Stroke::new(1.3_f32, faded(0.6)));
            }
        }
        Icon::Generic => {
            // Light bulb.
            p.add(egui::Shape::line(arc(pt(0.0, -0.25), r * 0.6, PI * 0.78, PI * 2.22), s));
            p.line_segment([pt(-0.3, 0.3), pt(-0.28, 0.55)], s);
            p.line_segment([pt(0.3, 0.3), pt(0.28, 0.55)], s);
            p.line_segment([pt(-0.3, 0.62), pt(0.3, 0.62)], s);
            p.line_segment([pt(-0.2, 0.85), pt(0.2, 0.85)], s);
        }
    }
}

/// A grid of drawn tiles (icon over label), four per row; returns the clicked index.
fn icon_tiles(ui: &mut egui::Ui, items: &[(String, Icon)], selected: Option<usize>) -> Option<usize> {
    let w = ((ui.available_width() - 3.0 * 6.0) / 4.0).floor().max(60.0);
    let mut clicked = None;
    egui::Grid::new(ui.next_auto_id()).spacing([6.0, 6.0]).show(ui, |ui| {
        for (i, (label, icon)) in items.iter().enumerate() {
            let sel = selected == Some(i);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 66.0), egui::Sense::click());
            let fill = if sel {
                ACCENT
            } else if resp.hovered() {
                Color32::from_white_alpha(28)
            } else {
                Color32::from_white_alpha(16)
            };
            let fg = if sel { Color32::BLACK } else { Color32::from_gray(225) };
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 8.0, fill);
            draw_icon(&p, Pos2::new(rect.center().x, rect.top() + 25.0), 12.5, *icon, fg);
            // Long firmware mode names get a smaller font rather than clipping.
            let mut size = 12.0;
            while size > 9.0 && p.layout_no_wrap(label.clone(), egui::FontId::proportional(size), fg).size().x > rect.width() - 8.0 {
                size -= 0.5;
            }
            p.text(Pos2::new(rect.center().x, rect.bottom() - 12.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(size), fg);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if size < 12.0 {
                resp.clone().on_hover_text(label);
            }
            if resp.clicked() {
                clicked = Some(i);
            }
            if i % 4 == 3 {
                ui.end_row();
            }
        }
    });
    clicked
}

/// Effect picker and the chosen effect's settings.
pub fn fx_editor(ui: &mut egui::Ui, fx: &mut Fx, saved: &mut Saved) {
    let mut list: Vec<EffectKind> = EffectKind::ALL.to_vec();
    if fx.effect == EffectKind::Custom {
        list.push(EffectKind::Custom);
    }
    let items: Vec<(String, Icon)> = list.iter().map(|e| (e.label().to_string(), Icon::Fx(*e))).collect();
    if let Some(i) = icon_tiles(ui, &items, list.iter().position(|e| *e == fx.effect)) {
        fx.set_effect(list[i]);
    }
    let p = fx.effect.params();
    ui.add_space(6.0);
    if let Some(note) = p.note {
        ui.label(RichText::new(note).color(MUTED).size(12.5));
    }
    if fx.effect == EffectKind::Temperature {
        egui::Grid::new("temp-rows").num_columns(2).spacing([14.0, 9.0]).show(ui, |ui| temp_rows(ui, fx));
        ui.add_space(6.0);
    }
    if let Some(label) = p.colors {
        ui.label(RichText::new(label).color(Color32::from_gray(210)));
        if p.single {
            let mut c = fx.palette()[0];
            color_row(ui, &mut c);
            fx.color = c;
            fx.colors = vec![c];
        } else {
            if fx.colors.is_empty() {
                fx.colors = fx.palette();
            }
            let cyclic = !matches!(fx.effect, EffectKind::Fire | EffectKind::AudioMeter | EffectKind::Temperature);
            spectrum_editor(ui, &mut fx.colors, cyclic, saved, 1, 12);
        }
        ui.add_space(4.0);
    }
    // Modes wrap onto more lines rather than running off the panel.
    if !p.variants.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Mode");
            ui.add_space(6.0);
            for (i, v) in p.variants.iter().enumerate() {
                ui.selectable_value(&mut fx.variant, i as u8, *v);
            }
        });
        ui.add_space(4.0);
    }
    egui::Grid::new(ui.next_auto_id()).num_columns(2).spacing([14.0, 9.0]).show(ui, |ui| {
        if p.background {
            ui.label("Background");
            color_row(ui, &mut fx.color2);
            ui.end_row();
        }
        if let Some(l) = p.speed {
            ui.label(l);
            ui.add(egui::Slider::new(&mut fx.speed, 0.1..=4.0).fixed_decimals(1).suffix("×"));
            ui.end_row();
        }
        if let Some((l, lo, hi)) = p.size {
            ui.label(l);
            if fx.effect == EffectKind::Wheel {
                let mut n = fx.size.round().clamp(1.0, 6.0) as u32;
                ui.add(egui::Slider::new(&mut n, 1..=6));
                fx.size = n as f32;
            } else {
                ui.add(egui::Slider::new(&mut fx.size, lo..=hi).fixed_decimals(1).suffix("×"));
            }
            ui.end_row();
        }
        if let Some(l) = p.density {
            ui.label(l);
            let mut pct = (fx.density * 100.0).round();
            if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
                fx.density = pct / 100.0;
            }
            ui.end_row();
        }
        if let Some(l) = p.spread {
            ui.label(l);
            let mut pct = (fx.spread * 100.0).round();
            if ui
                .add(egui::Slider::new(&mut pct, 5.0..=100.0).fixed_decimals(0).suffix("%"))
                .on_hover_text("Lower shows only part of the spectrum at a time and slowly moves through it")
                .changed()
            {
                fx.spread = pct / 100.0;
            }
            ui.end_row();
        }
        if let Some(l) = p.direction {
            ui.label(l);
            direction_dial(ui, &mut fx.direction);
            ui.end_row();
        }
        if let Some(l) = p.reverse {
            ui.label("");
            ui.checkbox(&mut fx.reverse, l);
            ui.end_row();
        }
    });
}

/// The Temperature effect's sensor and range (rows of the settings grid).
fn temp_rows(ui: &mut egui::Ui, fx: &mut Fx) {
    let hw = crate::sensors::state().hw;
    let choices = crate::sensors::temp_choices(&hw);
    let auto = crate::sensors::default_temp(&hw);
    let cur_id = if fx.temp_sensor.is_empty() { auto.clone() } else { Some(fx.temp_sensor.clone()) };
    let now = cur_id.as_deref().and_then(|id| crate::sensors::temp_of(&hw, id));
    let name_of = |id: &str| choices.iter().find(|c| c.0 == id).map(|c| c.1.clone());
    let shown = if fx.temp_sensor.is_empty() {
        format!("CPU (automatic){}", auto.as_deref().and_then(name_of).map(|n| format!(": {n}")).unwrap_or_default())
    } else {
        name_of(&fx.temp_sensor).unwrap_or_else(|| format!("{} (not found)", fx.temp_sensor))
    };
    ui.label("Sensor");
    egui::ComboBox::from_id_salt(ui.next_auto_id()).width(250.0).selected_text(shown).show_ui(ui, |ui| {
        ui.selectable_value(&mut fx.temp_sensor, String::new(), "CPU (automatic)");
        for (id, name, v) in &choices {
            let label = match v {
                Some(t) => format!("{name}   {t:.0}°C"),
                None => name.clone(),
            };
            ui.selectable_value(&mut fx.temp_sensor, id.clone(), label);
        }
    });
    ui.end_row();
    ui.label("Now");
    match now {
        Some(t) => {
            let u = crate::effects::temp_frac(t, fx.temp_lo, fx.temp_hi);
            let c = crate::effects::pal(&fx.palette(), u, false);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                ui.painter().rect_filled(r, 4.0, Color32::from_rgb(c.r, c.g, c.b));
                ui.label(format!("{t:.1}°C"));
            });
        }
        None => {
            ui.label(RichText::new("No reading: the device stays dim until the sensor reports").color(MUTED));
        }
    }
    ui.end_row();
    ui.label("Cool at");
    ui.add(egui::Slider::new(&mut fx.temp_lo, 0.0..=110.0).fixed_decimals(0).suffix("°C"));
    ui.end_row();
    ui.label("Hot at");
    ui.add(egui::Slider::new(&mut fx.temp_hi, 0.0..=120.0).fixed_decimals(0).suffix("°C"));
    ui.end_row();
    if fx.temp_hi < fx.temp_lo + 1.0 {
        fx.temp_hi = fx.temp_lo + 1.0;
    }
}

/// The device's built-in effects (run by its own firmware).
fn hw_editor(ui: &mut egui::Ui, modes: &[HwMode], hw: &mut HwFx, saved: &mut Saved, leds: &[String]) {
    let items: Vec<(String, Icon)> = modes.iter().map(|m| (m.name.clone(), Icon::for_mode(&m.name))).collect();
    if let Some(i) = icon_tiles(ui, &items, modes.iter().position(|m| m.name == hw.mode)) {
        hw.mode = modes[i].name.clone();
    }
    let Some(m) = modes.iter().find(|m| m.name == hw.mode) else {
        return;
    };
    ui.add_space(6.0);
    ui.label(RichText::new("Runs on the device itself, so it keeps going without Polychrome. The preview here is approximate.").color(MUTED).size(12.5));
    if m.colors_max > 0 {
        let (lo, hi) = (m.colors_min.max(1) as usize, m.colors_max.min(12) as usize);
        if hw.colors.is_empty() {
            hw.colors = vec![[255, 0, 0], [0, 255, 0], [0, 0, 255]];
        }
        hw.colors.truncate(hi);
        while hw.colors.len() < lo {
            hw.colors.push([255, 255, 255]);
        }
        ui.label(RichText::new(if hi == 1 { "Colour".to_string() } else { format!("Colours (up to {hi})") }).color(Color32::from_gray(210)));
        if hi == 1 {
            color_row(ui, &mut hw.colors[0]);
        } else {
            spectrum_editor(ui, &mut hw.colors, false, saved, lo, hi);
        }
    } else {
        ui.label(RichText::new("This effect picks its own colours.").color(MUTED).size(12.5));
    }
    if m.has_direction && !leds.is_empty() {
        ui.label(RichText::new("Direction per zone").color(Color32::from_gray(210)));
        egui::Grid::new("hw-dir").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            for name in leds {
                ui.label(name);
                let mut rev = hw.reversed.contains(name);
                ui.horizontal(|ui| {
                    let before = rev;
                    ui.selectable_value(&mut rev, false, "Normal");
                    ui.selectable_value(&mut rev, true, "Reversed");
                    if rev != before {
                        if rev {
                            hw.reversed.push(name.clone());
                        } else {
                            hw.reversed.retain(|x| x != name);
                        }
                    }
                });
                ui.end_row();
            }
        });
    }
    if m.has_speed {
        egui::Grid::new("hw-speed").num_columns(2).spacing([14.0, 9.0]).show(ui, |ui| {
            ui.label("Speed");
            let mut pct = (hw.speed * 100.0).round();
            if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
                hw.speed = pct / 100.0;
            }
            ui.end_row();
        });
    }
}

/// Number of ARGB headers on an Aura board, from its LED names.
fn argb_headers(d: &DevView) -> usize {
    d.desc
        .leds
        .iter()
        .filter_map(|l| l.name.strip_prefix("ARGB ")?.split(' ').next()?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
}

impl App {
    /// Lighting section of the device panel.
    pub(super) fn lighting_section(&mut self, ui: &mut egui::Ui, d: &DevView, s: &mut DeviceSettings) {
        let key = d.desc.key.clone();
        let editing = self.canvas.editing.as_deref() == Some(key.as_str());
        // Selected LEDs, in device order.
        let picked: Vec<String> = if editing {
            d.desc.leds.iter().map(|l| l.name.clone()).filter(|x| self.canvas.sel_leds.contains(x)).collect()
        } else {
            Vec::new()
        };
        let mut saved = self.settings.lock().unwrap().saved_spectra.clone();
        let saved_before = saved.clone();
        let hw_modes = &d.desc.hw_modes;

        section(ui, "Lighting", |ui| {
            if !hw_modes.is_empty() {
                ui.horizontal(|ui| {
                    let mut hw = s.hw.is_some();
                    ui.selectable_value(&mut hw, false, "Polychrome effects")
                        .on_hover_text("Effects Polychrome animates; can react to games, keys, sound and the screen");
                    ui.selectable_value(&mut hw, true, "Built-in effects")
                        .on_hover_text("The device's own effects, such as its rainbow and tricolour modes");
                    if hw != s.hw.is_some() {
                        s.hw = hw.then(|| {
                            let pref = ["Tricolor", "Color Cycle", "Wave", "Rainbow"];
                            let mode = pref
                                .iter()
                                .find_map(|p| hw_modes.iter().find(|m| m.name.eq_ignore_ascii_case(p)))
                                .unwrap_or(&hw_modes[0])
                                .name
                                .clone();
                            HwFx { mode, speed: 0.5, colors: Vec::new(), reversed: Vec::new() }
                        });
                    }
                });
                ui.add_space(4.0);
            }
            if let Some(hw) = s.hw.as_mut().filter(|_| !hw_modes.is_empty()) {
                if !picked.is_empty() {
                    ui.label(RichText::new("Built-in effects light the whole device. Switch to Polychrome effects to colour the selected LEDs on their own.").color(MUTED).size(12.5));
                }
                hw_editor(ui, hw_modes, hw, &mut saved, &d.desc.leds.iter().map(|l| l.name.clone()).collect::<Vec<_>>());
            } else if !picked.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} selected LED{}", picked.len(), if picked.len() == 1 { "" } else { "s" })).color(ACCENT).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Use device effect").on_hover_text("These LEDs follow the whole device's effect again").clicked() {
                            take_leds(&mut s.zones, &picked);
                        }
                    });
                });
                ui.label(RichText::new("Changes below apply only to these LEDs.").color(MUTED).size(12.5));
                match s.zones.iter().position(|z| z.leds == picked) {
                    Some(zi) => fx_editor(ui, &mut s.zones[zi].fx, &mut saved),
                    None => {
                        // Start from what the first LED shows now.
                        let mut fx = s.zones.iter().rev().find(|z| z.leds.contains(&picked[0])).map(|z| z.fx.clone()).unwrap_or_else(|| s.fx.clone());
                        if fx.effect == EffectKind::Custom {
                            fx.set_effect(EffectKind::Static);
                        }
                        let before = fx.clone();
                        fx_editor(ui, &mut fx, &mut saved);
                        if fx != before {
                            take_leds(&mut s.zones, &picked);
                            let mut k = s.zones.len() + 1;
                            while s.zones.iter().any(|z| z.name == format!("Group {k}")) {
                                k += 1;
                            }
                            s.zones.push(Zone { name: format!("Group {k}"), leds: picked.clone(), fx });
                        }
                    }
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Whole device").color(ACCENT).strong());
                    let b = egui::Button::new("Select LEDs").fill(Color32::from_white_alpha(16));
                    if ui.add(b).on_hover_text("Pick LEDs on the device (click, Ctrl-click or drag a box) to give them their own effect. Double-clicking the device does the same.").clicked() {
                        self.canvas.editing = Some(key.clone());
                        self.canvas.sel_leds.clear();
                    }
                });
                fx_editor(ui, &mut s.fx, &mut saved);
                let own: usize = s.zones.iter().map(|z| z.leds.len()).sum();
                if own > 0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{own} LED{} keep their own effect.", if own == 1 { "" } else { "s" })).color(MUTED).size(12.5));
                        if ui.small_button("Reset them").on_hover_text("Every LED follows the device effect").clicked() {
                            s.zones.clear();
                        }
                    });
                }
                if s.fx.effect == EffectKind::Custom && ui.button("Clear all painted LEDs").clicked() {
                    s.custom.clear();
                }
            }
            ui.add_space(2.0);
            egui::Grid::new("dev-extra").num_columns(2).spacing([14.0, 9.0]).show(ui, |ui| {
                ui.label("Brightness");
                let mut pct = (s.brightness * 100.0).round();
                if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
                    s.brightness = pct / 100.0;
                }
                ui.end_row();
            });
        });

        if crate::devices::skydimo::takes_layout(&d.desc) {
            use crate::devices::skydimo::{layout_for, StripShape, MAX_LEDS};
            section(ui, "Strip layout", |ui| {
                ui.label(
                    RichText::new("How the strip runs and how many LEDs each part has. Behind a monitor, the strip starts at the bottom of the right side (seen from the front) and goes up, across the top, down the left side and along the bottom.")
                        .color(MUTED)
                        .size(12.5),
                );
                let mut lay = layout_for(&d.desc, s.strip.as_ref());
                let before = lay.clone();
                ui.horizontal_wrapped(|ui| {
                    for sh in StripShape::ALL {
                        ui.selectable_value(&mut lay.shape, sh, sh.label());
                    }
                });
                egui::Grid::new("strip-runs").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    for (k, name) in lay.shape.runs().iter().enumerate() {
                        ui.label(if *name == "LED" { "LEDs".to_string() } else { format!("{name} side") });
                        ui.add(egui::DragValue::new(&mut lay.runs[k]).range(0..=MAX_LEDS).suffix(" LEDs"));
                        ui.end_row();
                    }
                });
                ui.label(RichText::new(format!("{} LEDs in all", lay.total())).color(MUTED).size(12.0));
                if lay != before {
                    // Switching to a frame from a strip: split the LEDs sensibly.
                    if lay.shape != before.shape && lay.shape != StripShape::Strip && lay.runs[1..].iter().all(|n| *n == 0) {
                        let total = lay.runs[0].max(4);
                        lay.runs = match lay.shape {
                            StripShape::Sides => [total / 2, total - total / 2, 0, 0],
                            StripShape::Frame3 => [total / 4, total / 2, total / 4, 0],
                            _ => [total * 9 / 50, total * 16 / 50, total * 9 / 50, total * 16 / 50],
                        };
                    }
                    s.strip = Some(lay);
                }
            });
        }
        if d.desc.backend == "ASUS Aura USB" || d.desc.argb_headers > 0 {
            section(ui, "ARGB headers", |ui| {
                ui.label(
                    RichText::new("What is plugged into each addressable header: pick the product and how many are chained, or set the LEDs yourself. Fans chained on one header (or on a hub) count together: three 20-LED fans = 60 LEDs, 3 fans. Headers cannot report what is connected, so set unused ones to Empty.")
                        .color(MUTED)
                        .size(12.5),
                );
                let n = d.desc.argb_headers.max(argb_headers(d)).max(1);
                let max_leds = if d.desc.backend == "ASUS Aura USB" { 120 } else { 300 };
                let mut cfg: Vec<Header> = s
                    .header_cfg()
                    .into_iter()
                    .enumerate()
                    .map(|(i, (leds, fans))| {
                        let mut h = s.headers.get(i).cloned().unwrap_or_else(|| Header::new(leds, fans));
                        (h.leds, h.fans) = (leds, fans);
                        h
                    })
                    .collect();
                let before = cfg.clone();
                egui::Grid::new("argb-headers").num_columns(2).spacing([10.0, 12.0]).show(ui, |ui| {
                    for (h, c) in cfg.iter_mut().enumerate().take(n) {
                        ui.label(format!("Header {}", h + 1));
                        ui.vertical(|ui| {
                            product_picker(ui, (&d.desc.key, h), c, max_leds);
                            let manual = (c.leds, c.fans);
                            ui.horizontal(|ui| {
                                header_kind(ui, c);
                                if c.leds > 0 {
                                    ui.add(egui::DragValue::new(&mut c.leds).range(1..=max_leds).suffix(" LEDs"));
                                } else {
                                    ui.label(RichText::new("nothing connected").color(MUTED));
                                }
                                if c.leds > 0 && c.fans > 0 {
                                    ui.add(egui::DragValue::new(&mut c.fans).range(1..=8).suffix(" fans"));
                                }
                            });
                            if (c.leds, c.fans) != manual {
                                c.product = None;
                            }
                        });
                        ui.end_row();
                    }
                });
                if cfg != before {
                    s.headers = cfg;
                }
            });
        }

        if saved != saved_before {
            self.settings.lock().unwrap().saved_spectra = saved;
            self.dirty_at = Some(std::time::Instant::now());
        }
    }
}

/// Empty / Strip / Fans for one header.
fn header_kind(ui: &mut egui::Ui, c: &mut Header) {
    {
        // 0 = empty, 1 = strip, 2 = fans
        let cur = if c.leds == 0 { 0 } else if c.fans == 0 { 1 } else { 2 };
        let mut k = cur;
        ui.selectable_value(&mut k, 0, "Empty");
        ui.selectable_value(&mut k, 1, "Strip");
        ui.selectable_value(&mut k, 2, "Fans");
        if k != cur {
            if c.leds == 0 {
                c.leds = 30;
            }
            match k {
                0 => c.leds = 0,
                1 => c.fans = 0,
                _ => c.fans = c.fans.max(1),
            }
        }
    }
}

/// Fill a header from a product: `count` units chained.
fn apply_product(c: &mut Header, p: &crate::devices::argb_products::Product, count: u32, max_leds: u32) {
    let count = count.clamp(1, 8).min((max_leds / p.leds.max(1)).max(1));
    c.product = Some(p.name.to_string());
    c.count = count;
    c.leds = (p.leds * count).min(max_leds);
    c.fans = if p.ring { count } else { 0 };
}

/// Pick what is on a header from the product list (searchable), and how
/// many are chained.
fn product_picker(ui: &mut egui::Ui, id: (&str, usize), c: &mut Header, max_leds: u32) {
    use crate::devices::argb_products;
    let picked = c.product.as_deref().and_then(argb_products::find);
    ui.horizontal(|ui| {
        let shown = picked.map(|p| p.label()).unwrap_or_else(|| "Pick a product…".into());
        let search_id = egui::Id::new(("argb-search", id));
        let selftest = egui::Id::new("selftest-argb");
        let st = id.1 == 0 && ui.data(|d| d.get_temp::<bool>(selftest)).unwrap_or(false);
        if st {
            ui.scroll_to_cursor_animation(Some(egui::Align::Center), egui::style::ScrollAnimation::none());
        }
        let combo = egui::ComboBox::from_id_salt(("argb-product", id))
            .width(200.0)
            .height(360.0)
            .selected_text(shown)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let mut q: String = ui.data_mut(|d| d.get_temp(search_id).unwrap_or_default());
                let r = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search fans, pumps, strips…").desired_width(230.0));
                if !r.has_focus() && q.is_empty() {
                    r.request_focus();
                }
                ui.data_mut(|d| d.insert_temp(search_id, q.clone()));
                let hits = argb_products::search(&q);
                if hits.is_empty() {
                    ui.label(RichText::new("No match").color(MUTED));
                }
                let mut vendor = "";
                for p in hits {
                    if p.vendor != vendor {
                        vendor = p.vendor;
                        ui.label(RichText::new(vendor).color(MUTED).size(12.0));
                    }
                    let kind = if p.ring { "ring" } else { "strip" };
                    let text = format!("{}  ·  {} LEDs, {kind}", p.label(), p.leds);
                    if ui.selectable_label(picked == Some(p), text).clicked() {
                        apply_product(c, p, c.count.max(1), max_leds);
                        ui.data_mut(|d| d.remove::<String>(search_id));
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            });
        if st {
            // Self-test: where to click to open it.
            ui.data_mut(|d| d.insert_temp(egui::Id::new("selftest-argb-at"), combo.response.rect.center()));
        }
        if let Some(p) = picked {
            let mut n = c.count.max(1);
            let most = (max_leds / p.leds.max(1)).clamp(1, 8);
            if ui.add(egui::DragValue::new(&mut n).range(1..=most).prefix("× ")).changed() {
                apply_product(c, p, n, max_leds);
            }
        }
    });
}

/// Remove `leds` from every LED group, dropping groups left empty.
fn take_leds(zones: &mut Vec<Zone>, leds: &[String]) {
    for z in zones.iter_mut() {
        z.leds.retain(|l| !leds.contains(l));
    }
    zones.retain(|z| !z.leds.is_empty());
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn firmware_modes_get_fitting_icons() {
        let e = |k| Icon::Fx(k);
        for (name, want) in [
            ("Static", e(EffectKind::Static)),
            ("Breathing", e(EffectKind::Breathing)),
            ("Spectrum Cycle", e(EffectKind::Spectrum)),
            ("Color Cycle", e(EffectKind::Spectrum)),
            ("Rainbow Wave", e(EffectKind::Wave)),
            ("Flashing", Icon::Flash),
            ("Dual Flash", Icon::DualFlash),
            ("Gradient", Icon::Gradient),
            ("Color Shift", Icon::ColorShift),
            ("Tricolor", Icon::Tricolor),
            ("Chase Fade", Icon::Chase),
            ("Comet", Icon::Chase),
            ("Starry Night", e(EffectKind::Starlight)),
            ("Music", e(EffectKind::AudioMeter)),
            ("CPU Temperature", Icon::Temperature),
            ("Off", e(EffectKind::Off)),
            ("Mystery", Icon::Generic),
        ] {
            assert_eq!(Icon::for_mode(name), want, "{name}");
        }
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;
    use crate::devices::argb_products::Product;

    #[test]
    fn product_fills_header() {
        let fan = Product { vendor: "X", name: "X Fan", ring: true, leds: 20 };
        let mut h = Header::new(30, 0);
        apply_product(&mut h, &fan, 3, 120);
        assert_eq!((h.leds, h.fans, h.count, h.product.as_deref()), (60, 3, 3, Some("X Fan")));
        let strip = Product { vendor: "X", name: "X Strip", ring: false, leds: 50 };
        apply_product(&mut h, &strip, 4, 120);
        assert_eq!((h.leds, h.fans, h.count), (100, 0, 2)); // only two fit in 120
    }
}
