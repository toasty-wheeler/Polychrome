//! The Devices tab: every device on one movable layout canvas.
//!
//! Device mode: click selects (Ctrl adds), drag moves, drag on empty space
//! box-selects, double-click edits the device's LEDs.
//! LED mode: click / Ctrl-click / box-select LEDs, drag to move them, or use
//! the paint tool. Middle or right drag pans, the wheel zooms.

use super::*;
use crate::layout::{self, Geom, Placement};
use crate::settings::DeviceSettings;
use egui::{PointerButton, Pos2, Rect};
use std::collections::BTreeSet;

#[path = "ui_background.rs"]
pub mod background;
#[path = "ui_nodes.rs"]
pub mod nodes;
#[path = "ui_charts.rs"]
pub mod charts;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tool {
    #[default]
    Select,
    Paint,
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Screen position of the world origin, relative to the canvas' corner.
    pub offset: Vec2,
    /// Pixels per world unit (one key width).
    pub zoom: f32,
}

pub enum Drag {
    Devices {
        start: Pos2,
        orig: Vec<(String, Placement)>,
        /// Selected fan, curve and temperature nodes moving along (id, start position).
        nodes: Vec<(String, Pos2)>,
    },
    Leds {
        key: String,
        rot: u8,
        start: Pos2,
        orig: Vec<(String, [f32; 2])>,
    },
    Marquee {
        start: Pos2,
        base: Vec<String>,
        base_nodes: Vec<String>,
    },
    Pan,
    Paint {
        erase: bool,
    },
    /// Pulling a wire out of a node port.
    Wire {
        from: nodes::Port,
    },
    /// Moving (or, by its corner, resizing) the background box.
    Background {
        start: Pos2,
        orig: [f32; 4],
        resize: bool,
    },
}

#[derive(Default)]
pub struct CanvasState {
    pub view: Option<View>,
    /// Selected devices (the panel shows `App::selected`, the last clicked).
    pub sel: Vec<String>,
    /// Selected fan, curve and temperature nodes (node ids), alongside `sel`.
    pub nodes_sel: Vec<String>,
    /// (node id, fan control id) of the fan nodes last frame.
    pub fan_controls: Vec<(String, String)>,
    /// Device whose LEDs are being edited.
    pub editing: Option<String>,
    pub sel_leds: BTreeSet<String>,
    pub tool: Tool,
    pub drag: Option<Drag>,
    /// Screen area of the canvas last frame.
    pub rect: Option<Rect>,
    /// Selected fan, curve or temperature node (shown in the panel).
    pub node_sel: Option<nodes::NodeSel>,
    /// Running elevated sensor-access setup.
    pub sens_job: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// Cached state of the sensor admin task.
    pub sens_task: Option<(Instant, crate::sensors::TaskState)>,
    /// Node ports (world positions) last frame, for self-test input.
    pub ports: Vec<(nodes::Port, Pos2)>,
    /// Fan icon angle and last frame time per fan, so speed-tier changes never jump.
    pub fan_spin: std::cell::RefCell<std::collections::HashMap<String, (f32, f64)>>,
    /// Cards (key, temperatures, devices on the grid) that already pushed the devices under them down; a new device checks again.
    pub made_room: std::collections::HashSet<(String, usize, usize)>,
    /// Graphs that already pushed the cards under them down.
    pub chart_room: std::collections::HashSet<u32>,
    /// Where Fan Control keeps its settings, checked every 10 s.
    pub fc_config: Option<(Instant, Option<std::path::PathBuf>)>,
    /// Display names of graph owners ("d:" + device key, or a node id), last frame.
    pub owner_names: std::collections::HashMap<String, String>,
    /// Each device's temperatures (id, name) shown in its card, last frame.
    pub dev_readings: std::collections::HashMap<String, Vec<(String, String)>>,
    /// Graph cards (id, world box) last frame, for self-test input.
    pub chart_boxes: Vec<(u32, (f32, f32, f32, f32))>,
    /// The background box is selected (its panel shows).
    pub bg_sel: bool,
    /// Screen centre of the background's tab last frame, for self-test input.
    pub bg_tab: Option<Pos2>,
}

impl CanvasState {
    /// Screen position of a world point (self-test input).
    pub fn screen(&self, x: f32, y: f32) -> Option<Pos2> {
        Some(to_screen(self.view?, self.rect?, x, y))
    }
    pub fn zoom(&self) -> f32 {
        self.view.map(|v| v.zoom).unwrap_or(1.0)
    }
}

struct Item<'a> {
    d: &'a DevView,
    s: DeviceSettings,
    g: Geom,
    /// Temperatures shown in a strip at the bottom of the device card.
    temps: Vec<crate::sensors::Sensor>,
}

/// The device card, including its temperature strip.
fn item_box(it: &Item) -> (f32, f32, f32, f32) {
    let b = frame_box(&it.g);
    (b.0, b.1, b.2, b.3 + nodes::strip_height(b, it.temps.len()))
}

const FRAME_PAD: f32 = 0.4;
const MIN_ZOOM: f32 = 4.0;
const MAX_ZOOM: f32 = 110.0;

fn to_screen(v: View, rect: Rect, x: f32, y: f32) -> Pos2 {
    rect.min + v.offset + Vec2::new(x, y) * v.zoom
}

fn to_world(v: View, rect: Rect, p: Pos2) -> Pos2 {
    ((p - rect.min - v.offset) / v.zoom).to_pos2()
}

fn world_rect(v: View, rect: Rect, b: (f32, f32, f32, f32)) -> Rect {
    Rect::from_min_max(to_screen(v, rect, b.0, b.1), to_screen(v, rect, b.2, b.3))
}

fn led_rect(v: View, rect: Rect, g: &Geom, i: usize) -> Rect {
    let (x, y) = g.centres[i];
    let (w, h) = g.sizes[i];
    Rect::from_center_size(to_screen(v, rect, x, y), Vec2::new(w, h) * v.zoom)
}

fn frame_box(g: &Geom) -> (f32, f32, f32, f32) {
    let b = g.bbox;
    (
        b.0 - FRAME_PAD,
        b.1 - FRAME_PAD,
        b.2 + FRAME_PAD,
        b.3 + FRAME_PAD,
    )
}

