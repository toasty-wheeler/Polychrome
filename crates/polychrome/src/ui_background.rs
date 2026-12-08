//! The background on the Devices canvas: one effect playing in a box behind
//! the devices. A device dragged over it takes the colour under each of its
//! LEDs; drag it off and it plays its own effect again. The box moves and
//! resizes by hand unless it is locked. Also the wallpaper settings (RGB
//! Wallpaper, for Wallpaper Engine and Lively Wallpaper).

use super::*;
use crate::devices::wallpaper::{self, WallpaperCfg};
use crate::engine::BackgroundView;

/// Screen areas of the background box.
pub struct Rects {
    pub body: Rect,
    /// Name tab above the box (always clickable, even when locked).
    pub tab: Rect,
    pub lock: Rect,
    /// Bottom-right corner that resizes the box.
    pub grip: Rect,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Body,
    Tab,
    Lock,
    Grip,
}

pub fn rects(view: View, rect: Rect, frame: (f32, f32, f32, f32)) -> Rects {
    let body = world_rect(view, rect, frame);
    let tab = Rect::from_min_size(body.left_top() + Vec2::new(0.0, -24.0), Vec2::new(200.0_f32.min(body.width().max(120.0)), 22.0));
    let lock = Rect::from_min_size(Pos2::new(tab.right() - 24.0, tab.top()), Vec2::new(24.0, 22.0));
    let grip = Rect::from_min_size(body.right_bottom() - Vec2::splat(18.0), Vec2::splat(18.0));
    Rects { body, tab, lock, grip }
}

impl Rects {
    /// What is under `p`. A locked box only answers on its tab.
    pub fn hit(&self, p: Pos2, locked: bool) -> Option<Part> {
        if self.lock.contains(p) {
            Some(Part::Lock)
        } else if self.tab.contains(p) {
            Some(Part::Tab)
        } else if locked {
            None
        } else if self.grip.contains(p) {
            Some(Part::Grip)
        } else if self.body.contains(p) {
            Some(Part::Body)
        } else {
            None
        }
    }
}

/// A padlock, open or shut.
fn lock_icon(p: &egui::Painter, c: Pos2, locked: bool, col: Color32) {
    let body = Rect::from_center_size(c + Vec2::new(0.0, 2.5), Vec2::new(11.0, 8.0));
    p.rect_filled(body, CornerRadius::same(2), col);
    let (cx, top) = (if locked { body.center().x } else { body.center().x + 4.0 }, body.top());
    let pts: Vec<Pos2> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
            Pos2::new(cx + a.cos() * 3.6, top - 1.5 + a.sin() * 4.0)
        })
        .chain([Pos2::new(cx + 3.6, top)])
        .collect();
    let mut pts = pts;
    pts.insert(0, Pos2::new(cx - 3.6, if locked { top } else { top - 1.5 }));
    p.add(egui::Shape::line(pts, Stroke::new(1.6_f32, col)));
}

pub struct Look<'a> {
    pub label: &'a str,
    pub selected: bool,
    pub hovered: bool,
    pub locked: bool,
}

