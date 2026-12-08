//! The New virtual device window: add devices you don't own to the grid, to
//! test games and effects on them. Two tiles (generic peripherals, hardware),
//! hardware by category, and a search that covers the current view.

use super::*;
use egui::{Pos2, Rect};
use crate::devices::demo::{self, Entry, CATEGORIES};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Home,
    Peripherals,
    Hardware,
    Category(&'static str),
}

#[derive(Default)]
pub struct VdevUi {
    pub open: bool,
    pub view: View,
    pub search: String,
}

enum Act {
    Add(String),
    Remove(String),
    Clear,
}

const TILE_FILL: Color32 = Color32::from_rgba_premultiplied(10, 10, 10, 10);

/// A clickable tile: rounded card, optional drawn icon, title and subtitle.
fn tile(ui: &mut egui::Ui, size: Vec2, title: &str, sub: &str, icon: Option<fn(&egui::Painter, Rect, Color32)>) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect(
        r,
        12.0,
        if hot { Color32::from_white_alpha(20) } else { TILE_FILL },
        Stroke::new(1.0_f32, if hot { ACCENT } else { Color32::from_white_alpha(34) }),
        egui::StrokeKind::Inside,
    );
    let ink = if hot { Color32::WHITE } else { Color32::from_gray(215) };
    let mut y = r.top() + 14.0;
    if let Some(draw) = icon {
        let ir = Rect::from_center_size(Pos2::new(r.center().x, r.top() + 50.0), Vec2::new(90.0, 56.0));
        draw(p, ir, ink);
        y = ir.bottom() + 12.0;
    }
    let centred = icon.is_some();
    let (x, align) = if centred { (r.center().x, egui::Align2::CENTER_TOP) } else { (r.left() + 14.0, egui::Align2::LEFT_TOP) };
    p.text(Pos2::new(x, y), align, title, egui::FontId::proportional(if centred { 17.0 } else { 14.5 }), Color32::WHITE);
    p.text(Pos2::new(x, y + if centred { 24.0 } else { 21.0 }), align, sub, egui::FontId::proportional(12.0), MUTED);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A keyboard and a mouse.
fn icon_peripherals(p: &egui::Painter, r: Rect, ink: Color32) {
    let s = Stroke::new(1.6_f32, ink);
    let kb = Rect::from_min_size(r.left_top() + Vec2::new(0.0, 14.0), Vec2::new(64.0, 30.0));
    p.rect_stroke(kb, 4.0, s, egui::StrokeKind::Inside);
    for row in 0..3 {
        let n = if row == 2 { 1 } else { 7 };
        for k in 0..n {
            let (w, x) = if row == 2 { (30.0, kb.left() + 17.0) } else { (5.0, kb.left() + 6.0 + k as f32 * 7.5) };
            p.rect_filled(Rect::from_min_size(Pos2::new(x, kb.top() + 5.0 + row as f32 * 7.5), Vec2::new(w, 4.0)), 1.0, ink);
        }
    }
    let m = Rect::from_min_size(Pos2::new(r.right() - 20.0, r.top() + 10.0), Vec2::new(20.0, 34.0));
    p.rect_stroke(m, 10.0, s, egui::StrokeKind::Inside);
    p.line_segment([Pos2::new(m.center().x, m.top() + 4.0), Pos2::new(m.center().x, m.top() + 12.0)], s);
}