fn fit(items: &[Item], extra: Option<(f32, f32, f32, f32)>, rect: Rect, area: Rect) -> View {
    let mut bb = extra;
    for it in items {
        bb = Some(layout::union(bb, item_box(it)));
    }
    let b = bb.unwrap_or((0.0, 0.0, 20.0, 8.0));
    let (bw, bh) = ((b.2 - b.0).max(4.0), (b.3 - b.1).max(3.0));
    let zoom = ((area.width() - 60.0) / bw)
        .min((area.height() - 70.0) / bh)
        .clamp(MIN_ZOOM, 60.0);
    let centre = Vec2::new((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
    View {
        offset: area.center() - rect.min - centre * zoom,
        zoom,
    }
}

impl App {
    /// Give newly seen devices a spot on the canvas (below everything else).
    fn ensure_placements(&mut self, snap: &Snapshot) {
        let mut st = self.settings.lock().unwrap();
        let unplaced: Vec<&DevView> = snap
            .devices
            .iter()
            .filter(|d| st.devices.get(&d.desc.key).and_then(|s| s.place).is_none())
            .collect();
        if unplaced.is_empty() {
            return;
        }
        let mut placed_bb = None;
        for d in &snap.devices {
            let s = st.device_or_default(&d.desc.key);
            if s.place.is_some() {
                placed_bb = Some(layout::union(placed_bb, layout::geom(&d.desc, &s).bbox));
            }
        }
        match placed_bb {
            None => {
                let ss: Vec<DeviceSettings> = unplaced
                    .iter()
                    .map(|d| st.device_or_default(&d.desc.key))
                    .collect();
                let pairs: Vec<(&crate::devices::DeviceDesc, &DeviceSettings)> =
                    unplaced.iter().map(|d| &*d.desc).zip(ss.iter()).collect();
                let places = layout::arrange(&pairs, 40.0);
                for (d, p) in unplaced.iter().zip(places) {
                    st.device(&d.desc.key).place = Some(p);
                }
            }
            Some(bb) => {
                // Rows under everything, wrapping at the width of what is
                // already there, so a batch of new devices (the emulator's)
                // does not become one long column.
                let width = (bb.2 - bb.0).max(40.0);
                let (mut x, mut y, mut row_h) = (bb.0, bb.3 + 3.0, 0.0_f32);
                for d in unplaced {
                    let s = st.device_or_default(&d.desc.key);
                    let mut p = layout::anchor_for_corner(&d.desc, &s, 0, x, y);
                    let mut g = layout::geom_at(&d.desc, &s, p).bbox;
                    let w = g.2 - g.0;
                    if x > bb.0 && x + w > bb.0 + width {
                        x = bb.0;
                        y += row_h + 3.0;
                        row_h = 0.0;
                        p = layout::anchor_for_corner(&d.desc, &s, 0, x, y);
                        g = layout::geom_at(&d.desc, &s, p).bbox;
                    }
                    st.device(&d.desc.key).place = Some(p);
                    x += w + 3.0;
                    row_h = row_h.max(g.3 - g.1);
                }
            }
        }
        drop(st);
        self.canvas.view = None; // refit to include the new device
        self.mark_dirty();
    }


    pub(super) fn devices_tab(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        self.ensure_placements(snap);
        // Forget selections of unplugged devices.
        let present = |k: &String| snap.devices.iter().any(|d| &d.desc.key == k);
        self.canvas.sel.retain(|k| present(k));
        if self
            .canvas
            .editing
            .as_ref()
            .map(|k| !present(k))
            .unwrap_or(false)
        {
            self.canvas.editing = None;
            self.canvas.sel_leds.clear();
        }

        let before = self.selection_snapshot();
        // The canvas fills the window; the panel floats over it, so devices
        // dragged underneath show through the glass.
        egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show(ctx, |ui| self.canvas_ui(ui, snap));
        let _panel = crate::prof::scope("side panel");

        let r = panel_rect(ctx.screen_rect(), self.top_h);
        egui::Area::new(egui::Id::new("devpanel"))
            .order(egui::Order::Middle)
            .fixed_pos(r.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.painter().add(glass::shape(r, glass::Glass::panel(18.0)));
                // Claim the whole panel so the canvas below gets no clicks here.
                ui.allocate_rect(r, Sense::hover());
                let inner = r.shrink(16.0);
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .max_height(inner.height())
                    .show(&mut ui, |ui| {
                        let sel = snap
                            .devices
                            .iter()
                            .find(|d| Some(&d.desc.key) == self.selected.as_ref())
                            .cloned();
                        if sel.is_some() {
                            self.canvas.bg_sel = false;
                        }
                        self.multi_note(ui);
                        if let Some(ns) = self.canvas.node_sel.clone() {
                            self.node_panel(ui, ns);
                            return;
                        }
                        match sel {
                            Some(d) if d.desc.backend == "Screen" => self.screen_detail(ui, &d),
                            Some(d) => self.device_detail(ui, &d, snap),
                            None if self.canvas.bg_sel => self.background_panel(ui, snap),
                            None => self.overview(ui, snap),
                        }
                    });
            });
        self.spread_edits(before);
    }

    /// Side panel when no device is selected.
    fn overview(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let list_scope = crate::prof::scope("panel: overview text + device list");
        ui.label(
            RichText::new("Your setup")
                .size(20.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.label(RichText::new("Click a device on the grid to change its lighting. Drag devices to match your desk; double-click one to select and move its keys or LEDs.").color(MUTED));
        ui.add_space(6.0);
        if snap.devices.is_empty() && snap.failed.is_empty() {
            if snap.scanning {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Looking for devices…");
                });
            } else {
                ui.label(
                    RichText::new(
                        "No supported devices found yet. Plug one in and it will appear here.",
                    )
                    .color(MUTED),
                );
            }
        }
        for d in &snap.devices {
            let resp = egui::Frame::new()
                .fill(GLASS_CARD)
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let c = d.colors.first().copied().unwrap_or_default();
                        dot(ui, c32(c));
                        ui.label(RichText::new(&d.desc.name).strong().color(Color32::WHITE));
                        if d.error.is_some() {
                            ui.label(RichText::new("⚠").color(AMBER));
                        }
                    });
                    ui.label(
                        RichText::new(if d.desc.backend == "Screen" {
                            let mut s = vec!["Screen".to_string(), d.desc.vendor.clone()];
                            s.extend(d.desc.serial.clone());
                            s.join(" · ")
                        } else {
                            format!(
                                "{} · {} · {}",
                                d.desc.kind.label(),
                                d.desc.backend,
                                d.source
                            )
                        })
                        .color(MUTED)
                        .size(12.0),
                    );
                })
                .response
                .interact(Sense::click());
            if resp.clicked() {
                self.selected = Some(d.desc.key.clone());
                self.canvas.sel = vec![d.desc.key.clone()];
            }
        }
        for f in &snap.failed {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(70))
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&f.name).color(MUTED).strong());
                    ui.label(RichText::new(&f.error).color(AMBER).size(12.0));
                });
        }
        ui.add_space(12.0);
        drop(list_scope);
        self.background_overview(ui, snap);
        ui.add_space(12.0);
        let _fc = crate::prof::scope("panel: fans controls");
        ui.label(RichText::new("FANS AND TEMPERATURES").size(11.5).color(MUTED).strong());
        self.fans_controls(ui);
        ui.add_space(12.0);
        ui.label(
            RichText::new("CHROMA APPS")
                .size(11.5)
                .color(MUTED)
                .strong(),
        );
        if snap.sessions.is_empty() {
            ui.label(
                RichText::new("No game is sending Chroma lighting right now.")
                    .color(MUTED)
                    .size(12.5),
            );
        }
        for s in &snap.sessions {
            egui::Frame::new()
                .fill(GLASS_CARD)
                .corner_radius(8)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        dot(ui, if s.kinds.is_empty() { MUTED } else { ACCENT });
                        ui.label(RichText::new(&s.title).strong());
                    });
                    let kinds: Vec<&str> = s.kinds.iter().map(|k| k.label()).collect();
                    let how = if s.native { "native SDK" } else { "REST API" };
                    ui.label(
                        RichText::new(if kinds.is_empty() {
                            format!("{how} · idle")
                        } else {
                            format!("{how} · {}", kinds.join(", "))
                        })
                        .color(MUTED)
                        .size(12.0),
                    );
                });
        }
    }

    /// A device card that gained a temperature grid grows downwards; move the
    /// devices under it down once so the grid doesn't cover them.
    fn make_room(&mut self, items: &mut [Item]) {
        for i in 0..items.len() {
            let n = items[i].temps.len();
            if n == 0 || !self.canvas.made_room.insert((items[i].d.desc.key.clone(), n, items.len())) {
                continue;
            }
            let b = frame_box(&items[i].g);
            let bottom = b.3 + nodes::strip_height(b, n);
            let below = |o: &Item| frame_box(&o.g).1 >= b.3 - 0.01;
            let dy = items
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != i && below(o))
                .map(|(_, o)| frame_box(&o.g))
                .filter(|o| o.0 < b.2 && o.2 > b.0 && o.1 < bottom + 2.0)
                .map(|o| bottom + 2.0 - o.1)
                .fold(0.0_f32, f32::max);
            if dy <= 0.0 {
                continue;
            }
            let dy = layout::snap(dy + 0.24, 0.5);
            let mut st = self.settings.lock().unwrap();
            for j in 0..items.len() {
                if j == i || !below(&items[j]) {
                    continue;
                }
                let p = st.device_or_default(&items[j].d.desc.key).place;
                if let Some(p) = p {
                    let p = Placement { y: p.y + dy, ..p };
                    st.device(&items[j].d.desc.key).place = Some(p);
                    items[j].s.place = Some(p);
                    items[j].g = layout::geom(&items[j].d.desc, &items[j].s);
                }
            }
        }
    }

    fn canvas_ui(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let _all = crate::prof::scope("canvas");
        let setup = crate::prof::scope("canvas: items, sensors, graph build");
        let rect = ui.max_rect();
        self.canvas.rect = Some(rect);
        let resp = ui.interact(rect, ui.id().with("canvas"), Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        let mut items: Vec<Item> = {
            let st = self.settings.lock().unwrap();
            snap.devices
                .iter()
                .map(|d| {
                    let s = st.device_or_default(&d.desc.key);
                    let g = layout::geom(&d.desc, &s);
                    Item { d, s, g, temps: Vec::new() }
                })
                .collect()
        };
        // The part of the canvas not covered by the top bar and the panel.
        let fit_area = Rect::from_min_max(
            Pos2::new(rect.left() + 10.0, self.top_h + 36.0),
            Pos2::new((rect.right() - PANEL_W - 30.0).max(rect.left() + 200.0), rect.bottom() - 30.0),
        );
        {
            let mut st = self.settings.lock().unwrap();
            if st.fans.respace_fans(nodes::FAN_CARD_H + 0.5) {
                drop(st);
                self.mark_dirty();
            }
        }
        let fans_now = self.settings.lock().unwrap().fans.clone();
        let sstate = crate::sensors::state();
        let groups = if fans_now.hide_nodes { Vec::new() } else { crate::sensors::groups(&sstate.hw) };
        for g in &groups {
            if let Some(i) = nodes::map_device(&items, g) {
                items[i].temps.extend(g.temps.iter().cloned());
            }
        }
        if self.canvas.drag.is_none() {
            self.make_room(&mut items);
        }
        let graph = nodes::build(&items, &fans_now, sstate, &groups);
        drop(setup);
        let input = crate::prof::scope("canvas: input handling");
        if self.canvas.drag.is_none() {
            self.chart_room(&graph, &items);
        }
        self.canvas.owner_names = items
            .iter()
            .map(|it| (format!("d:{}", it.d.desc.key), it.d.desc.name.clone()))
            .chain(graph.nodes.iter().filter_map(|n| match &n.kind {
                nodes::NKind::Temps(g) => Some((n.id.clone(), g.name.clone())),
                nodes::NKind::Fan(f) => Some((n.id.clone(), fans_now.names.get(&f.id).cloned().unwrap_or_else(|| f.name.clone()))),
                _ => None,
            }))
            .collect();
        self.canvas.chart_boxes = graph
            .nodes
            .iter()
            .filter_map(|n| charts::chart_id(&n.id).map(|id| (id, (n.pos.x, n.pos.y, n.pos.x + n.size.x, n.pos.y + n.size.y))))
            .collect();
        self.canvas.dev_readings = items
            .iter()
            .filter(|it| !it.temps.is_empty())
            .map(|it| (it.d.desc.key.clone(), it.temps.iter().map(|s| (s.id.clone(), fans_now.names.get(&s.id).cloned().unwrap_or_else(|| s.name.clone()))).collect()))
            .collect();
        let bg = self.settings.lock().unwrap().background.clone();
        let gbox = match (graph.bbox(), bg.frame()) {
            (g, Some(f)) => Some(layout::union(g, f)),
            (g, None) => g,
        };
        self.canvas.ports = graph.all_ports();
        self.canvas.fan_controls = graph
            .nodes
            .iter()
            .filter_map(|n| match &n.kind {
                nodes::NKind::Fan(f) => f.control.clone().map(|c| (n.id.clone(), c)),
                _ => None,
            })
            .collect();
        let mut view = *self.canvas.view.get_or_insert_with(|| fit(&items, gbox, rect, fit_area));

        // Zoom around the pointer.
        if let Some(hp) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 300.0);
            if scroll.abs() > 0.01 {
                let w = to_world(view, rect, hp);
                view.zoom = (view.zoom * (scroll * 0.0025).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
                view.offset = hp - rect.min - w.to_vec2() * view.zoom;
            }
        }

        let mods = ui.input(|i| i.modifiers);
        // Ctrl or Shift adds to the selection.
        let add = mods.command || mods.shift;
        let edit_idx = self
            .canvas
            .editing
            .as_ref()
            .and_then(|k| items.iter().position(|it| &it.d.desc.key == k));
        let pointer = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|p| rect.contains(*p))
            // Not when the pointer is over the floating bar or panel.
            .filter(|p| ui.ctx().layer_id_at(*p).map(|l| l.order == egui::Order::Background).unwrap_or(true));

        let hit_view = view; // hit tests use this frame's view, even while panning
        let bg_hit = bg.frame().map(|f| background::rects(hit_view, rect, f));
        let bg_at = |p: Pos2| bg_hit.as_ref().and_then(|h| h.hit(p, bg.locked));
        let node_at = |p: Pos2| if edit_idx.is_none() { graph.hit(hit_view, rect, p) } else { None };
        let device_at = |p: Pos2| -> Option<usize> {
            if node_at(p).is_some() {
                return None;
            }
            (0..items.len())
                .rev()
                .find(|&i| world_rect(hit_view, rect, item_box(&items[i])).contains(p))
        };
        let led_at = |it: &Item, p: Pos2| -> Option<usize> {
            (0..it.g.centres.len())
                .rev()
                .find(|&i| led_rect(hit_view, rect, &it.g, i).contains(p))
        };

        // ---- Drag start ----
        let paint_tool = edit_idx.is_some() && self.canvas.tool == Tool::Paint;
        if resp.drag_started_by(PointerButton::Middle)
            || (resp.drag_started_by(PointerButton::Secondary) && !paint_tool)
        {
            self.canvas.drag = Some(Drag::Pan);
        } else if resp.drag_started_by(PointerButton::Secondary) && paint_tool {
            self.canvas.drag = Some(Drag::Paint { erase: true });
        } else if resp.drag_started_by(PointerButton::Primary) {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .unwrap_or(rect.center());
            let wo = to_world(view, rect, origin);
            // Everything selected moves together: devices and nodes.
            let group_drag = |sel: &[String], nsel: &[String]| Drag::Devices {
                start: wo,
                orig: items
                    .iter()
                    .filter(|it| sel.contains(&it.d.desc.key))
                    .map(|it| (it.d.desc.key.clone(), it.s.place.unwrap_or_default()))
                    .collect(),
                nodes: graph.nodes.iter().filter(|n| nsel.contains(&n.id)).map(|n| (n.id.clone(), n.pos)).collect(),
            };
            if let Some(h) = node_at(origin) {
                self.canvas.drag = Some(match self.node_drag_start(&graph, h, add) {
                    Some(d) => d,
                    None => group_drag(&self.canvas.sel, &self.canvas.nodes_sel),
                });
            } else {
            self.canvas.drag = Some(match edit_idx {
                Some(ei) if paint_tool => {
                    let _ = ei;
                    Drag::Paint { erase: false }
                }
                Some(ei) => {
                    let it = &items[ei];
                    match led_at(it, origin) {
                        Some(li) => {
                            let name = it.d.desc.leds[li].name.clone();
                            if !self.canvas.sel_leds.contains(&name) {
                                if !mods.command {
                                    self.canvas.sel_leds.clear();
                                }
                                self.canvas.sel_leds.insert(name);
                            }
                            let local = layout::local_centres(&it.d.desc, &it.s);
                            let orig =
                                it.d.desc
                                    .leds
                                    .iter()
                                    .zip(local)
                                    .filter(|(l, _)| self.canvas.sel_leds.contains(&l.name))
                                    .map(|(l, (x, y))| (l.name.clone(), [x, y]))
                                    .collect();
                            Drag::Leds {
                                key: it.d.desc.key.clone(),
                                rot: it.s.place.map(|p| p.rot).unwrap_or(0),
                                start: wo,
                                orig,
                            }
                        }
                        None => Drag::Marquee {
                            start: origin,
                            base: if mods.command {
                                self.canvas.sel_leds.iter().cloned().collect()
                            } else {
                                Vec::new()
                            },
                            base_nodes: Vec::new(),
                        },
                    }
                }
                None => match device_at(origin) {
                    Some(di) => {
                        let key = items[di].d.desc.key.clone();
                        if !self.canvas.sel.contains(&key) {
                            if !add {
                                self.canvas.sel.clear();
                                self.canvas.nodes_sel.clear();
                            }
                            self.canvas.sel.push(key.clone());
                        }
                        self.canvas.node_sel = None;
                        self.selected = Some(key);
                        group_drag(&self.canvas.sel, &self.canvas.nodes_sel)
                    }
                    None if bg_at(origin).is_some_and(|p| p != background::Part::Lock) && !bg.locked => {
                        self.select_background();
                        Drag::Background { start: wo, orig: bg.rect, resize: bg_at(origin) == Some(background::Part::Grip) }
                    }
                    None => {
                        if !add {
                            self.canvas.node_sel = None;
                        }
                        Drag::Marquee {
                            start: origin,
                            base: if add { self.canvas.sel.clone() } else { Vec::new() },
                            base_nodes: if add { self.canvas.nodes_sel.clone() } else { Vec::new() },
                        }
                    }
                },
            });
            }
        }

        // ---- Drag in progress ----
        let dragging = resp.dragged();
        if let (Some(drag), Some(p)) = (self.canvas.drag.as_ref(), pointer) {
            let wp = to_world(view, rect, p);
            let free = mods.alt;
            match drag {
                Drag::Pan => view.offset += resp.drag_delta(),
                Drag::Background { start, orig, resize } => {
                    let (dx, dy) = (wp.x - start.x, wp.y - start.y);
                    let (dx, dy) = if free { (dx, dy) } else { (layout::snap(dx, 0.5), layout::snap(dy, 0.5)) };
                    let mut st = self.settings.lock().unwrap();
                    let r = &mut st.background.rect;
                    if *resize {
                        r[2] = (orig[2] + dx).max(2.0);
                        r[3] = (orig[3] + dy).max(2.0);
                    } else {
                        r[0] = orig[0] + dx;
                        r[1] = orig[1] + dy;
                    }
                }
                Drag::Wire { .. } => {}
                Drag::Devices { start, orig, nodes } => {
                    // Devices snap to half units; nodes alone to quarter units.
                    let step = if free { 0.0 } else if orig.is_empty() { 0.25 } else { 0.5 };
                    let (dx, dy) = (wp.x - start.x, wp.y - start.y);
                    let (dx, dy) = if step > 0.0 {
                        (layout::snap(dx, step), layout::snap(dy, step))
                    } else {
                        (dx, dy)
                    };
                    let mut st = self.settings.lock().unwrap();
                    for (k, p0) in orig {
                        st.device(k).place = Some(Placement {
                            x: p0.x + dx,
                            y: p0.y + dy,
                            rot: p0.rot,
                        });
                    }
                    for (id, p0) in nodes {
                        let (mut x, mut y) = (p0.x + dx, p0.y + dy);
                        if orig.is_empty() && !free {
                            x = layout::snap(x, 0.25);
                            y = layout::snap(y, 0.25);
                        }
                        st.fans.nodes.insert(id.clone(), [x, y]);
                    }
                    // A graph dragged without its card comes off it and becomes a window.
                    if dx != 0.0 || dy != 0.0 {
                        let moving = |o: &str| match o.strip_prefix("d:") {
                            Some(k) => orig.iter().any(|(ok, _)| ok == k),
                            None => nodes.iter().any(|(n, _)| n == o),
                        };
                        for (id, _) in nodes {
                            let Some(cid) = charts::chart_id(id) else { continue };
                            if let Some(c) = st.fans.charts.iter_mut().find(|c| c.id == cid) {
                                if c.attached && !c.owner.as_deref().is_some_and(moving) {
                                    c.attached = false;
                                }
                            }
                        }
                    }
                }
                Drag::Leds {
                    key,
                    rot,
                    start,
                    orig,
                } => {
                    let (dx, dy) = layout::unrotate(*rot, wp.x - start.x, wp.y - start.y);
                    let (dx, dy) = if free {
                        (dx, dy)
                    } else {
                        (layout::snap(dx, 0.25), layout::snap(dy, 0.25))
                    };
                    let mut st = self.settings.lock().unwrap();
                    let s = st.device(key);
                    for (name, o) in orig {
                        s.led_pos.insert(name.clone(), [o[0] + dx, o[1] + dy]);
                    }
                }
                Drag::Marquee { start, base, base_nodes } => {
                    let r = Rect::from_two_pos(*start, p);
                    match edit_idx {
                        Some(ei) => {
                            let it = &items[ei];
                            let mut sel: BTreeSet<String> = base.iter().cloned().collect();
                            for (i, l) in it.d.desc.leds.iter().enumerate() {
                                if r.intersects(led_rect(view, rect, &it.g, i)) {
                                    sel.insert(l.name.clone());
                                }
                            }
                            self.canvas.sel_leds = sel;
                        }
                        None => {
                            let mut sel = base.clone();
                            for it in &items {
                                if r.intersects(world_rect(view, rect, item_box(it)))
                                    && !sel.contains(&it.d.desc.key)
                                {
                                    sel.push(it.d.desc.key.clone());
                                }
                            }
                            if let Some(last) = sel.last() {
                                self.selected = Some(last.clone());
                            }
                            self.canvas.sel = sel;
                            let mut nsel = base_nodes.clone();
                            for n in &graph.nodes {
                                let b = (n.pos.x, n.pos.y, n.pos.x + n.size.x, n.pos.y + n.size.y);
                                if r.intersects(world_rect(view, rect, b)) && !nsel.contains(&n.id) {
                                    nsel.push(n.id.clone());
                                }
                            }
                            self.canvas.nodes_sel = nsel;
                        }
                    }
                }
                Drag::Paint { erase } => {
                    if let Some(ei) = edit_idx {
                        if let Some(li) = led_at(&items[ei], p) {
                            self.paint_led(&items[ei], li, *erase);
                        }
                    }
                }
            }
        }
        if !dragging && self.canvas.drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
            if !matches!(
                self.canvas.drag,
                Some(Drag::Pan) | Some(Drag::Marquee { .. })
            ) {
                self.mark_dirty();
            }
            if let Some(Drag::Devices { orig, nodes, .. }) = self.canvas.drag.as_ref() {
                if let ([], [(id, _)], Some(p)) = (&orig[..], &nodes[..], ui.input(|i| i.pointer.latest_pos())) {
                    let id = id.clone();
                    self.chart_drop(&graph, &id, to_world(view, rect, p));
                }
            }
            if let Some(Drag::Wire { from }) = self.canvas.drag.take() {
                if let Some(p) = ui.input(|i| i.pointer.latest_pos()) {
                    let hit = graph.hit(view, rect, p);
                    self.node_wire_drop(&graph, &from, hit, to_world(view, rect, p));
                }
            }
            self.canvas.drag = None;
        }

        // ---- Clicks ----
        if let Some(p) = pointer {
            if (resp.clicked() || resp.double_clicked()) && edit_idx.is_none() && self.node_click(&graph, node_at(p), add) {
                // Handled by the node.
            } else if resp.double_clicked() {
                match edit_idx {
                    Some(ei) if !world_rect(view, rect, item_box(&items[ei])).contains(p) => {
                        self.canvas.editing = None;
                        self.canvas.sel_leds.clear();
                    }
                    Some(_) => {}
                    None => {
                        if let Some(di) = device_at(p) {
                            let key = items[di].d.desc.key.clone();
                            if items[di].d.desc.backend != "Screen" {
                                self.canvas.editing = Some(key.clone());
                            }
                            self.canvas.sel_leds.clear();
                            self.canvas.sel = vec![key.clone()];
                            self.selected = Some(key);
                        } else {
                            // Double-click on empty space: show everything.
                            view = fit(&items, gbox, rect, fit_area);
                        }
                    }
                }
            } else if resp.clicked() || resp.secondary_clicked() {
                let secondary = resp.secondary_clicked();
                match edit_idx {
                    Some(ei) => {
                        let it = &items[ei];
                        match led_at(it, p) {
                            Some(li) if paint_tool => self.paint_led(it, li, secondary),
                            Some(li) if !secondary => {
                                let name = it.d.desc.leds[li].name.clone();
                                if mods.command {
                                    if !self.canvas.sel_leds.remove(&name) {
                                        self.canvas.sel_leds.insert(name);
                                    }
                                } else {
                                    self.canvas.sel_leds = [name].into_iter().collect();
                                }
                            }
                            Some(_) => {}
                            None if !secondary => {
                                let inside = world_rect(view, rect, item_box(it)).contains(p);
                                match device_at(p) {
                                    // Clicking another device leaves LED editing.
                                    Some(di) if !inside => {
                                        let key = items[di].d.desc.key.clone();
                                        self.canvas.editing = None;
                                        self.canvas.sel_leds.clear();
                                        self.canvas.sel = vec![key.clone()];
                                        self.selected = Some(key);
                                    }
                                    _ => {
                                        if !mods.command {
                                            self.canvas.sel_leds.clear();
                                        }
                                    }
                                }
                            }
                            None => {}
                        }
                    }
                    None if !secondary => match device_at(p) {
                        Some(di) => {
                            let key = items[di].d.desc.key.clone();
                            if add {
                                if let Some(pos) = self.canvas.sel.iter().position(|k| k == &key) {
                                    self.canvas.sel.remove(pos);
                                    if self.selected.as_ref() == Some(&key) {
                                        self.selected = self.canvas.sel.last().cloned();
                                    }
                                } else {
                                    self.canvas.sel.push(key.clone());
                                    self.selected = Some(key);
                                }
                            } else {
                                self.canvas.sel = vec![key.clone()];
                                self.selected = Some(key);
                                self.canvas.nodes_sel.clear();
                                self.canvas.node_sel = None;
                            }
                        }
                        None if bg_at(p) == Some(background::Part::Lock) => {
                            let mut st = self.settings.lock().unwrap();
                            st.background.locked = !st.background.locked;
                            drop(st);
                            self.mark_dirty();
                        }
                        None if bg_at(p).is_some() => self.select_background(),
                        None => {
                            if !add {
                                self.canvas.sel.clear();
                                self.selected = None;
                                self.canvas.nodes_sel.clear();
                                self.canvas.bg_sel = false;
                            }
                        }
                    },
                    None => {}
                }
            }
        }

        // ---- Keyboard ----
        let no_focus = ui.ctx().memory(|m| m.focused().is_none());
        if no_focus {
            {
                let node_pos: Vec<(String, Pos2)> = graph.nodes.iter().map(|n| (n.id.clone(), n.pos)).collect();
                self.canvas_keys(ui, &items, &node_pos, edit_idx);
            }
        }

        drop(input);
        let draw_dev = crate::prof::scope("canvas: draw devices");
        // ---- Draw ----
        draw_grid(&painter, view, rect);
        let hover = if self.canvas.drag.is_none() {
            resp.hover_pos()
        } else {
            None
        };
        let mut tip: Option<String> = None;
        let mut order: Vec<usize> = (0..items.len()).collect();
        if let Some(ei) = edit_idx {
            order.retain(|&i| i != ei);
            order.push(ei);
        }
        let hovered_dev = hover.and_then(device_at);
        // The background, behind everything.
        self.canvas.bg_tab = None;
        if let Some(f) = bg.frame() {
            let r = background::rects(view, rect, f);
            let hovered = hovered_dev.is_none() && hover.and_then(|p| r.hit(p, bg.locked)).is_some();
            let label = format!("Background · {}", bg.fx.effect.label());
            background::draw(
                &painter,
                &r,
                snap.background.as_ref(),
                background::Look { label: &label, selected: self.canvas.bg_sel, hovered, locked: bg.locked },
            );
            if hovered {
                tip = Some(match hover.and_then(|p| r.hit(p, bg.locked)) {
                    Some(background::Part::Lock) if bg.locked => "Locked in place: click to unlock".to_string(),
                    Some(background::Part::Lock) => "Click to lock the background in place".to_string(),
                    Some(background::Part::Grip) => "Drag to resize the background".to_string(),
                    _ if bg.locked => "Background (locked): devices dragged over it play its colours. Click its name for its settings.".to_string(),
                    _ => "Background: devices dragged over it play its colours. Drag to move it; click for its settings.".to_string(),
                });
            }
            self.canvas.bg_tab = Some(r.tab.center());
        }
        for &i in &order {
            let it = &items[i];
            let is_edit = edit_idx == Some(i);
            let dim = edit_idx.is_some() && !is_edit;
            let selected = self.canvas.sel.contains(&it.d.desc.key);
            let fr = world_rect(view, rect, item_box(it));
            let alpha = if dim { 0.35 } else { 1.0 };
            painter.add(glass::shape(fr, glass::Glass::card(10.0)));
            if selected {
                painter.rect_filled(fr, CornerRadius::same(10), ACCENT.linear_multiply(0.07));
            }
            if dim {
                painter.rect_filled(fr, CornerRadius::same(10), Color32::from_black_alpha(140));
            }
            let stroke = if is_edit {
                Stroke::new(2.0_f32, ACCENT)
            } else if selected {
                Stroke::new(1.6_f32, ACCENT.linear_multiply(0.85))
            } else if hovered_dev == Some(i) && edit_idx.is_none() {
                Stroke::new(1.0_f32, Color32::from_gray(120))
            } else {
                Stroke::new(1.0_f32, Color32::from_gray(48))
            };
            painter.rect_stroke(fr, CornerRadius::same(10), stroke, StrokeKind::Outside);
            let title_col = if is_edit || selected {
                ACCENT
            } else {
                Color32::from_gray(200)
            };
            let title = if is_edit {
                format!("{} · editing LEDs", it.d.desc.name)
            } else {
                it.d.desc.name.clone()
            };
            let title = elide(&painter, &title, (fr.width() + view.zoom * 1.5).max(70.0));
            painter.text(
                fr.left_top() + Vec2::new(4.0, -5.0),
                Align2::LEFT_BOTTOM,
                title,
                FontId::proportional(12.5),
                title_col.linear_multiply(alpha),
            );
            if let Some(e) = &it.d.error {
                painter.text(
                    fr.right_top() + Vec2::new(-4.0, -5.0),
                    Align2::RIGHT_BOTTOM,
                    "⚠",
                    FontId::proportional(13.0),
                    AMBER,
                );
                if hovered_dev == Some(i) {
                    tip = Some(e.clone());
                }
            }
            if it.d.desc.backend == "Screen" {
                let sr = world_rect(view, rect, it.g.bbox);
let _s = crate::prof::scope("canvas: screen previews");
                                self.screens.paint(&painter, &it.d.desc.key, sr, alpha);
                if hovered_dev == Some(i) && edit_idx.is_none() && tip.is_none() {
                    tip = Some(format!(
                        "{}: click for its settings, drag to move",
                        it.d.desc.name
                    ));
                }
                continue;
            }
            let ts = |x: f32, y: f32| to_screen(view, rect, x, y);
            if let Some((kind, _)) = it.g.body {
                super::shapes::draw_body(&painter, kind, &it.g, &it.d.desc, &ts, view.zoom, alpha);
            }
            let centre =
                it.g.body
                    .map(|(_, b)| ts((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0));
            let ring_n =
                it.d.desc
                    .leds
                    .iter()
                    .filter(|l| l.shape == crate::devices::Shape::Ring)
                    .count();
            for (li, l) in it.d.desc.leds.iter().enumerate() {
                let r = led_rect(view, rect, &it.g, li);
                let c = it.d.colors.get(li).copied().unwrap_or_default();
                let led_sel = is_edit && self.canvas.sel_leds.contains(&l.name);
                let led_hover = is_edit && hover.map(|h| r.contains(h)).unwrap_or(false);
                super::shapes::draw_led(
                    &painter,
                    &super::shapes::LedDraw {
                        shape: l.shape,
                        rect: r,
                        color: c,
                        name: &l.name,
                        alpha,
                        dim,
                        zoom: view.zoom,
                        centre,
                        ring_n,
                        selected: led_sel,
                        hover: led_hover,
                    },
                );
                if led_hover {
                    tip = Some(format!("{}  {}", l.name, c.hex()));
                }
            }
            if let Some(t) = nodes::draw_strip(&painter, it, &graph, view, rect, alpha, hover) {
                tip = Some(t);
            }
            if hovered_dev == Some(i) && edit_idx.is_none() && tip.is_none() {
                tip = Some(format!(
                    "{}: click for settings, drag to move, double-click to edit its LEDs",
                    it.d.desc.name
                ));
            }
        }
        drop(draw_dev);
        let draw_nodes = crate::prof::scope("canvas: draw nodes, wires, graphs");
        {
            let wire_from = match (&self.canvas.drag, ui.input(|i| i.pointer.latest_pos())) {
                (Some(Drag::Wire { from }), Some(p)) => Some((from, p)),
                _ => None,
            };
            let node_hover = if self.canvas.drag.is_none() { resp.hover_pos() } else { ui.input(|i| i.pointer.latest_pos()) };
            if let Some(t) = self.draw_nodes(&painter, &graph, view, rect, node_hover, wire_from) {
                if self.canvas.drag.is_none() {
                    tip = Some(t);
                }
            }
        }
        if let (Some(Drag::Marquee { start, .. }), Some(p)) = (self.canvas.drag.as_ref(), pointer) {
            let r = Rect::from_two_pos(*start, p);
            painter.rect_filled(r, CornerRadius::same(3), ACCENT.linear_multiply(0.12));
            painter.rect_stroke(
                r,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, ACCENT),
                StrokeKind::Inside,
            );
        }
        if items.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if snap.scanning {
                    "Looking for devices…"
                } else {
                    "No devices yet. Plug one in and it appears here."
                },
                FontId::proportional(15.0),
                MUTED,
            );
        }
        if let Some(t) = tip {
            resp.clone().on_hover_text_at_pointer(t);
        }
        drop(draw_nodes);
        let _rest = crate::prof::scope("canvas: overlays and widgets");
        self.canvas.view = Some(view);

        // ---- Rotate icon on the selected device ----
        if edit_idx.is_none() && self.canvas.sel.len() == 1 && self.canvas.drag.is_none() {
            if let Some(it) = items.iter().find(|it| it.d.desc.key == self.canvas.sel[0]) {
                let fr = world_rect(view, rect, item_box(it));
                let c = fr.right_top() + Vec2::new(-10.0, -13.0);
                let r = Rect::from_center_size(c, Vec2::splat(20.0));
                let key = it.d.desc.key.clone();
                let resp = ui
                    .interact(r, ui.id().with(("rotate", &key)), Sense::click())
                    .on_hover_text("Rotate 90°");
                painter.circle_filled(c, 10.0, if resp.hovered() { ACCENT } else { Color32::from_white_alpha(40) });
                rotate_icon(&painter, c, if resp.hovered() { Color32::BLACK } else { Color32::WHITE });
                if resp.clicked() {
                    let mut st = self.settings.lock().unwrap();
                    let s = st.device(&key);
                    rotate_about_centre(&it.d.desc, s, 1);
                    drop(st);
                    self.mark_dirty();
                }
            }
        }

        // ---- Fan curves: in-card editing and the New curve button ----
        if edit_idx.is_none() && !fans_now.hide_nodes {
            self.node_widgets(ui, &graph, view, rect);
            let r = Rect::from_min_size(Pos2::new(rect.left() + 24.0, self.top_h + 8.0), Vec2::new(124.0, 30.0));
            painter.add(glass::shape(r, glass::Glass::card(15.0)));
            let b = ui
                .put(r, egui::Button::new(RichText::new("+  New curve").color(Color32::WHITE)).frame(false))
                .on_hover_text("Add a fan curve card: pick its temperature, shape it by dragging its points, then drag its right dot onto fans");
            if b.clicked() {
                self.new_curve_at(to_world(view, rect, fit_area.center()));
            }
        }
        // ---- New virtual device: next to New curve ----
        if edit_idx.is_none() {
            let x = if fans_now.hide_nodes { 24.0 } else { 24.0 + 124.0 + 10.0 };
            let r = Rect::from_min_size(Pos2::new(rect.left() + x, self.top_h + 8.0), Vec2::new(184.0, 30.0));
            painter.add(glass::shape(r, glass::Glass::card(15.0)));
            let b = ui
                .put(r, egui::Button::new(RichText::new("+  New virtual device").color(Color32::WHITE)).frame(false))
                .on_hover_text("Add a device you don't own to the grid, to test games and effects on it");
            if b.clicked() {
                self.vdev.open = true;
            }
        }

        // ---- LED selection bar and hints ----
        if let Some(ei) = edit_idx {
            let bar = Rect::from_min_size(
                Pos2::new(rect.left() + 24.0, self.top_h + 6.0),
                Vec2::new(rect.width() - PANEL_W - 70.0, 30.0),
            );
            let mut tb = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let slot = tb.painter().add(egui::Shape::Noop);
            tb.add_space(12.0);
            tb.label(RichText::new(format!("Selecting LEDs on {}", items[ei].d.desc.name)).color(ACCENT));
            let n = self.canvas.sel_leds.len();
            if n > 0 {
                tb.label(RichText::new(format!("· {n} selected")).color(Color32::WHITE));
            }
            if tb.button("Done").clicked() {
                self.canvas.editing = None;
                self.canvas.sel_leds.clear();
            }
            tb.add_space(6.0);
            let r = tb.min_rect().expand2(Vec2::new(0.0, 4.0));
            tb.painter().set(slot, glass::shape(r, glass::Glass::card(r.height() / 2.0)));
        }
        let hint = match edit_idx {
            Some(_) => "Click / Ctrl-click / drag a box to select LEDs, then pick an effect in the panel: it applies only to them. Drag selected LEDs to move them (Alt: no snapping). Esc when done.",
            None => "Click a device for its settings · drag to move · double-click a device to pick its LEDs · double-click empty space to fit · wheel zooms, right-drag pans",
        };
        painter.text(
            rect.left_bottom() + Vec2::new(14.0, -12.0),
            Align2::LEFT_BOTTOM,
            hint,
            FontId::proportional(12.0),
            MUTED,
        );
    }

    fn paint_led(&mut self, it: &Item, li: usize, erase: bool) {
        let name = it.d.desc.leds[li].name.clone();
        let mut st = self.settings.lock().unwrap();
        let s = st.device(&it.d.desc.key);
        if erase {
            s.custom.remove(&name);
        } else {
            let c = s.fx.color;
            s.custom.insert(name, c);
            s.fx.effect = EffectKind::Custom;
        }
        drop(st);
        self.mark_dirty();
    }

    fn canvas_keys(&mut self, ui: &egui::Ui, items: &[Item], node_pos: &[(String, Pos2)], edit_idx: Option<usize>) {
        use egui::Key;
        let (esc, all, shift, arrows) = ui.input(|i| {
            let a = |k| i.key_pressed(k);
            let dx = a(Key::ArrowRight) as i32 - a(Key::ArrowLeft) as i32;
            let dy = a(Key::ArrowDown) as i32 - a(Key::ArrowUp) as i32;
            (
                a(Key::Escape),
                i.modifiers.command && a(Key::A),
                i.modifiers.shift,
                (dx, dy),
            )
        });
        if esc {
            if edit_idx.is_some() {
                self.canvas.editing = None;
                self.canvas.sel_leds.clear();
            } else {
                self.canvas.sel.clear();
                self.canvas.nodes_sel.clear();
                self.canvas.bg_sel = false;
                self.canvas.node_sel = None;
                self.selected = None;
            }
        }
        if all {
            match edit_idx {
                Some(ei) => {
                    self.canvas.sel_leds = items[ei]
                        .d
                        .desc
                        .leds
                        .iter()
                        .map(|l| l.name.clone())
                        .collect()
                }
                None => {
                    self.canvas.sel = items.iter().map(|it| it.d.desc.key.clone()).collect();
                    self.canvas.nodes_sel = node_pos.iter().map(|(id, _)| id.clone()).collect();
                }
            }
        }
        if arrows != (0, 0) {
            let mult = if shift { 4.0 } else { 1.0 };
            let mut st = self.settings.lock().unwrap();
            match edit_idx {
                Some(ei) => {
                    let it = &items[ei];
                    let rot = it.s.place.map(|p| p.rot).unwrap_or(0);
                    let (dx, dy) = layout::unrotate(
                        rot,
                        arrows.0 as f32 * 0.25 * mult,
                        arrows.1 as f32 * 0.25 * mult,
                    );
                    let local = layout::local_centres(&it.d.desc, &it.s);
                    let s = st.device(&it.d.desc.key);
                    for (l, (x, y)) in it.d.desc.leds.iter().zip(local) {
                        if self.canvas.sel_leds.contains(&l.name) {
                            s.led_pos.insert(l.name.clone(), [x + dx, y + dy]);
                        }
                    }
                }
                None => {
                    for k in &self.canvas.sel {
                        let s = st.device(k);
                        let mut p = s.place.unwrap_or_default();
                        p.x += arrows.0 as f32 * 0.5 * mult;
                        p.y += arrows.1 as f32 * 0.5 * mult;
                        s.place = Some(p);
                    }
                    for (id, p) in node_pos.iter().filter(|(id, _)| self.canvas.nodes_sel.contains(id)) {
                        st.fans.nodes.insert(id.clone(), [p.x + arrows.0 as f32 * 0.25 * mult, p.y + arrows.1 as f32 * 0.25 * mult]);
                    }
                }
            }
            drop(st);
            self.mark_dirty();
        }
    }
}

