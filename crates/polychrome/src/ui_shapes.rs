//! How devices look on the canvas: keyboard keycaps, a pump head with its
//! ring and logo, a motherboard with its ARGB headers, a graphics card with
//! lit fan rings, plus the plain square LEDs everything else uses.

use super::*;
use crate::devices::{DeviceDesc, Shape};
use crate::layout::{rotate, BodyKind, Geom};
use egui::{Painter, Pos2, Rect};
use std::f32::consts::TAU;

const OFF: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x35);

fn lum(c: Rgb) -> f32 {
    (c.r as f32 * 0.3 + c.g as f32 * 0.59 + c.b as f32 * 0.11) / 255.0
}

/// A lit colour, or the unlit grey for (near) black.
fn lit(c: Rgb, alpha: f32) -> Color32 {
    if lum(c) < 0.04 {
        OFF.linear_multiply(alpha)
    } else {
        c32(c).linear_multiply(alpha)
    }
}

fn text_on(c: Rgb) -> Color32 {
    if lum(c) > 0.55 {
        Color32::from_black_alpha(210)
    } else {
        Color32::from_white_alpha(200)
    }
}

/// Device-local point to screen.
struct Local<'a> {
    g: &'a Geom,
    to_screen: &'a dyn Fn(f32, f32) -> Pos2,
}

impl Local<'_> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        let p = self.g.place;
        let (rx, ry) = rotate(p.rot, x, y);
        (self.to_screen)(p.x + rx, p.y + ry)
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_two_pos(self.pt(x0, y0), self.pt(x1, y1))
    }
}

fn cr(v: f32) -> CornerRadius {
    CornerRadius::same(v.clamp(0.0, 255.0) as u8)
}