/// A chip with pins.
fn icon_hardware(p: &egui::Painter, r: Rect, ink: Color32) {
    let s = Stroke::new(1.6_f32, ink);
    let c = Rect::from_center_size(r.center(), Vec2::splat(38.0));
    p.rect_stroke(c, 5.0, s, egui::StrokeKind::Inside);
    p.rect_filled(c.shrink(11.0), 3.0, ink);
    for i in 0..4 {
        let t = c.left() + 8.0 + i as f32 * 7.3;
        p.line_segment([Pos2::new(t, c.top() - 7.0), Pos2::new(t, c.top())], s);
        p.line_segment([Pos2::new(t, c.bottom()), Pos2::new(t, c.bottom() + 7.0)], s);
        let u = c.top() + 8.0 + i as f32 * 7.3;
        p.line_segment([Pos2::new(c.left() - 7.0, u), Pos2::new(c.left(), u)], s);
        p.line_segment([Pos2::new(c.right(), u), Pos2::new(c.right() + 7.0, u)], s);
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

impl App {
    /// Draws the window while it's open (Devices tab).
    pub(super) fn virtual_window(&mut self, ctx: &egui::Context) {
        if !self.vdev.open {
            return;
        }
        let on: Vec<String> = self.settings.lock().unwrap().emulated.clone();
        let mut acts: Vec<Act> = Vec::new();
        let mut open = true;
        let screen = ctx.screen_rect();
        let frame = egui::Frame::window(&ctx.style())
            .fill(Color32::from_rgb(23, 25, 31))
            .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(36)))
            .corner_radius(14)
            .inner_margin(18);
        egui::Window::new("New virtual device")
            .id(egui::Id::new("new-virtual-device"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .frame(frame)
            .default_size([660.0, 520.0])
            .default_pos(screen.center() - Vec2::new(330.0, 290.0))
            .show(ctx, |ui| {
                ui.set_min_width(520.0);
                self.virtual_window_body(ui, &on, &mut acts);
            });
        if !open {
            self.vdev.open = false;
        }
        if acts.is_empty() {
            return;
        }
        let mut s = self.settings.lock().unwrap();
        for a in acts {
            match a {
                Act::Add(id) => {
                    if !s.emulated.contains(&id) {
                        s.emulated.push(id.clone());
                    }
                    if !id.starts_with("screen:") {
                        self.selected = Some(format!("emu:{id}"));
                    }
                }
                Act::Remove(id) => {
                    s.emulated.retain(|o| *o != id);
                    if self.selected.as_deref() == Some(&format!("emu:{id}")) {
                        self.selected = None;
                    }
                }
                Act::Clear => {
                    s.emulated.clear();
                    if self.selected.as_deref().is_some_and(|k| k.starts_with("emu:")) {
                        self.selected = None;
                    }
                }
            }
        }
        drop(s);
        self.mark_dirty();
    }

    fn virtual_window_body(&mut self, ui: &mut egui::Ui, on: &[String], acts: &mut Vec<Act>) {
        let view = self.vdev.view;
        ui.label(
            RichText::new("Add devices you don't own to the grid, to test games and effects on them. They get the same lighting a real one would; nothing is sent to hardware.")
                .color(MUTED)
                .size(12.0),
        );
        ui.add_space(8.0);

        // Where we are: Virtual devices › Hardware › Mice.
        ui.horizontal(|ui| {
            let crumb = |ui: &mut egui::Ui, text: &str, here: bool| {
                let t = RichText::new(text).size(13.5);
                if here {
                    ui.label(t.strong().color(Color32::WHITE));
                    false
                } else {
                    ui.add(egui::Button::new(t.color(ACCENT)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                }
            };
            let sep = |ui: &mut egui::Ui| {
                ui.label(RichText::new("›").color(MUTED));
            };
            if crumb(ui, "All devices", view == View::Home) {
                self.vdev.view = View::Home;
            }
            match view {
                View::Home => {}
                View::Peripherals => {
                    sep(ui);
                    crumb(ui, "Generic peripherals", true);
                }
                View::Hardware => {
                    sep(ui);
                    crumb(ui, "Hardware", true);
                }
                View::Category(c) => {
                    sep(ui);
                    if crumb(ui, "Hardware", false) {
                        self.vdev.view = View::Hardware;
                    }
                    sep(ui);
                    crumb(ui, c, true);
                }
            }
        });
        ui.add_space(6.0);

        // Search, over what the view shows.
        let hint = match view {
            View::Home => "Search all devices".to_string(),
            View::Peripherals => "Search generic peripherals".to_string(),
            View::Hardware => "Search all hardware".to_string(),
            View::Category(c) => format!("Search {}", c.to_lowercase()),
        };
        let row_w = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(row_w, 24.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !self.vdev.search.is_empty() && ui.button("Clear").clicked() {
                self.vdev.search.clear();
            }
            ui.add(egui::TextEdit::singleline(&mut self.vdev.search).hint_text(hint).desired_width(ui.available_width()));
        });
        ui.add_space(10.0);

        let body_h = (ui.ctx().screen_rect().height() - 330.0).clamp(160.0, 420.0);
        let query = self.vdev.search.trim().to_string();
        // A list of devices (search results, peripherals, a category), or tiles.
        let list: Option<Vec<&'static Entry>> = if !query.is_empty() {
            let scope: Box<dyn Iterator<Item = &'static Entry>> = match view {
                View::Home => Box::new(demo::peripherals().iter().chain(demo::hardware())),
                View::Peripherals => Box::new(demo::peripherals().iter()),
                View::Hardware => Box::new(demo::hardware().iter()),
                View::Category(c) => Box::new(demo::hardware().iter().filter(move |e| e.category == c)),
            };
            Some(scope.filter(|e| demo::matches(e, &query)).collect())
        } else {
            match view {
                View::Peripherals => Some(demo::peripherals().iter().collect()),
                View::Category(c) => Some(demo::hardware().iter().filter(|e| e.category == c).collect()),
                View::Home | View::Hardware => None,
            }
        };
        if let Some(list) = list {
            let head = if !query.is_empty() {
                if list.len() == 1 { "1 match".to_string() } else { format!("{} matches", list.len()) }
            } else if view == View::Peripherals {
                "The device types Razer Chroma games light, each with the full Chroma grid.".to_string()
            } else if view == View::Category("Screens") {
                format!("{}. Virtual screens show up in Settings › Screens.", plural(list.len(), "screen"))
            } else {
                plural(list.len(), "device")
            };
            ui.label(RichText::new(head).color(MUTED).size(12.0));
            ui.add_space(4.0);
            let show_cat = !query.is_empty() && !matches!(view, View::Category(_) | View::Peripherals);
            egui::ScrollArea::vertical()
                .max_height(body_h - 22.0)
                .auto_shrink([false, false])
                .show_rows(ui, 34.0, list.len(), |ui, range| {
                    for e in &list[range] {
                        entry_row(ui, e, show_cat, on, acts);
                    }
                });
        } else {
            egui::ScrollArea::vertical().max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                if view == View::Home {
                    let gap = 14.0;
                    let w = ((ui.available_width() - gap) / 2.0).max(180.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let n_hw = demo::hardware().len();
                        if tile(ui, Vec2::new(w, 170.0), "Generic peripherals", "Keyboard, mouse, headset... as games see them", Some(icon_peripherals)).clicked() {
                            self.vdev.view = View::Peripherals;
                        }
                        let sub = format!("{n_hw} real devices in {} categories", CATEGORIES.len());
                        if tile(ui, Vec2::new(w, 170.0), "Hardware", &sub, Some(icon_hardware)).clicked() {
                            self.vdev.view = View::Hardware;
                        }
                    });
                    return;
                }
                let mut counts: std::collections::HashMap<&str, (usize, usize)> = std::collections::HashMap::new();
                for e in demo::hardware() {
                    let c = counts.entry(e.category).or_default();
                    c.0 += 1;
                    c.1 += on.contains(&e.id) as usize;
                }
                let gap = 10.0;
                let cols = ((ui.available_width() + gap) / (150.0 + gap)).floor().max(1.0) as usize;
                let w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
                ui.spacing_mut().item_spacing = Vec2::splat(gap);
                for row in CATEGORIES.chunks(cols) {
                    ui.horizontal(|ui| {
                        for c in row {
                            let (n, added) = counts.get(c).copied().unwrap_or_default();
                            let sub = if added > 0 { format!("{} · {added} added", plural(n, "device")) } else { plural(n, "device") };
                            if tile(ui, Vec2::new(w, 58.0), c, &sub, None).clicked() {
                                self.vdev.view = View::Category(c);
                            }
                        }
                    });
                }
            });
        }

        // Footer: what's on the grid.
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal(|ui| {
            let n = on.len();
            ui.label(
                RichText::new(if n == 0 { "No virtual devices added.".to_string() } else { format!("{} added.", plural(n, "virtual device")) })
                    .color(MUTED)
                    .size(12.0),
            );
            if n > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Remove all").clicked() {
                        acts.push(Act::Clear);
                    }
                });
            }
        });
    }
}

