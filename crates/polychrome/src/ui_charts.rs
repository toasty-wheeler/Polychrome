//! Graphs of readings on the device grid.
//!
//! Tick "Graph" next to a reading (a temperature, a fan's speed, the HM Hub's
//! voltage and current) and a graph of its last minutes hangs under that card.
//! Drag a graph away from its card and it becomes a window of its own; drop
//! one graph onto another to show their readings together.

use super::nodes::{Graph, NKind, Node};
use super::*;
use crate::fans::{Chart, FanSettings};
use crate::readings::{self, Unit};

const CHART_W: f32 = 14.0;
const HEAD: f32 = 1.5;
const PLOT: f32 = 4.2;
const LEGEND_ROW: f32 = 0.6;
const GAP: f32 = 0.3;

pub const CHART_COL: Color32 = Color32::from_rgb(0x7E, 0xE0, 0x81);
const SERIES: [Color32; 6] = [
    Color32::from_rgb(0xF2, 0x8C, 0x3E),
    Color32::from_rgb(0x4C, 0xB8, 0xF2),
    Color32::from_rgb(0x7E, 0xE0, 0x81),
    Color32::from_rgb(0xC0, 0x8C, 0xF5),
    Color32::from_rgb(0xF2, 0x6D, 0x9C),
    Color32::from_rgb(0xF2, 0xD0, 0x4C),
];

pub fn series_color(i: usize) -> Color32 {
    SERIES[i % SERIES.len()]
}

/// Height of a graph card with `n` readings.
pub fn chart_h(n: usize) -> f32 {
    HEAD + LEGEND_ROW * n.max(1) as f32 + PLOT + 0.4
}

pub fn chart_id(node: &str) -> Option<u32> {
    node.strip_prefix("g:")?.parse().ok()
}

fn bx(n: &Node) -> (f32, f32, f32, f32) {
    (n.pos.x, n.pos.y, n.pos.x + n.size.x, n.pos.y + n.size.y)
}

/// Where a graph's owner card is: a node, or a device ("d:" + key).
fn owner_box(owner: &str, nodes: &[Node], items: &[Item]) -> Option<(f32, f32, f32, f32)> {
    match owner.strip_prefix("d:") {
        Some(k) => items.iter().find(|it| it.d.desc.key == k).map(item_box),
        None => nodes.iter().find(|n| n.id == owner).map(bx),
    }
}

/// Add the graph nodes, after every other node is placed. Attached graphs
/// stack under their owner; the rest sit where they were left.
pub(super) fn add_charts(nodes: &mut Vec<Node>, items: &[Item], fs: &FanSettings) {
    let mut under: std::collections::HashMap<String, f32> = Default::default();
    for c in &fs.charts {
        let id = format!("g:{}", c.id);
        let h = chart_h(c.series.len());
        let ob = c.owner.as_deref().and_then(|o| owner_box(o, nodes, items));
        let saved = fs.nodes.get(&id).map(|p| Pos2::new(p[0], p[1]));
        let (pos, w) = match (c.attached, ob, c.owner.as_ref()) {
            (true, Some(b), Some(o)) => {
                let y = under.entry(o.clone()).or_insert(b.3);
                let p = Pos2::new(b.0, *y + GAP);
                *y += GAP + h;
                (p, (b.2 - b.0).max(8.0))
            }
            (_, ob, _) => (saved.or(ob.map(|b| Pos2::new(b.2 + 1.0, b.1))).unwrap_or(Pos2::ZERO), CHART_W),
        };
        nodes.push(Node { id, kind: NKind::Chart(c.clone()), pos, size: Vec2::new(w, h), anchor: None });
    }
}