/// The device outline drawn under its LEDs.
pub fn draw_body(
    p: &Painter,
    kind: BodyKind,
    g: &Geom,
    desc: &DeviceDesc,
    to_screen: &dyn Fn(f32, f32) -> Pos2,
    zoom: f32,
    alpha: f32,
) {
    let Some((_, b)) = g.body else { return };
    let r = Rect::from_two_pos(to_screen(b.0, b.1), to_screen(b.2, b.3));
    let l = Local { g, to_screen };
    let a = |c: Color32| c.linear_multiply(alpha);
    let line = Stroke::new(1.0_f32, a(Color32::from_gray(70)));
    match kind {
        BodyKind::Keyboard => {
            p.rect_filled(
                r.translate(Vec2::new(0.0, zoom * 0.08)),
                cr(zoom * 0.4),
                a(Color32::from_black_alpha(120)),
            );
            p.rect_filled(r, cr(zoom * 0.4), a(Color32::from_rgb(0x17, 0x19, 0x1E)));
            p.rect_stroke(r, cr(zoom * 0.4), line, StrokeKind::Inside);
        }
        BodyKind::Pump => {
            let c = r.center();
            let rad = r.width().min(r.height()) / 2.0;
            p.circle_filled(
                c + Vec2::new(0.0, zoom * 0.1),
                rad,
                a(Color32::from_black_alpha(120)),
            );
            p.circle_filled(c, rad, a(Color32::from_rgb(0x1A, 0x1C, 0x21)));
            p.circle_stroke(c, rad, line);
            // The groove the ring LEDs sit in.
            let ring_r = rad - zoom * 0.9;
            p.circle_stroke(
                c,
                ring_r,
                Stroke::new(zoom * 0.62, a(Color32::from_rgb(0x0D, 0x0E, 0x11))),
            );
            p.circle_stroke(
                c,
                rad - zoom * 0.25,
                Stroke::new(1.0_f32, a(Color32::from_gray(55))),
            );
        }
        BodyKind::Board => {
            use crate::devices::aura::{BOARD_H, BOARD_W};
            let pcb = l.rect(0.0, 0.0, BOARD_W, BOARD_H);
            p.rect_filled(pcb, cr(zoom * 0.15), a(Color32::from_rgb(0x15, 0x1B, 0x1A)));
            p.rect_stroke(pcb, cr(zoom * 0.15), line, StrokeKind::Inside);
            let part = |x0, y0, x1, y1, fill: Color32, label: &str| {
                let rr = l.rect(x0, y0, x1, y1);
                p.rect_filled(rr, cr(zoom * 0.08), a(fill));
                p.rect_stroke(
                    rr,
                    cr(zoom * 0.08),
                    Stroke::new(1.0_f32, a(Color32::from_gray(60))),
                    StrokeKind::Inside,
                );
                if !label.is_empty() && zoom > 9.0 {
                    p.text(
                        rr.center(),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::proportional((zoom * 0.42).clamp(8.0, 13.0)),
                        a(Color32::from_gray(120)),
                    );
                }
            };
            // Rear I/O shroud, CPU socket, memory slots, PCIe slots, chipset.
            part(
                0.25,
                0.25,
                2.55,
                4.8,
                Color32::from_rgb(0x22, 0x25, 0x2B),
                "",
            );
            part(
                4.4,
                1.0,
                7.6,
                4.2,
                Color32::from_rgb(0x2B, 0x2E, 0x33),
                "CPU",
            );
            for k in 0..4 {
                let x = 8.7 + k as f32 * 0.62;
                part(
                    x,
                    0.6,
                    x + 0.34,
                    6.0,
                    Color32::from_rgb(0x1F, 0x22, 0x27),
                    "",
                );
            }
            for (k, y) in [5.6_f32, 7.0, 8.4].iter().enumerate() {
                part(
                    0.9,
                    *y,
                    7.9,
                    y + 0.38,
                    Color32::from_rgb(0x1F, 0x22, 0x27),
                    if k == 0 { "" } else { "" },
                );
            }
            part(8.4, 6.9, 11.5, 9.0, Color32::from_rgb(0x22, 0x25, 0x2B), "");
            if zoom > 9.0 {
                let fs = FontId::proportional((zoom * 0.34).clamp(8.0, 12.0));
                p.text(
                    l.pt(1.4, 4.95),
                    Align2::CENTER_TOP,
                    "I/O",
                    fs.clone(),
                    a(MUTED),
                );
                p.text(
                    l.pt(9.95, 9.05),
                    Align2::CENTER_TOP,
                    "Chipset",
                    fs.clone(),
                    a(MUTED),
                );
                p.text(l.pt(10.0, 6.1), Align2::CENTER_TOP, "RAM", fs, a(MUTED));
            }
            // ARGB headers on the right edge, with a cable to their strip.
            for h in 1..=crate::settings::MAX_HEADERS {
                let first = format!("ARGB {h} · 1");
                let Some(li) = desc.leds.iter().position(|x| x.name == first) else {
                    continue;
                };
                let y = desc.leds[li].y + 0.5;
                // Fan housings behind ring-shaped headers.
                {
                    use crate::devices::aura::{FAN_PITCH, FAN_R};
                    let prefix = format!("ARGB {h} · ");
                    let pts: Vec<(f32, f32)> = desc
                        .leds
                        .iter()
                        .filter(|x| x.name.starts_with(&prefix))
                        .map(|x| (x.x + x.w / 2.0, x.y + 0.5))
                        .collect();
                    let (lo, hi) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
                    if hi - lo > 1.0 {
                        let x0 = BOARD_W + 1.6;
                        let mut fans: std::collections::BTreeMap<i32, (f32, f32, f32)> = Default::default();
                        for (x, y) in &pts {
                            let e = fans.entry(((x - x0) / FAN_PITCH).floor() as i32).or_default();
                            *e = (e.0 + x, e.1 + y, e.2 + 1.0);
                        }
                        for (sx, sy, n) in fans.values() {
                            let (cx, cy) = (sx / n, sy / n);
                            let s = FAN_R + 0.75;
                            p.rect_filled(l.rect(cx - s, cy - s, cx + s, cy + s), cr(zoom * 0.35), a(Color32::from_rgb(0x1A, 0x1C, 0x22)));
                            let c = l.pt(cx, cy);
                            p.circle_filled(c, zoom * (FAN_R - 0.35), a(Color32::from_rgb(0x10, 0x11, 0x15)));
                            for k in 0..7 {
                                let t = k as f32 / 7.0 * std::f32::consts::TAU;
                                let (s1, c1) = t.sin_cos();
                                let (s2, c2) = (t + 0.5).sin_cos();
                                p.line_segment(
                                    [l.pt(cx + c1 * 0.45, cy + s1 * 0.45), l.pt(cx + c2 * (FAN_R - 0.45), cy + s2 * (FAN_R - 0.45))],
                                    Stroke::new((zoom * 0.16).max(1.0), a(Color32::from_rgb(0x2A, 0x2D, 0x35))),
                                );
                            }
                            p.circle_filled(c, zoom * 0.45, a(Color32::from_rgb(0x30, 0x33, 0x3B)));
                        }
                    }
                }
                let conn = l.rect(BOARD_W - 0.85, y - 0.28, BOARD_W - 0.15, y + 0.28);
                p.rect_filled(
                    conn,
                    cr(zoom * 0.05),
                    a(Color32::from_rgb(0xE8, 0xE8, 0xE8)),
                );
                let (sx, sy) = g.centres[li];
                let start = (l.to_screen)(sx, sy);
                p.line_segment(
                    [conn.center(), start],
                    Stroke::new((zoom * 0.12).max(1.5), a(Color32::from_gray(90))),
                );
                if zoom > 7.0 {
                    p.text(
                        start + Vec2::new(-zoom * 0.3, -zoom * 0.45),
                        Align2::LEFT_BOTTOM,
                        format!("ARGB {h}"),
                        FontId::proportional((zoom * 0.4).clamp(9.0, 13.0)),
                        a(Color32::from_gray(190)),
                    );
                }
            }
        }
        BodyKind::Gpu => {
            use crate::devices::openrgb::{CARD_H, CARD_W};
            // Bracket, PCIe fingers, shroud.
            p.rect_filled(
                l.rect(-0.55, -0.3, 0.0, CARD_H + 0.3),
                cr(zoom * 0.05),
                a(Color32::from_gray(150)),
            );
            p.rect_filled(
                l.rect(2.4, CARD_H - 0.1, 8.6, CARD_H + 0.3),
                CornerRadius::ZERO,
                a(Color32::from_rgb(0xC8, 0xA2, 0x4A)),
            );
            let shroud = l.rect(0.0, 0.0, CARD_W, CARD_H);
            p.rect_filled(
                shroud.translate(Vec2::new(0.0, zoom * 0.08)),
                cr(zoom * 0.35),
                a(Color32::from_black_alpha(120)),
            );
            p.rect_filled(
                shroud,
                cr(zoom * 0.35),
                a(Color32::from_rgb(0x1C, 0x1E, 0x23)),
            );
            p.rect_stroke(shroud, cr(zoom * 0.35), line, StrokeKind::Inside);
            for k in 0..3 {
                let c = l.pt(2.6 + k as f32 * 4.4, 2.9);
                let rad = zoom * 1.7;
                p.circle_filled(c, rad, a(Color32::from_rgb(0x0F, 0x10, 0x13)));
                // Blades.
                for bl in 0..9 {
                    let a0 = bl as f32 / 9.0 * TAU;
                    let pts: Vec<Pos2> = (0..6)
                        .map(|s| {
                            let t = s as f32 / 5.0;
                            let rr = egui::lerp(rad * 0.3..=rad * 0.92, t);
                            let ang = a0 + t * 0.7;
                            c + Vec2::new(ang.cos(), ang.sin()) * rr
                        })
                        .collect();
                    p.add(egui::Shape::line(
                        pts,
                        Stroke::new((zoom * 0.12).max(1.0), a(Color32::from_gray(48))),
                    ));
                }
                p.circle_filled(c, rad * 0.3, a(Color32::from_gray(40)));
            }
        }
        BodyKind::Mouse | BodyKind::Mousemat | BodyKind::Headset | BodyKind::Keypad | BodyKind::Laptop | BodyKind::Ram | BodyKind::Monitor => {
            peripheral_body(p, kind, &l, desc, zoom, alpha);
        }
    }
}