/// The background box: the effect's colours as a grid, its frame and tab.
pub fn draw(p: &egui::Painter, r: &Rects, v: Option<&BackgroundView>, look: Look) {
    let body = r.body;
    p.rect_filled(body, CornerRadius::same(12), Color32::from_black_alpha(90));
    if let Some(v) = v {
        let (cw, ch) = (body.width() / v.cols as f32, body.height() / v.rows as f32);
        let clip = p.with_clip_rect(body.shrink(1.0).intersect(p.clip_rect()));
        for row in 0..v.rows {
            for col in 0..v.cols {
                let Some(c) = v.colors.get(row * v.cols + col) else { continue };
                let cell = Rect::from_min_size(body.min + Vec2::new(col as f32 * cw, row as f32 * ch), Vec2::new(cw + 0.6, ch + 0.6));
                clip.rect_filled(cell, CornerRadius::ZERO, Color32::from_rgb(c.r, c.g, c.b).linear_multiply(0.8));
            }
        }
        // A faint grid so it reads as a field of lights.
        if cw >= 7.0 {
            let line = Stroke::new(1.0_f32, Color32::from_black_alpha(55));
            for col in 1..v.cols {
                let x = body.left() + col as f32 * cw;
                clip.line_segment([Pos2::new(x, body.top()), Pos2::new(x, body.bottom())], line);
            }
            for row in 1..v.rows {
                let y = body.top() + row as f32 * ch;
                clip.line_segment([Pos2::new(body.left(), y), Pos2::new(body.right(), y)], line);
            }
        }
    }
    let edge = if look.selected {
        Stroke::new(2.0_f32, ACCENT)
    } else if look.hovered {
        Stroke::new(1.2_f32, Color32::from_gray(150))
    } else {
        Stroke::new(1.0_f32, Color32::from_white_alpha(40))
    };
    p.rect_stroke(body, CornerRadius::same(12), edge, StrokeKind::Outside);

    // Tab: name and lock.
    let tab = r.tab;
    p.rect_filled(tab, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, Color32::from_black_alpha(if look.selected { 200 } else { 150 }));
    let ink = if look.selected { ACCENT } else { Color32::from_gray(210) };
    let text = elide(p, look.label, tab.width() - 36.0);
    p.text(tab.left_center() + Vec2::new(9.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(12.5), ink);
    lock_icon(p, r.lock.center(), look.locked, if look.locked { AMBER } else { Color32::from_gray(170) });

    // Resize grip.
    if !look.locked && (look.selected || look.hovered) {
        let g = r.grip;
        for k in 0..3 {
            let o = 4.0 + k as f32 * 4.5;
            p.line_segment([Pos2::new(g.right() - o, g.bottom() - 3.0), Pos2::new(g.right() - 3.0, g.bottom() - o)], Stroke::new(1.3_f32, Color32::from_white_alpha(170)));
        }
    }
}

/// A box around every device on the canvas, with a margin.
pub fn around_devices(st: &crate::settings::Settings, snap: &Snapshot) -> [f32; 4] {
    let mut bb = None;
    for d in &snap.devices {
        let s = st.device_or_default(&d.desc.key);
        if s.place.is_some() {
            bb = Some(crate::layout::union(bb, crate::layout::geom(&d.desc, &s).bbox));
        }
    }
    match bb {
        Some((x0, y0, x1, y1)) => [x0 - 1.5, y0 - 1.5, x1 - x0 + 3.0, y1 - y0 + 3.0],
        None => [0.0, 0.0, 32.0, 18.0],
    }
}

fn combo(ui: &mut egui::Ui, id: &str, v: &mut u8, items: &[&str]) {
    egui::ComboBox::from_id_salt(id)
        .width(150.0)
        .selected_text(items.get(*v as usize).copied().unwrap_or("?"))
        .show_ui(ui, |ui| {
            for (i, s) in items.iter().enumerate() {
                ui.selectable_value(v, i as u8, *s);
            }
        });
}

/// Edit the wallpaper settings; true when something changed.
pub fn wallpaper_editor(ui: &mut egui::Ui, w: &mut WallpaperCfg) -> bool {
    let before = w.clone();
    ui.horizontal(|ui| {
        toggle(ui, &mut w.on);
        ui.label(RichText::new("Wallpaper as an RGB device").color(Color32::WHITE));
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new("Sends a grid of lights to ").color(MUTED).size(12.5));
        ui.hyperlink_to(RichText::new("RGB Wallpaper").size(12.5), "https://github.com/qiangqiang101/RGB-Wallpaper/releases");
        ui.label(RichText::new(", which runs as your desktop wallpaper in Wallpaper Engine or Lively Wallpaper. Place the Wallpaper device over the background to play it on your desktop.").color(MUTED).size(12.5));
    });
    if w.on {
        ui.add_space(4.0);
        egui::Grid::new("wallpaper-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Grid");
            ui.horizontal(|ui| {
                combo(ui, "wp-aspect", &mut w.aspect, &wallpaper::ASPECTS);
                ui.checkbox(&mut w.portrait, "Portrait");
            });
            ui.end_row();
            ui.label("Size");
            ui.horizontal(|ui| {
                combo(ui, "wp-size", &mut w.size, &wallpaper::SIZES);
                let (c, r) = w.grid();
                ui.label(RichText::new(format!("{c} × {r}")).color(MUTED));
            });
            ui.end_row();
            ui.label("Lights");
            combo(ui, "wp-shape", &mut w.shape, &wallpaper::SHAPES);
            ui.end_row();
            ui.label("Gap");
            ui.add(egui::Slider::new(&mut w.padding, 0..=20));
            ui.end_row();
            if w.shape == 1 {
                ui.label("Corners");
                ui.add(egui::Slider::new(&mut w.radius, 0..=30));
                ui.end_row();
            }
            ui.label("Blur");
            ui.add(egui::Slider::new(&mut w.blur, 0..=50));
            ui.end_row();
            ui.label("Behind lights");
            egui::color_picker::color_edit_button_srgb(ui, &mut w.background);
            ui.end_row();
            ui.label("Cover image").on_hover_text("An image drawn over the lights, such as a logo with a transparent background (a web address or a file path)");
            ui.add(egui::TextEdit::singleline(&mut w.cover).hint_text("none").desired_width(190.0));
            ui.end_row();
            if !w.cover.trim().is_empty() {
                ui.label("Cover fit");
                combo(ui, "wp-stretch", &mut w.stretch, &wallpaper::STRETCH);
                ui.end_row();
            }
            ui.label("When Polychrome stops").on_hover_text("What the wallpaper plays when no colours arrive (Polychrome closed or the PC asleep)");
            ui.horizontal(|ui| {
                combo(ui, "wp-idle", &mut w.idle, &wallpaper::IDLE);
                if w.idle == 0 || w.idle == 2 {
                    egui::color_picker::color_edit_button_srgb(ui, &mut w.idle_color);
                }
            });
            ui.end_row();
            ui.label("Address");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut w.host).desired_width(110.0));
                ui.add(egui::DragValue::new(&mut w.port).range(1..=65535));
            });
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut w.show_fps, "Show frame rate on the wallpaper");
            ui.end_row();
        });
    }
    *w != before
}