/// Draw a graph card's content: legend rows and the plot.
pub(super) fn draw_chart(p: &egui::Painter, r: Rect, head: Rect, c: &Chart, zoom: f32, names: &std::collections::BTreeMap<String, String>, target: bool) {
    let data = readings::get(&c.series);
    let now = readings::now();
    let span = c.minutes.max(0.5) * 60.0;
    let fsz = (0.5 * zoom).min(15.0);
    let text = fsz >= 5.0;
    let pad = 0.3 * zoom;
    let name_of = |id: &str, s: &readings::Series| names.get(id).cloned().unwrap_or_else(|| s.name.clone());
    if text {
        let title = match &data[..] {
            [(id, s)] => name_of(id, s),
            [] => "Graph".into(),
            d => format!("{} readings", d.len()),
        };
        let hsz = (0.42 * HEAD * zoom).clamp(fsz, 16.0);
        p.text(Pos2::new(head.left() + pad + 0.2 * zoom, head.center().y), Align2::LEFT_CENTER, elide(p, &title, r.width() * 0.7), FontId::proportional(hsz), Color32::WHITE);
        p.text(Pos2::new(head.right() - pad, head.center().y), Align2::RIGHT_CENTER, format!("{:.0} min", c.minutes), FontId::proportional(fsz * 0.8), MUTED);
    }
    let rows = c.series.len().max(1) as f32;
    let legend = Rect::from_min_max(Pos2::new(r.left() + pad, head.bottom() + 0.15 * zoom), Pos2::new(r.right() - pad, head.bottom() + 0.15 * zoom + LEGEND_ROW * rows * zoom));
    let plot = Rect::from_min_max(Pos2::new(r.left() + pad, legend.bottom() + 0.15 * zoom), Pos2::new(r.right() - pad, r.bottom() - pad));
    p.rect_filled(plot, 3.0, Color32::from_black_alpha(70));
    for k in 1..4 {
        let y = plot.top() + plot.height() * k as f32 / 4.0;
        p.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0_f32, Color32::from_white_alpha(10)));
    }
    if data.is_empty() {
        if text {
            p.text(plot.center(), Align2::CENTER_CENTER, "Waiting for readings…", FontId::proportional(fsz * 0.9), MUTED);
        }
        return;
    }
    let t0 = now - span;
    let visible = |s: &readings::Series| s.points.iter().filter(|(t, _)| *t >= t0).copied().collect::<Vec<_>>();
    let pts: Vec<Vec<(f32, f32)>> = data.iter().map(|(_, s)| visible(s)).collect();
    let range = |v: &[(f32, f32)], unit: Unit| {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for (_, x) in v {
            lo = lo.min(*x);
            hi = hi.max(*x);
        }
        if lo > hi {
            return (0.0, 1.0);
        }
        // Keep flat readings from filling the plot with noise.
        let min_span = match unit {
            Unit::Celsius => 6.0,
            Unit::Rpm => 200.0,
            Unit::Percent => 10.0,
            Unit::Volts => 0.2,
            Unit::Amps => 0.2,
            Unit::Watts => 1.0,
        };
        let mid = (lo + hi) / 2.0;
        let half = ((hi - lo) / 2.0).max(min_span / 2.0) * 1.12;
        let lo = if lo >= 0.0 { (mid - half).max(0.0) } else { mid - half };
        (lo, lo + half * 2.0)
    };
    let units: Vec<Unit> = data.iter().map(|(_, s)| s.unit).collect();
    let shared = units.windows(2).all(|w| w[0] == w[1]);
    let shared_range = shared.then(|| range(&pts.concat(), units[0]));
    let to = |t: f32, v: f32, (lo, hi): (f32, f32)| {
        Pos2::new(plot.left() + (t - t0) / span * plot.width(), plot.bottom() - (v - lo) / (hi - lo).max(1e-6) * plot.height())
    };
    let ps = p.with_clip_rect(plot.intersect(p.clip_rect()));
    for (i, ((_, s), v)) in data.iter().zip(&pts).enumerate() {
        let rg = shared_range.unwrap_or_else(|| range(v, s.unit));
        let one_temp = data.len() == 1 && s.unit == Unit::Celsius;
        let col = series_color(i);
        let line: Vec<Pos2> = v.iter().map(|(t, x)| to(*t, *x, rg)).collect();
        if one_temp {
            // A single temperature: the line runs green to red with the heat.
            for (a, b) in line.windows(2).zip(v.windows(2)) {
                ps.line_segment([a[0], a[1]], Stroke::new(1.8_f32, super::nodes::temp_color(b[1].1)));
            }
        } else if line.len() > 1 {
            ps.add(egui::Shape::line(line.clone(), Stroke::new(1.6_f32, col)));
        }
        if let (Some(last), Some((_, x))) = (line.last(), v.last()) {
            ps.circle_filled(*last, 2.8, if one_temp { super::nodes::temp_color(*x) } else { col });
        }
    }
    if text {
        let font = FontId::proportional(fsz * 0.85);
        for (i, (id, s)) in data.iter().enumerate() {
            let y = legend.top() + LEGEND_ROW * zoom * (i as f32 + 0.5);
            let col = series_color(i);
            let val = s.last().map(|v| s.unit.format(v)).unwrap_or_else(|| "—".into());
            let vcol = if data.len() == 1 && s.unit == Unit::Celsius { s.last().map(super::nodes::temp_color).unwrap_or(MUTED) } else { col };
            if data.len() > 1 {
                p.circle_filled(Pos2::new(legend.left() + 0.15 * zoom, y), (0.12 * zoom).clamp(2.0, 5.0), col);
            }
            if data.len() == 1 {
                // The title names it; show the value and the range in view.
                let (lo, hi) = pts[0].iter().fold((f32::MAX, f32::MIN), |(a, b), (_, v)| (a.min(*v), b.max(*v)));
                p.text(Pos2::new(legend.left(), y), Align2::LEFT_CENTER, format!("now {val}"), font.clone(), vcol);
                if lo <= hi {
                    p.text(Pos2::new(legend.right(), y), Align2::RIGHT_CENTER, format!("low {} · high {}", s.unit.format(lo), s.unit.format(hi)), font.clone(), MUTED);
                }
                continue;
            }
            let x0 = legend.left() + 0.4 * zoom;
            p.text(Pos2::new(x0, y), Align2::LEFT_CENTER, elide(p, &name_of(id, s), legend.width() * 0.62), font.clone(), Color32::from_gray(200));
            p.text(Pos2::new(legend.right(), y), Align2::RIGHT_CENTER, val, font.clone(), vcol);
        }
        if let Some((lo, hi)) = shared_range {
            let small = FontId::proportional(fsz * 0.7);
            p.text(plot.left_top() + Vec2::new(3.0, 2.0), Align2::LEFT_TOP, units[0].format(hi), small.clone(), Color32::from_white_alpha(90));
            p.text(plot.left_bottom() + Vec2::new(3.0, -2.0), Align2::LEFT_BOTTOM, units[0].format(lo), small, Color32::from_white_alpha(90));
        }
    }
    if target {
        p.rect_filled(r, 6.0, ACCENT.linear_multiply(0.12));
        p.text(plot.center(), Align2::CENTER_CENTER, "Drop to combine", FontId::proportional((fsz * 1.2).max(11.0)), ACCENT);
    }
}