/// Outlines for mice, mousemats, headsets, keypads, laptops, RAM and monitors, drawn in
/// device-local units inside the box `layout::body` gives them.
fn peripheral_body(p: &Painter, kind: BodyKind, l: &Local, desc: &DeviceDesc, zoom: f32, alpha: f32) {
    use std::f32::consts::PI;
    let Some((_, (x0, y0, x1, y1))) = crate::layout::body(desc) else { return };
    let a = |c: Color32| c.linear_multiply(alpha);
    let body = a(Color32::from_rgb(0x17, 0x19, 0x1E));
    let dark = a(Color32::from_rgb(0x0D, 0x0E, 0x11));
    let line = Stroke::new(1.0_f32, a(Color32::from_gray(70)));
    let thin = Stroke::new(1.0_f32, a(Color32::from_gray(52)));
    let drop = Vec2::new(0.0, zoom * 0.08);
    let shadow = |r: Rect, rad: f32| p.rect_filled(r.translate(drop), cr(rad), a(Color32::from_black_alpha(120)));
    let slab = |r: Rect, rad: f32, fill: Color32, st: Stroke| {
        shadow(r, rad);
        p.rect_filled(r, cr(rad), fill);
        p.rect_stroke(r, cr(rad), st, StrokeKind::Inside);
    };
    let poly = |pts: Vec<Pos2>, fill: Color32, st: Stroke| {
        p.add(egui::Shape::convex_polygon(pts.iter().map(|q| *q + drop).collect(), a(Color32::from_black_alpha(120)), Stroke::NONE));
        p.add(egui::Shape::convex_polygon(pts, fill, st));
    };
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    match kind {
        BodyKind::Mouse => {
            // Egg-shaped shell, narrower at the front.
            let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
            let pts = (0..72)
                .map(|i| {
                    let (s, c) = (i as f32 / 72.0 * TAU).sin_cos();
                    let taper = 1.0 - 0.18 * (-s).max(0.0);
                    l.pt(cx + c * hw * taper, cy + s * hh)
                })
                .collect();
            poly(pts, body, line);
            // Split between the buttons, the seam behind them, the wheel slot.
            let split = y0 + hh * 0.78;
            p.line_segment([l.pt(cx, y0 + 0.1), l.pt(cx, split)], thin);
            let seam = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    l.pt(x0 + hw * 0.25 + t * hw * 1.5, split + (t * PI).sin() * 0.4)
                })
                .collect();
            p.add(egui::Shape::line(seam, thin));
            p.rect_filled(l.rect(cx - 0.3, y0 + hh * 0.22, cx + 0.3, y0 + hh * 0.55), cr(zoom * 0.3), dark);
        }
        BodyKind::Mousemat => {
            slab(l.rect(x0, y0, x1, y1), zoom * 0.5, a(Color32::from_rgb(0x12, 0x13, 0x17)), line);
            // The cloth/hard surface inside the lit border, and the cable block.
            let inner = l.rect(x0 + 0.85, y0 + 0.85, x1 - 0.85, y1 - 0.85);
            p.rect_filled(inner, cr(zoom * 0.3), a(Color32::from_rgb(0x1C, 0x1F, 0x25)));
            p.rect_stroke(inner, cr(zoom * 0.3), thin, StrokeKind::Inside);
            p.rect_filled(l.rect(cx - 0.7, y0 + 0.12, cx + 0.7, y0 + 0.6), cr(zoom * 0.15), a(Color32::from_rgb(0x26, 0x28, 0x2E)));
        }
        BodyKind::Headset => {
            let ccy = y1 - 1.6;
            let (lcx, rcx) = (x0 + 1.3, x1 - 1.3);
            let (rx, ry) = ((rcx - lcx) / 2.0, ccy - (y0 + 0.8));
            let band: Vec<Pos2> = (0..=48)
                .map(|i| {
                    let t = PI + i as f32 / 48.0 * PI;
                    l.pt(cx + rx * t.cos(), ccy + ry * t.sin())
                })
                .collect();
            p.add(egui::Shape::line(band.iter().map(|q| *q + drop).collect(), Stroke::new(zoom * 0.8, a(Color32::from_black_alpha(120)))));
            p.add(egui::Shape::line(band.clone(), Stroke::new(zoom * 0.8, body)));
            p.add(egui::Shape::line(band, Stroke::new((zoom * 0.12).max(1.0), a(Color32::from_gray(60)))));
            for x in [lcx, rcx] {
                // Slider from the band into the cup, then the cup and its cushion.
                p.rect_filled(l.rect(x - 0.18, ccy - 2.2, x + 0.18, ccy - 1.2), cr(zoom * 0.1), a(Color32::from_gray(80)));
                let cup = l.rect(x - 1.3, ccy - 1.6, x + 1.3, ccy + 1.6);
                slab(cup, zoom * 1.25, body, line);
                p.rect_stroke(cup.shrink(zoom * 0.3), cr(zoom * 1.0), thin, StrokeKind::Inside);
            }
        }
        BodyKind::Keypad => {
            let (kx1, ky1) = (x1 - 1.7, y1 - 3.5);
            // Palm rest, key deck, thumb module with its stick.
            slab(l.rect(x0 + 0.2, ky1 - 0.4, kx1 - 0.2, y1), zoom * 1.6, a(Color32::from_rgb(0x1B, 0x1D, 0x22)), line);
            slab(l.rect(x0, y0, kx1, ky1), zoom * 0.45, body, line);
            let tc = l.pt(x1 - 1.05, ky1 - 0.6);
            p.circle_filled(tc + drop, zoom * 1.05, a(Color32::from_black_alpha(120)));
            p.circle_filled(tc, zoom * 1.05, body);
            p.circle_stroke(tc, zoom * 1.05, line);
            p.circle_filled(tc, zoom * 0.48, dark);
            p.circle_stroke(tc, zoom * 0.48, thin);
        }
        BodyKind::Laptop => {
            // Open lid seen from above: screen, hinge, then the deck.
            let lid = l.rect(x0, y0, x1, y0 + 6.7);
            slab(lid, zoom * 0.35, a(Color32::from_rgb(0x11, 0x12, 0x16)), line);
            let screen = l.rect(x0 + 0.45, y0 + 0.4, x1 - 0.45, y0 + 6.3);
            p.rect_filled(screen, cr(zoom * 0.1), a(Color32::from_rgb(0x07, 0x09, 0x0D)));
            p.add(egui::Shape::convex_polygon(
                vec![l.pt(x0 + 0.45, y0 + 0.4), l.pt(cx - 1.0, y0 + 0.4), l.pt(x0 + 3.5, y0 + 6.3), l.pt(x0 + 0.45, y0 + 6.3)],
                a(Color32::from_white_alpha(5)),
                Stroke::NONE,
            ));
            p.rect_filled(l.rect(x0 + 1.5, y0 + 6.7, x1 - 1.5, y0 + 7.0), CornerRadius::ZERO, dark);
            slab(l.rect(x0, y0 + 7.0, x1, y1), zoom * 0.45, a(Color32::from_rgb(0x1A, 0x1C, 0x21)), line);
            p.rect_filled(l.rect(x0 + 0.55, y0 + 7.35, x1 - 0.55, y1 - 4.15), cr(zoom * 0.2), a(Color32::from_rgb(0x10, 0x11, 0x15)));
            let tw = ((x1 - x0) * 0.36).min(7.5);
            let pad = l.rect(cx - tw / 2.0, y1 - 3.7, cx + tw / 2.0, y1 - 0.55);
            p.rect_filled(pad, cr(zoom * 0.25), a(Color32::from_rgb(0x21, 0x23, 0x29)));
            p.rect_stroke(pad, cr(zoom * 0.25), thin, StrokeKind::Inside);
        }
        BodyKind::Monitor => {
            // The screen inside the LED frame, on a stand.
            let bottom = y1 - 2.6;
            let neck = l.rect(cx - 0.8, bottom - 0.6, cx + 0.8, y1 - 0.55);
            p.rect_filled(neck, cr(zoom * 0.1), body);
            p.rect_stroke(neck, cr(zoom * 0.1), thin, StrokeKind::Inside);
            slab(l.rect(cx - 4.0, y1 - 0.6, cx + 4.0, y1), zoom * 0.25, body, line);
            slab(l.rect(x0 + 0.55, y0 + 0.55, x1 - 0.55, bottom - 0.55), zoom * 0.35, body, line);
            p.rect_filled(l.rect(x0 + 0.95, y0 + 0.95, x1 - 0.95, bottom - 1.2), cr(zoom * 0.12), dark);
        }
        BodyKind::Ram => {
            // One stick per column of LEDs: heat spreader, light bar, contacts.
            let mut cols: Vec<f32> = Vec::new();
            for led in &desc.leds {
                let x = led.x + led.w / 2.0;
                if !cols.iter().any(|c| (c - x).abs() < 0.3) {
                    cols.push(x);
                }
            }
            for x in cols {
                let stick = l.rect(x - 0.62, y0, x + 0.62, y1 - 0.4);
                slab(stick, zoom * 0.12, a(Color32::from_rgb(0x1D, 0x1F, 0x25)), line);
                p.rect_filled(l.rect(x - 0.5, y0 + 0.2, x + 0.5, y1 - 2.05), cr(zoom * 0.08), dark);
                p.line_segment([l.pt(x - 0.4, y1 - 1.4), l.pt(x + 0.4, y1 - 1.4)], thin);
                p.rect_filled(l.rect(x - 0.55, y1 - 0.4, x + 0.55, y1), CornerRadius::ZERO, a(Color32::from_rgb(0x1E, 0x3A, 0x2A)));
                p.rect_filled(l.rect(x - 0.48, y1 - 0.22, x + 0.48, y1), CornerRadius::ZERO, a(Color32::from_rgb(0xC8, 0xA2, 0x4A)));
            }
        }
        _ => {}
    }
}