impl App {
    pub(in crate::ui) fn select_background(&mut self) {
        self.canvas.bg_sel = true;
        self.selected = None;
        self.canvas.sel.clear();
        self.canvas.nodes_sel.clear();
        self.canvas.node_sel = None;
        self.canvas.editing = None;
    }

    /// Turn the background on, around all devices the first time.
    pub(in crate::ui) fn show_background(&mut self, snap: &Snapshot) {
        let mut st = self.settings.lock().unwrap();
        st.background.on = true;
        if st.background.rect[2] <= 0.0 {
            st.background.rect = around_devices(&st, snap);
        }
        drop(st);
        self.mark_dirty();
    }

    /// Overview rows: background and wallpaper.
    pub(in crate::ui) fn background_overview(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.label(RichText::new("BACKGROUND AND WALLPAPER").size(11.5).color(MUTED).strong());
        let (on, label) = {
            let st = self.settings.lock().unwrap();
            (st.background.on, st.background.fx.effect.label())
        };
        egui::Frame::new().fill(GLASS_CARD).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut v = on;
                toggle(ui, &mut v);
                ui.label(RichText::new("Background effect").strong().color(Color32::WHITE));
                if v != on {
                    if v {
                        self.show_background(snap);
                    } else {
                        self.settings.lock().unwrap().background.on = false;
                        self.mark_dirty();
                    }
                }
                if on {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Edit").clicked() {
                            self.select_background();
                        }
                    });
                }
            });
            ui.label(
                RichText::new(if on {
                    format!("{label} · devices over it play its colours")
                } else {
                    "One effect behind the grid; drag devices over it to play it.".to_string()
                })
                .color(MUTED)
                .size(12.0),
            );
        });
        let mut w = self.settings.lock().unwrap().wallpaper.clone();
        egui::Frame::new().fill(GLASS_CARD).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if wallpaper_editor(ui, &mut w) {
                self.settings.lock().unwrap().wallpaper = w;
                self.mark_dirty();
            }
        });
    }

    /// Side panel for the selected background.
    pub(in crate::ui) fn background_panel(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let mut bg = self.settings.lock().unwrap().background.clone();
        let before = bg.clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Background").size(20.0).strong().color(Color32::WHITE));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").on_hover_text("Back to the overview (Esc)").clicked() {
                    self.canvas.bg_sel = false;
                }
            });
        });
        let playing: Vec<&str> = {
            let st = self.settings.lock().unwrap();
            snap.devices
                .iter()
                .filter(|d| st.device_or_default(&d.desc.key).enabled && bg.covers(&crate::layout::geom(&d.desc, &st.device_or_default(&d.desc.key)).centres))
                .map(|d| d.desc.name.as_str())
                .collect()
        };
        ui.label(
            RichText::new(match playing.len() {
                0 => "No device is over it yet. Drag devices onto it to play it.".to_string(),
                1 => format!("Playing on {}.", playing[0]),
                n => format!("Playing on {n} devices: {}.", playing.join(", ")),
            })
            .color(MUTED),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            toggle(ui, &mut bg.on);
            ui.label(RichText::new("Show the background").color(MUTED));
        });
        ui.horizontal(|ui| {
            toggle(ui, &mut bg.locked);
            ui.label(RichText::new("Lock in place").color(MUTED))
                .on_hover_text("Locked, the box stays put and clicks on it go to the canvas; drag devices over it as before. Its tab still selects it.");
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Fit around all devices").clicked() {
                bg.rect = around_devices(&self.settings.lock().unwrap(), snap);
            }
            ui.label(RichText::new(format!("{:.0} × {:.0} keys", bg.rect[2], bg.rect[3])).color(MUTED).size(12.5));
        });
        ui.label(RichText::new("Games still take over devices that follow them. Devices off the background play their own effects.").color(MUTED).size(12.5));
        let mut saved = self.settings.lock().unwrap().saved_spectra.clone();
        let saved_before = saved.clone();
        super::super::section(ui, "Effect", |ui| {
            super::super::fx_ui::fx_editor(ui, &mut bg.fx, &mut saved);
        });
        let mut w = self.settings.lock().unwrap().wallpaper.clone();
        super::super::section(ui, "Wallpaper", |ui| {
            if wallpaper_editor(ui, &mut w) {
                self.settings.lock().unwrap().wallpaper = w;
                self.mark_dirty();
            }
        });
        let mut st = self.settings.lock().unwrap();
        let mut dirty = false;
        if saved != saved_before {
            st.saved_spectra = saved;
            dirty = true;
        }
        if bg != before {
            st.background = bg;
            dirty = true;
        }
        drop(st);
        if dirty {
            self.mark_dirty();
        }
    }
}