/// "Graph" checkboxes for a card's readings: (reading id, label).
pub(crate) fn graph_toggles(ui: &mut egui::Ui, fs: &mut FanSettings, owner: &str, list: &[(String, String)]) -> bool {
    let mut changed = false;
    if list.is_empty() {
        return false;
    }
    ui.add_space(6.0);
    ui.label(RichText::new("Graphs").size(11.5).color(MUTED).strong());
    for (id, label) in list {
        let mut on = fs.charted(id);
        if ui.checkbox(&mut on, label.as_str()).on_hover_text("Show a graph of this reading under the card").changed() {
            fs.set_charted(owner, id, on);
            changed = true;
        }
    }
    changed
}

/// The side panel for a selected graph. Returns false once the graph is gone.
pub(super) fn chart_panel(ui: &mut egui::Ui, fs: &mut FanSettings, id: u32, owner_name: Option<String>) -> bool {
    let Some(ci) = fs.charts.iter().position(|c| c.id == id) else {
        return false;
    };
    ui.label(RichText::new("Graph").size(18.0).strong().color(Color32::WHITE));
    let data = readings::list();
    let label = |sid: &str| -> (String, String) {
        let d = data.iter().find(|d| d.0 == sid);
        let name = fs.names.get(sid).cloned().or_else(|| d.map(|d| d.1.clone())).unwrap_or_else(|| sid.into());
        let val = d.and_then(|d| d.3.map(|v| d.2.format(v))).unwrap_or_else(|| "—".into());
        (name, val)
    };
    let mut remove = None;
    for (i, sid) in fs.charts[ci].series.iter().enumerate() {
        let (name, val) = label(sid);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.5, series_color(i));
            ui.label(name);
            ui.label(RichText::new(val).color(series_color(i)).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Take this reading off the graph").clicked() {
                    remove = Some(sid.clone());
                }
            });
        });
    }
    if let Some(sid) = remove {
        fs.charts[ci].series.retain(|s| s != &sid);
        if fs.charts[ci].series.is_empty() {
            fs.set_charted("", &sid, false);
            fs.charts.retain(|c| c.id != id);
            fs.nodes.remove(&format!("g:{id}"));
            return false;
        }
    }
    let mut add = None;
    egui::ComboBox::from_id_salt("chart-add").width(240.0).selected_text("Add a reading…").height(360.0).show_ui(ui, |ui| {
        for (sid, name, unit, v) in &data {
            if fs.charts[ci].series.contains(sid) {
                continue;
            }
            let shown = fs.names.get(sid).unwrap_or(name);
            let t = match v {
                Some(v) => format!("{shown}   {}", unit.format(*v)),
                None => shown.clone(),
            };
            if ui.selectable_label(false, t).clicked() {
                add = Some(sid.clone());
            }
        }
    });
    if let Some(sid) = add {
        // A reading lives on one graph: take it off any other first.
        for c in fs.charts.iter_mut().filter(|c| c.id != id) {
            c.series.retain(|s| s != &sid);
        }
        if let Some(c) = fs.charts.iter_mut().find(|c| c.id == id) {
            c.series.push(sid);
        }
        let other: Vec<u32> = fs.charts.iter().filter(|c| c.series.is_empty()).map(|c| c.id).collect();
        fs.charts.retain(|c| !c.series.is_empty());
        for o in other {
            fs.nodes.remove(&format!("g:{o}"));
        }
    }
    let Some(ci) = fs.charts.iter().position(|c| c.id == id) else {
        return false;
    };
    let c = &mut fs.charts[ci];
    ui.horizontal(|ui| {
        ui.label("Show the last");
        for m in [1.0, 5.0, 15.0] {
            ui.selectable_value(&mut c.minutes, m, format!("{m:.0} min"));
        }
    });
    if let Some(o) = owner_name {
        ui.checkbox(&mut c.attached, format!("Hang under {o}")).on_hover_text("Off: the graph is a window of its own you can put anywhere");
    }
    let mut split = false;
    let mut delete = false;
    ui.horizontal(|ui| {
        if c.series.len() > 1 && ui.button("Split into separate graphs").clicked() {
            split = true;
        }
        if ui.button("Remove graph").clicked() {
            delete = true;
        }
    });
    ui.label(RichText::new("Drop a graph onto another to show them together. Drag a graph off its card to make it a window.").color(MUTED).size(12.5));
    if split {
        fs.split_chart(id);
    }
    if delete {
        fs.charts.retain(|c| c.id != id);
        fs.nodes.remove(&format!("g:{id}"));
        return false;
    }
    true
}