pub struct LedDraw<'a> {
    pub shape: Shape,
    pub rect: Rect,
    pub color: Rgb,
    pub name: &'a str,
    pub alpha: f32,
    pub dim: bool,
    pub zoom: f32,
    /// Screen centre of the device body (ring segments curve around it).
    pub centre: Option<Pos2>,
    pub ring_n: usize,
    pub selected: bool,
    pub hover: bool,
}

pub fn draw_led(p: &Painter, d: &LedDraw) {
    let z = d.zoom;
    let c = d.color;
    let on = lum(c) > 0.05 && !d.dim;
    let glow = c32(c).linear_multiply(0.22);
    let r = d.rect;
    let mark = |p: &Painter, round: Option<(Pos2, f32)>| {
        let (w, col) = if d.selected {
            (2.0_f32, ACCENT)
        } else if d.hover {
            (2.0, Color32::WHITE)
        } else {
            return;
        };
        match round {
            Some((cc, rad)) => {
                p.circle_stroke(cc, rad + 2.0, Stroke::new(w, col));
            }
            None => {
                p.rect_stroke(
                    r.expand(1.5),
                    cr(r.height() * 0.2),
                    Stroke::new(w, col),
                    StrokeKind::Outside,
                );
            }
        }
    };
    match d.shape {
        Shape::Square => {
            let r = r.shrink((z * 0.07).min(3.0));
            let rr = cr(r.width().min(r.height()) * 0.22);
            if on {
                p.rect_filled(r.expand(z * 0.08), rr, glow);
            }
            p.rect_filled(r, rr, lit(c, d.alpha));
            p.rect_stroke(
                r,
                rr,
                Stroke::new(1.0_f32, Color32::from_black_alpha(90)),
                StrokeKind::Inside,
            );
            if r.width().min(r.height()) >= 24.0 && d.name.chars().count() <= 6 && !d.dim {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    d.name,
                    FontId::proportional((r.height() * 0.3).clamp(9.0, 14.0)),
                    text_on(c),
                );
            }
            mark(p, None);
        }
        Shape::Key => {
            // Keycap: a darker skirt with a lighter top face, legend on top.
            let base = r.shrink(z * 0.05);
            let top = Rect::from_min_max(
                base.min + Vec2::new(z * 0.1, z * 0.05),
                base.max - Vec2::new(z * 0.1, z * 0.17),
            );
            if on {
                p.rect_filled(base.expand(z * 0.1), cr(z * 0.2), glow);
            }
            let skirt = if lum(c) < 0.04 {
                Color32::from_rgb(0x1E, 0x20, 0x26)
            } else {
                c32(c).linear_multiply(0.45)
            };
            p.rect_filled(base, cr(z * 0.14), skirt.linear_multiply(d.alpha));
            p.rect_filled(top, cr(z * 0.1), lit(c, d.alpha));
            p.line_segment(
                [
                    top.left_top() + Vec2::new(z * 0.08, 0.5),
                    top.right_top() + Vec2::new(-z * 0.08, 0.5),
                ],
                Stroke::new(1.0_f32, Color32::from_white_alpha(if on { 70 } else { 25 })),
            );
            if z >= 16.0 && !d.dim {
                p.text(
                    top.left_top() + Vec2::new(z * 0.1, z * 0.06),
                    Align2::LEFT_TOP,
                    d.name,
                    FontId::proportional((z * 0.27).clamp(8.0, 15.0)),
                    text_on(c),
                );
            }
            mark(p, None);
        }
        Shape::Dot => {
            let rad = r.width().min(r.height()) * 0.45;
            if on {
                p.circle_filled(r.center(), rad * 1.9, glow);
            }
            p.circle_filled(r.center(), rad, lit(c, d.alpha));
            p.circle_stroke(
                r.center(),
                rad,
                Stroke::new(1.0_f32, Color32::from_black_alpha(100)),
            );
            mark(p, Some((r.center(), rad)));
        }
        Shape::Ring => {
            let cc = d.centre.unwrap_or(r.center());
            let v = r.center() - cc;
            let rad = v.length().max(1.0);
            let a0 = v.y.atan2(v.x);
            let span = TAU / d.ring_n.max(1) as f32 * 0.43;
            let pts: Vec<Pos2> = (0..=10)
                .map(|s| {
                    let ang = a0 - span + 2.0 * span * s as f32 / 10.0;
                    cc + Vec2::new(ang.cos(), ang.sin()) * rad
                })
                .collect();
            if on {
                p.add(egui::Shape::line(pts.clone(), Stroke::new(z * 0.95, glow)));
            }
            p.add(egui::Shape::line(
                pts,
                Stroke::new(z * 0.48, lit(c, d.alpha)),
            ));
            mark(p, Some((r.center(), z * 0.35)));
        }
        Shape::Logo => {
            let rad = r.width().min(r.height()) / 2.0 * 0.92;
            if on {
                p.circle_filled(r.center(), rad * 1.25, glow);
            }
            p.circle_filled(r.center(), rad, lit(c, d.alpha));
            p.circle_stroke(
                r.center(),
                rad,
                Stroke::new(1.0_f32, Color32::from_black_alpha(120)),
            );
            if !d.dim && rad > 9.0 {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "LOGO",
                    FontId::proportional((rad * 0.42).clamp(8.0, 18.0)),
                    text_on(c),
                );
            }
            mark(p, Some((r.center(), rad)));
        }
        Shape::Fan => {
            let rad = r.width().min(r.height()) / 2.0 * 0.96;
            if on {
                p.circle_stroke(r.center(), rad, Stroke::new(z * 0.7, glow));
            }
            p.circle_stroke(r.center(), rad, Stroke::new(z * 0.24, lit(c, d.alpha)));
            mark(p, Some((r.center(), rad + z * 0.12)));
        }
        Shape::Bar => {
            let bar = Rect::from_center_size(
                r.center(),
                Vec2::new(r.width() - z * 0.1, (r.height() * 0.42).max(3.0)),
            );
            if on {
                p.rect_filled(bar.expand(z * 0.15), cr(z * 0.3), glow);
            }
            p.rect_filled(bar, cr(z * 0.2), lit(c, d.alpha));
            mark(p, None);
        }
    }
}