/// One device: name, details, and Add / Remove.
fn entry_row(ui: &mut egui::Ui, e: &Entry, show_cat: bool, on: &[String], acts: &mut Vec<Act>) {
    let added = on.contains(&e.id);
    let h = 34.0;
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    if ui.rect_contains_pointer(r) {
        ui.painter().rect_filled(r, 8.0, Color32::from_white_alpha(10));
    }
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(Vec2::new(10.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    row.label(RichText::new(&e.name).size(13.5).color(Color32::from_gray(232)));
    let mut sub = e.detail.clone();
    if show_cat && !e.category.is_empty() {
        sub = if sub.is_empty() { e.category.to_string() } else { format!("{} · {sub}", e.category) };
    } else if show_cat {
        sub = if sub.is_empty() { "Generic peripheral".into() } else { format!("Generic peripheral · {sub}") };
    }
    if !sub.is_empty() {
        row.label(RichText::new(sub).size(11.5).color(MUTED));
    }
    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if added {
            if ui.button("Remove").clicked() {
                acts.push(Act::Remove(e.id.clone()));
            }
            ui.label(RichText::new(if e.category == "Screens" { "In Settings › Screens" } else { "On the grid" }).size(12.0).color(ACCENT));
        } else if ui.add(egui::Button::new(RichText::new("+ Add").color(Color32::WHITE))).clicked() {
            acts.push(Act::Add(e.id.clone()));
        }
    });
}