/// Turn a device a quarter turn (1 = clockwise, 3 = anticlockwise) about the
/// centre of its LEDs, so it spins in place.
pub fn rotate_about_centre(desc: &crate::devices::DeviceDesc, s: &mut DeviceSettings, turn: u8) {
    let p = s.place.unwrap_or_default();
    let g = layout::geom(desc, s);
    let c = ((g.bbox.0 + g.bbox.2) / 2.0, (g.bbox.1 + g.bbox.3) / 2.0);
    let rot = (p.rot + turn) & 3;
    let g0 = layout::geom_at(
        desc,
        s,
        Placement {
            x: 0.0,
            y: 0.0,
            rot,
        },
    );
    let c0 = ((g0.bbox.0 + g0.bbox.2) / 2.0, (g0.bbox.1 + g0.bbox.3) / 2.0);
    s.place = Some(Placement {
        x: layout::snap(c.0 - c0.0, 0.25),
        y: layout::snap(c.1 - c0.1, 0.25),
        rot,
    });
}

fn draw_grid(p: &egui::Painter, v: View, rect: Rect) {
    let step = [1.0f32, 2.0, 5.0, 10.0, 20.0]
        .into_iter()
        .find(|s| s * v.zoom >= 16.0)
        .unwrap_or(50.0);
    let w0 = to_world(v, rect, rect.min);
    let w1 = to_world(v, rect, rect.max);
    let col = Color32::from_gray(40);
    let mut x = (w0.x / step).floor() * step;
    while x <= w1.x {
        let mut y = (w0.y / step).floor() * step;
        while y <= w1.y {
            p.circle_filled(to_screen(v, rect, x, y), 1.1, col);
            y += step;
        }
        x += step;
    }
}