impl App {
    /// Push cards under a newly attached graph down so it doesn't cover them.
    /// Each graph does this once.
    pub(super) fn chart_room(&mut self, graph: &Graph, items: &[Item]) {
        let attached_to = |n: &Node| match &n.kind {
            NKind::Chart(c) if c.attached => c.owner.clone(),
            _ => None,
        };
        for n in &graph.nodes {
            let NKind::Chart(c) = &n.kind else { continue };
            if !c.attached || !self.canvas.chart_room.insert(c.id) {
                continue;
            }
            let cb = bx(n);
            let owner = c.owner.clone().unwrap_or_default();
            let boxes: Vec<(String, (f32, f32, f32, f32))> = items
                .iter()
                .map(|it| (format!("d:{}", it.d.desc.key), item_box(it)))
                .chain(graph.nodes.iter().filter(|m| attached_to(m).is_none()).map(|m| (m.id.clone(), bx(m))))
                .filter(|(id, _)| *id != owner && *id != n.id)
                .filter(|(_, b)| b.0 < cb.2 - 0.01 && b.2 > cb.0 + 0.01 && b.1 >= cb.1 - GAP - 0.01)
                .collect();
            let dy = boxes.iter().filter(|(_, b)| b.1 < cb.3 + 1.0).map(|(_, b)| cb.3 + 1.0 - b.1).fold(0.0_f32, f32::max);
            if dy <= 0.0 {
                continue;
            }
            let dy = layout::snap(dy + 0.24, 0.5);
            let mut st = self.settings.lock().unwrap();
            for (id, b) in &boxes {
                match id.strip_prefix("d:") {
                    Some(k) => {
                        if let Some(pl) = st.device_or_default(k).place {
                            st.device(k).place = Some(Placement { y: pl.y + dy, ..pl });
                        }
                    }
                    None => {
                        st.fans.nodes.insert(id.clone(), [b.0, b.1 + dy]);
                    }
                }
            }
            drop(st);
            self.mark_dirty();
        }
    }

    /// A graph dropped on another one: combine them. True when it merged.
    pub(super) fn chart_drop(&mut self, graph: &Graph, dragged: &str, world: Pos2) -> bool {
        let Some(from) = chart_id(dragged) else { return false };
        let target = graph
            .nodes
            .iter()
            .rev()
            .filter(|n| n.id != dragged && chart_id(&n.id).is_some())
            .find(|n| {
                let b = bx(n);
                world.x >= b.0 && world.x <= b.2 && world.y >= b.1 && world.y <= b.3
            });
        let Some(into) = target.and_then(|n| chart_id(&n.id)) else { return false };
        let merged = self.settings.lock().unwrap().fans.merge_charts(from, into);
        if merged {
            self.canvas.nodes_sel = vec![format!("g:{into}")];
            self.canvas.node_sel = Some(super::nodes::NodeSel::Chart(into));
            self.mark_dirty();
        }
        merged
    }
}