/// Shorten `text` with an ellipsis so it fits in `max_w` pixels.
fn elide(p: &egui::Painter, text: &str, max_w: f32) -> String {
    let font = FontId::proportional(12.5);
    let width = |s: &str| {
        p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (1..chars.len()).rev() {
        let s: String = chars[..n].iter().collect::<String>() + "…";
        if width(&s) <= max_w {
            return s;
        }
    }
    "…".into()
}

/// Width of the floating device panel.
pub const PANEL_W: f32 = 410.0;

/// Screen rectangle of the floating device panel.
pub fn panel_rect(screen: Rect, top_h: f32) -> Rect {
    Rect::from_min_max(
        Pos2::new(screen.right() - PANEL_W - 14.0, top_h + 4.0),
        Pos2::new(screen.right() - 14.0, screen.bottom() - 14.0),
    )
}

/// A circular arrow (clockwise) centred on `c`.
fn rotate_icon(p: &egui::Painter, c: Pos2, col: Color32) {
    let r = 5.5;
    let pts: Vec<Pos2> = (0..=20)
        .map(|i| {
            let a = (-200.0_f32 + i as f32 * 13.0).to_radians();
            c + Vec2::new(a.cos(), a.sin()) * r
        })
        .collect();
    let end = *pts.last().unwrap();
    p.add(egui::Shape::line(pts, Stroke::new(1.6_f32, col)));
    // Arrow head at the end, pointing along the clockwise direction.
    let a = (-200.0_f32 + 260.0).to_radians();
    let tangent = Vec2::new(-a.sin(), a.cos());
    let normal = Vec2::new(a.cos(), a.sin());
    p.add(egui::Shape::convex_polygon(
        vec![end + tangent * 3.2, end - normal * 2.8, end + normal * 2.8],
        col,
        Stroke::NONE,
    ));
}
