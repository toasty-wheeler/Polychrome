//! Fans, temperatures and fan curves as nodes on the device grid.
//!
//! Each piece of hardware gets a temperature node (one row and output port
//! per sensor) and a node per fan, tied to its device by a dashed line. Fan
//! curves sit between them: drag from a temperature to a curve's input to
//! pick what it reads, and from a curve's output to any number of fans. Drag
//! from a connected input to unplug it. Clicking a curve or fan opens it in
//! the side panel.

use super::*;
use crate::fans::{self, CurveKind, FanCurve, FanSettings, MixFunc};
use crate::sensors::{self, Fan, Group, GroupKind};
use egui::epaint::CubicBezierShape;

const HEAD: f32 = 1.5;
const ROW: f32 = 1.0;
const TW: f32 = 10.0;
const CW: f32 = 10.0;
const CGRAPH: f32 = 4.4;
const FW: f32 = 8.5;
const FBODY: f32 = 7.2;
/// The speed line under a fan card's fan.
const FAN_FOOT: f32 = 1.2;
/// Height of a whole fan card.
pub const FAN_CARD_H: f32 = HEAD + FBODY;
/// The row of controls in a curve card (type and temperature pickers).
const CTRL: f32 = 1.3;

const TEMP_COL: Color32 = Color32::from_rgb(0xF2, 0x8C, 0x3E);
const CURVE_COL: Color32 = Color32::from_rgb(0xA0, 0x84, 0xF5);
const FAN_COL: Color32 = Color32::from_rgb(0x4C, 0xB8, 0xF2);

#[derive(Clone, Debug, PartialEq)]
pub enum NodeSel {
    Curve(String),
    Fan(String),
    Temps(String),
    Chart(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Port {
    TempOut(String),
    CurveIn(String),
    CurveOut(String),
    FanIn(String),
}

impl Port {
    fn is_out(&self) -> bool {
        matches!(self, Port::TempOut(_) | Port::CurveOut(_))
    }
}

pub enum NKind {
    Temps(Group),
    Curve(FanCurve),
    Fan(Fan),
    Chart(fans::Chart),
}

/// What a node is physically part of.
pub enum Anchor {
    Device((f32, f32, f32, f32)),
    Node(String),
}

pub struct Node {
    pub id: String,
    pub kind: NKind,
    pub pos: Pos2,
    pub size: Vec2,
    pub anchor: Option<Anchor>,
}

pub struct Graph {
    pub nodes: Vec<Node>,
    /// Temperature dots on device cards.
    pub extra: Vec<(Port, Pos2)>,
    pub state: sensors::State,
    pub fans: FanSettings,
}

pub enum Hit {
    Port(Port),
    Node(usize),
}

/// The LED device a piece of sensor hardware belongs to, if it has lighting.
pub(super) fn map_device(items: &[Item], g: &Group) -> Option<usize> {
    let usable = |it: &Item| !it.d.desc.key.starts_with("emu:") && it.d.desc.backend != "Screen";
    if g.kind == GroupKind::Memory {
        let keys: Vec<(usize, &str, &str)> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| usable(it))
            .map(|(i, it)| (i, it.d.desc.key.as_str(), it.d.desc.name.as_str()))
            .collect();
        let dimm = g.id.strip_prefix("/memory/dimm/").and_then(|n| n.parse().ok())?;
        return ram_device(&keys, dimm);
    }
    items.iter().position(|it| {
        if !usable(it) {
            return false;
        }
        let n = it.d.desc.name.to_lowercase();
        match g.kind {
            GroupKind::Motherboard => n.contains("motherboard") || it.d.desc.backend == "ASUS Aura USB",
            GroupKind::Gpu => ["geforce", "rtx", "radeon", "graphics", "gpu"].iter().any(|k| n.contains(k)),
            GroupKind::Cooler => it.d.desc.key == "nzxt:170E" || n.contains("kraken"),
            _ => false,
        }
    })
}

/// The RAM stick lighting device for memory slot `dimm`. `devs` are
/// (index, key, name) of the devices on the grid. Sticks found by OpenRGB
/// carry their SMBus address (ENE sticks sit at 0x70 + slot); without
/// addresses, a single RAM device takes every slot and several are matched
/// in order. A slot with no lighting device of its own gets none.
fn ram_device(devs: &[(usize, &str, &str)], dimm: usize) -> Option<usize> {
    const WORDS: [&str; 10] = ["trident", "dram", "dimm", "ddr4", "ddr5", " ram", "memory", "vengeance", "dominator", "fury"];
    let mut ram: Vec<&(usize, &str, &str)> = devs
        .iter()
        .filter(|(_, _, n)| {
            let n = format!(" {}", n.to_lowercase());
            WORDS.iter().any(|w| n.contains(w))
        })
        .collect();
    ram.sort_by_key(|(_, k, _)| *k);
    let addr = |k: &str| {
        let a = k.rsplit_once("address 0x")?.1;
        u8::from_str_radix(a.get(..2)?, 16).ok()
    };
    if !ram.is_empty() && ram.iter().all(|(_, k, _)| addr(k).is_some()) {
        let base = if ram.iter().all(|(_, k, _)| addr(k).is_some_and(|a| (0x70..0x78).contains(&a))) { 0x70 } else {
            ram.iter().filter_map(|(_, k, _)| addr(k)).min()?
        };
        return ram.iter().find(|(_, k, _)| addr(k) == Some(base + dimm as u8)).map(|(i, _, _)| *i);
    }
    match ram.len() {
        0 => None,
        1 => Some(ram[0].0),
        _ => ram.get(dimm).map(|(i, _, _)| *i),
    }
}

#[cfg(test)]
mod ram_tests {
    use super::ram_device;

    #[test]
    fn ram_temperatures_go_to_their_own_stick() {
        let k = |a: u8| format!("openrgb:ENE DRAM:I2C: PawnIO SMBus i801 0, address 0x{a:02X}");
        let (k0, k1, k3) = (k(0x70), k(0x71), k(0x73));
        let devs = [(0, "aura:mb", "ASUS Aura motherboard"), (4, k3.as_str(), "ENE DRAM"), (2, k0.as_str(), "ENE DRAM"), (3, k1.as_str(), "ENE DRAM")];
        assert_eq!(ram_device(&devs, 0), Some(2));
        assert_eq!(ram_device(&devs, 1), Some(3));
        assert_eq!(ram_device(&devs, 2), None);
        assert_eq!(ram_device(&devs, 3), Some(4));
        let kit = [(1, "chroma:gskill", "G.Skill Trident Z")];
        assert_eq!(ram_device(&kit, 3), Some(1));
        let names = [(1, "chroma:gskill", "Gravastar mouse")];
        assert_eq!(ram_device(&names, 0), None);
    }
}

// ---------------------------------------------------------------------------
// Temperature strip at the bottom of a device card

const TILE: f32 = 3.4;
const TILE_GAP: f32 = 0.2;

/// Side of a square tile and the number of columns for a card of frame box `b`.
fn strip_grid(b: (f32, f32, f32, f32), n: usize) -> (f32, usize) {
    let w = b.2 - b.0 - 0.4;
    let side = TILE.min(w);
    let cols = (((w + TILE_GAP) / (side + TILE_GAP)).floor() as usize).clamp(1, n.max(1));
    // A narrow card (the RAM) gets two columns of smaller tiles rather than a tall stack.
    let half = (w - TILE_GAP) / 2.0;
    if cols == 1 && n > 1 && half >= 1.6 {
        return (half, 2);
    }
    (side, cols)
}

/// Extra height a device card needs for `n` temperatures.
pub(super) fn strip_height(b: (f32, f32, f32, f32), n: usize) -> f32 {
    if n == 0 {
        return 0.0;
    }
    let (side, cols) = strip_grid(b, n);
    let rows = n.div_ceil(cols);
    0.35 + rows as f32 * (side + TILE_GAP)
}

/// World rectangles of each square temperature tile (frame box `b` without the strip).
fn strip_cells(b: (f32, f32, f32, f32), n: usize) -> Vec<Rect> {
    let (side, cols) = strip_grid(b, n);
    (0..n)
        .map(|i| {
            let (c, r) = ((i % cols) as f32, (i / cols) as f32);
            let min = Pos2::new(b.0 + 0.2 + c * (side + TILE_GAP), b.3 + 0.3 + r * (side + TILE_GAP));
            Rect::from_min_size(min, Vec2::splat(side))
        })
        .collect()
}

/// Where a tile's output dot sits: its bottom-right corner.
fn tile_port(c: Rect) -> Pos2 {
    Pos2::new(c.right() - 0.4, c.bottom() - 0.4)
}

fn strip_ports(it: &Item) -> Vec<(Port, Pos2)> {
    let b = frame_box(&it.g);
    strip_cells(b, it.temps.len())
        .into_iter()
        .zip(&it.temps)
        .map(|(c, s)| (Port::TempOut(s.id.clone()), tile_port(c)))
        .collect()
}

/// Draw a device's temperatures inside its card as a grid of square tiles. Returns a tooltip.
pub(super) fn draw_strip(p: &egui::Painter, it: &Item, g: &Graph, v: View, rect: Rect, alpha: f32, hover: Option<Pos2>) -> Option<String> {
    if it.temps.is_empty() {
        return None;
    }
    let b = frame_box(&it.g);
    let zoom = v.zoom;
    let ts = |w: Pos2| to_screen(v, rect, w.x, w.y);
    let y = ts(Pos2::new(b.0, b.3 + 0.05)).y;
    p.line_segment([Pos2::new(ts(Pos2::new(b.0 + 0.2, 0.0)).x, y), Pos2::new(ts(Pos2::new(b.2 - 0.2, 0.0)).x, y)], Stroke::new(1.0_f32, Color32::from_white_alpha(22)));
    let mut tip = None;
    for (c, s) in strip_cells(b, it.temps.len()).into_iter().zip(&it.temps) {
        let r = Rect::from_min_max(ts(c.min), ts(c.max));
        let t = sensors::valid_temp(s.value).unwrap_or(0.0);
        let col = temp_color(t);
        p.rect_filled(r, (0.3 * zoom).min(10.0), Color32::from_black_alpha(80));
        p.rect_stroke(r, (0.3 * zoom).min(10.0), Stroke::new(1.0_f32, col.linear_multiply(0.35 * alpha)), egui::StrokeKind::Inside);
        let side = r.width();
        let vsz = (side * 0.26).min(30.0);
        if vsz >= 6.0 {
            let name = g.fans.names.get(&s.id).cloned().unwrap_or_else(|| s.name.clone());
            let nsz = (side * 0.12).clamp(5.0, 13.0);
            p.text(Pos2::new(r.center().x, r.top() + side * 0.17), Align2::CENTER_CENTER, elide(p, &name, side * 0.88), FontId::proportional(nsz), Color32::from_gray(190).linear_multiply(alpha));
            p.text(Pos2::new(r.center().x, r.center().y + side * 0.03), Align2::CENTER_CENTER, format!("{t:.0}°"), FontId::proportional(vsz), col.linear_multiply(alpha));
        }
        let port = Port::TempOut(s.id.clone());
        let pc = ts(tile_port(c));
        let hot = hover.is_some_and(|h| h.distance(pc) < (0.35 * zoom).max(9.0));
        draw_port(p, pc, zoom, TEMP_COL, g.connected(&port), hot);
        if hover.is_some_and(|h| r.contains(h)) {
            tip = Some(format!("{} {t:.1}°C: drag from the dot to a curve (or a fan) to let it follow this temperature", s.name));
        }
    }
    tip
}

/// Speed tier of a fan reading and how fast its icon turns (revolutions per second).
fn spin_tier(rpm: Option<f32>) -> (&'static str, f32) {
    match rpm.unwrap_or(0.0) {
        r if r < 50.0 => ("OFF", 0.0),
        r if r < 700.0 => ("LOW", 0.5),
        r if r < 1300.0 => ("MED", 1.2),
        _ => ("HIGH", 2.3),
    }
}

fn draw_port(p: &egui::Painter, c: Pos2, zoom: f32, col: Color32, on: bool, hot: bool) {
    let pr = (0.17 * zoom).clamp(3.5, 7.0) * if hot { 1.35 } else { 1.0 };
    p.circle_filled(c, pr, if on { col } else { Color32::from_rgb(20, 22, 27) });
    p.circle_stroke(c, pr, Stroke::new(1.4_f32, col));
}

pub(super) fn build(items: &[Item], fs: &FanSettings, state: sensors::State, groups: &[Group]) -> Graph {
    let mut nodes = Vec::new();
    let mut extra = Vec::new();
    if fs.hide_nodes {
        super::charts::add_charts(&mut nodes, items, fs);
        return Graph { nodes, extra, state, fans: fs.clone() };
    }
    for it in items {
        extra.extend(strip_ports(it));
    }
    let mut bb = None;
    for it in items {
        bb = Some(layout::union(bb, item_box(it)));
    }
    let b = bb.unwrap_or((0.0, 0.0, 0.0, 0.0));
    let x0 = b.2 + 3.0;
    let (xc, xf) = (x0 + TW + 3.5, x0 + TW + 3.5 + CW + 3.5);
    let (mut ty, mut fy, mut cy) = (b.1, b.1, b.1);
    let pos = |id: &str, d: Pos2| fs.nodes.get(id).map(|p| Pos2::new(p[0], p[1])).unwrap_or(d);
    for g in groups {
        let dev = map_device(items, g).map(|i| item_box(&items[i]));
        let tid = format!("t:{}", g.id);
        for f in &g.fans {
            // Empty headers (no RPM) stay hidden unless a curve drives them;
            // graphics cards and coolers report 0 RPM when their fans stop.
            let linked = f.control.as_ref().is_some_and(|c| fs.links.contains_key(c));
            let spinning = f.rpm.is_some_and(|r| r > 0.0);
            if !(spinning || linked || matches!(g.kind, GroupKind::Gpu | GroupKind::Cooler)) {
                continue;
            }
            let id = format!("f:{}", f.id);
            nodes.push(Node {
                id: id.clone(),
                pos: pos(&id, Pos2::new(xf, fy)),
                size: Vec2::new(FW, HEAD + FBODY),
                anchor: Some(match dev {
                    Some(d) => Anchor::Device(d),
                    None => Anchor::Node(tid.clone()),
                }),
                kind: NKind::Fan(f.clone()),
            });
            fy += HEAD + FBODY + 0.5;
        }
        fy += 0.7;
        if dev.is_none() {
            // Hardware without lighting (CPU, drives) gets a card of its own.
            let h = HEAD + ROW * g.temps.len().max(1) as f32 + 0.25;
            nodes.push(Node { id: tid.clone(), pos: pos(&tid, Pos2::new(x0, ty)), size: Vec2::new(TW, h), anchor: None, kind: NKind::Temps(g.clone()) });
            ty += h + 1.0;
        }
    }
    for c in &fs.curves {
        let id = format!("c:{}", c.name);
        nodes.push(Node { id: id.clone(), pos: pos(&id, Pos2::new(xc, cy)), size: Vec2::new(CW, HEAD + CTRL + CGRAPH), anchor: None, kind: NKind::Curve(c.clone()) });
        cy += HEAD + CTRL + CGRAPH + 1.0;
    }
    super::charts::add_charts(&mut nodes, items, fs);
    Graph { nodes, extra, state, fans: fs.clone() }
}

impl Graph {
    pub fn bbox(&self) -> Option<(f32, f32, f32, f32)> {
        let mut bb = None;
        for n in &self.nodes {
            bb = Some(layout::union(bb, (n.pos.x, n.pos.y, n.pos.x + n.size.x, n.pos.y + n.size.y)));
        }
        bb
    }

    pub fn ports(n: &Node) -> Vec<(Port, Pos2)> {
        let (x, y, w) = (n.pos.x, n.pos.y, n.size.x);
        let hy = y + HEAD * 0.5;
        match &n.kind {
            NKind::Temps(g) => g
                .temps
                .iter()
                .enumerate()
                .map(|(i, s)| (Port::TempOut(s.id.clone()), Pos2::new(x + w, y + HEAD + ROW * (i as f32 + 0.5))))
                .collect(),
            NKind::Curve(c) => {
                let mut v = vec![(Port::CurveOut(c.name.clone()), Pos2::new(x + w, hy))];
                if !matches!(c.kind, CurveKind::Fixed { .. }) {
                    v.push((Port::CurveIn(c.name.clone()), Pos2::new(x, hy)));
                }
                v
            }
            NKind::Fan(f) => f.control.iter().map(|c| (Port::FanIn(c.clone()), Pos2::new(x, hy))).collect(),
            NKind::Chart(_) => Vec::new(),
        }
    }

    /// Every port: node ports plus the temperature dots on device cards.
    pub fn all_ports(&self) -> Vec<(Port, Pos2)> {
        self.nodes.iter().flat_map(Self::ports).chain(self.extra.iter().cloned()).collect()
    }

    pub fn port_pos(&self, p: &Port) -> Option<Pos2> {
        self.all_ports().into_iter().find(|(q, _)| q == p).map(|(_, x)| x)
    }

    pub fn hit(&self, v: View, rect: Rect, p: Pos2) -> Option<Hit> {
        let r = (0.35 * v.zoom).max(9.0);
        for (i, n) in self.nodes.iter().enumerate().rev() {
            for (port, wp) in Self::ports(n) {
                if to_screen(v, rect, wp.x, wp.y).distance(p) <= r {
                    return Some(Hit::Port(port));
                }
            }
            if node_rect(v, rect, n).contains(p) {
                return Some(Hit::Node(i));
            }
        }
        for (port, wp) in &self.extra {
            if to_screen(v, rect, wp.x, wp.y).distance(p) <= r {
                return Some(Hit::Port(port.clone()));
            }
        }
        None
    }

    fn sensor_name(&self, id: &str) -> String {
        if let Some(n) = self.fans.names.get(id) {
            return n.clone();
        }
        self.state
            .hw
            .iter()
            .flat_map(|h| &h.sensors)
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.rsplit('/').take(2).collect::<Vec<_>>().join(" "))
    }

    /// Logical connections: (from, to, colour).
    fn wires(&self) -> Vec<(Port, Port, Color32)> {
        let mut w = Vec::new();
        for c in &self.fans.curves {
            if let Some(s) = c.kind.source() {
                w.push((Port::TempOut(s.into()), Port::CurveIn(c.name.clone()), TEMP_COL));
            }
            if let CurveKind::Mix { curves, .. } = &c.kind {
                for p in curves {
                    w.push((Port::CurveOut(p.clone()), Port::CurveIn(c.name.clone()), CURVE_COL));
                }
            }
        }
        for (f, c) in &self.fans.links {
            w.push((Port::CurveOut(c.clone()), Port::FanIn(f.clone()), FAN_COL));
        }
        w
    }

    fn connected(&self, p: &Port) -> bool {
        self.wires().iter().any(|(a, b, _)| a == p || b == p)
    }
}

fn node_rect(v: View, rect: Rect, n: &Node) -> Rect {
    world_rect(v, rect, (n.pos.x, n.pos.y, n.pos.x + n.size.x, n.pos.y + n.size.y))
}

// ---------------------------------------------------------------------------
// Editing connections

/// Connect two ports (either order). Returns false if they don't fit.
pub fn connect(fs: &mut FanSettings, a: &Port, b: &Port, name_of: &dyn Fn(&str) -> String) -> bool {
    let (out, inp) = if a.is_out() { (a, b) } else { (b, a) };
    if inp.is_out() || !out.is_out() {
        return false;
    }
    match (out, inp) {
        (Port::TempOut(s), Port::CurveIn(c)) => fs
            .curves
            .iter_mut()
            .find(|k| &k.name == c)
            .map(|k| k.kind.set_source(s))
            .unwrap_or(false),
        (Port::TempOut(s), Port::FanIn(f)) => {
            // A shortcut: temperature straight to a fan makes a curve for it.
            let name = fans::unique_name(&fs.curves, &name_of(s));
            fs.curves.push(fans::new_curve(name.clone(), "Linear", s));
            fs.links.insert(f.clone(), name);
            true
        }
        (Port::CurveOut(c), Port::FanIn(f)) => {
            fs.links.insert(f.clone(), c.clone());
            true
        }
        (Port::CurveOut(c), Port::CurveIn(m)) if c != m => match fs.curves.iter_mut().find(|k| &k.name == m) {
            Some(FanCurve { kind: CurveKind::Mix { curves, .. }, .. }) => {
                if !curves.contains(c) {
                    curves.push(c.clone());
                }
                true
            }
            _ => false,
        },
        _ => false,
    }
}

/// Unplug an input. Returns the output it was plugged into, so the wire can
/// be carried somewhere else.
pub fn unplug(fs: &mut FanSettings, p: &Port) -> Option<Port> {
    match p {
        Port::FanIn(f) => fs.links.remove(f).map(Port::CurveOut),
        Port::CurveIn(c) => {
            let k = fs.curves.iter_mut().find(|k| &k.name == c)?;
            match &mut k.kind {
                CurveKind::Mix { curves, .. } => curves.pop().map(Port::CurveOut),
                kind => {
                    let s = kind.source()?.to_string();
                    kind.set_source("");
                    Some(Port::TempOut(s))
                }
            }
        }
        _ => None,
    }
}

impl App {
    /// A primary drag starting on a node: pull a wire (returned), or select
    /// the node so the caller moves the whole selection (None). `add`: Ctrl or
    /// Shift held, which keeps the rest of the selection.
    pub(super) fn node_drag_start(&mut self, g: &Graph, h: Hit, add: bool) -> Option<Drag> {
        match h {
            Hit::Port(p) if p.is_out() || !g.connected(&p) => Some(Drag::Wire { from: p }),
            Hit::Port(p) => {
                let mut st = self.settings.lock().unwrap();
                let from = unplug(&mut st.fans, &p);
                drop(st);
                self.mark_dirty();
                Some(Drag::Wire { from: from.unwrap_or(p) })
            }
            Hit::Node(i) => {
                let n = &g.nodes[i];
                if !self.canvas.nodes_sel.contains(&n.id) {
                    if !add {
                        self.canvas.nodes_sel.clear();
                        self.canvas.sel.clear();
                        self.selected = None;
                    }
                    self.canvas.nodes_sel.push(n.id.clone());
                }
                self.canvas.node_sel = node_sel_of(n);
                None
            }
        }
    }

    /// A wire dropped at `p`: plug it in, or make a new curve on empty space.
    pub(super) fn node_wire_drop(&mut self, g: &Graph, from: &Port, hit: Option<Hit>, world: Pos2) {
        let name_of = |id: &str| g.sensor_name(id);
        let mut st = self.settings.lock().unwrap();
        match hit {
            Some(Hit::Port(to)) => {
                connect(&mut st.fans, from, &to, &name_of);
            }
            Some(Hit::Node(i)) => {
                // Dropped on a node body: use its matching port.
                let to = Graph::ports(&g.nodes[i]).into_iter().map(|(p, _)| p).find(|p| p.is_out() != from.is_out());
                if let Some(to) = to {
                    connect(&mut st.fans, from, &to, &name_of);
                }
            }
            None => {
                if let Port::TempOut(s) = from {
                    let name = fans::unique_name(&st.fans.curves, &name_of(s));
                    st.fans.curves.push(fans::new_curve(name.clone(), "Linear", s));
                    st.fans.nodes.insert(format!("c:{name}"), [world.x, world.y - HEAD * 0.5]);
                    self.canvas.node_sel = Some(NodeSel::Curve(name));
                }
            }
        }
    }

    /// A click on a node selects it; with `add` (Ctrl or Shift) it toggles the
    /// node in the selection. Returns true when the click was on a node.
    pub(super) fn node_click(&mut self, g: &Graph, h: Option<Hit>, add: bool) -> bool {
        match h {
            Some(Hit::Node(i)) => {
                let n = &g.nodes[i];
                if add {
                    if let Some(pos) = self.canvas.nodes_sel.iter().position(|x| x == &n.id) {
                        self.canvas.nodes_sel.remove(pos);
                        // The panel follows the last node still selected.
                        self.canvas.node_sel = self
                            .canvas
                            .nodes_sel
                            .last()
                            .and_then(|id| g.nodes.iter().find(|m| &m.id == id))
                            .and_then(node_sel_of);
                    } else {
                        self.canvas.nodes_sel.push(n.id.clone());
                        self.canvas.node_sel = node_sel_of(n);
                    }
                } else {
                    self.canvas.nodes_sel = vec![n.id.clone()];
                    self.canvas.node_sel = node_sel_of(n);
                    self.canvas.sel.clear();
                    self.selected = None;
                }
                true
            }
            Some(Hit::Port(_)) => true,
            None => {
                if !add {
                    self.canvas.node_sel = None;
                }
                false
            }
        }
    }
}

fn node_sel_of(n: &Node) -> Option<NodeSel> {
    Some(match &n.kind {
        NKind::Curve(c) => NodeSel::Curve(c.name.clone()),
        NKind::Fan(f) => NodeSel::Fan(f.id.clone()),
        NKind::Temps(g) => NodeSel::Temps(g.id.clone()),
        NKind::Chart(c) => NodeSel::Chart(c.id),
    })
}

// ---------------------------------------------------------------------------
// Drawing

fn bezier_points(a: Pos2, b: Pos2) -> [Pos2; 4] {
    let dx = ((b.x - a.x).abs() * 0.5).max(40.0);
    [a, a + Vec2::new(dx, 0.0), b - Vec2::new(dx, 0.0), b]
}

fn wire(p: &egui::Painter, a: Pos2, b: Pos2, col: Color32, w: f32) {
    let pts = bezier_points(a, b);
    p.add(CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, Stroke::new(w + 3.0, col.linear_multiply(0.12))));
    p.add(CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, Stroke::new(w, col)));
}

/// The dashed grey line from a device to its sensors and fans.
fn physical(p: &egui::Painter, a: Pos2, b: Pos2) {
    let c = CubicBezierShape::from_points_stroke(bezier_points(a, b), false, Color32::TRANSPARENT, Stroke::NONE);
    let pts: Vec<Pos2> = (0..=32).map(|i| c.sample(i as f32 / 32.0)).collect();
    p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.3_f32, Color32::from_gray(95)), 6.0, 4.0));
    p.circle_filled(a, 3.0, Color32::from_gray(110));
}

pub(super) fn temp_color(t: f32) -> Color32 {
    if t < 50.0 {
        ACCENT
    } else if t < 75.0 {
        AMBER
    } else {
        RED
    }
}

fn hw_icon(p: &egui::Painter, c: Pos2, r: f32, kind: GroupKind, col: Color32) {
    let s = Stroke::new((r * 0.16).max(1.0), col);
    let rr = |w: f32, h: f32| Rect::from_center_size(c, Vec2::new(w, h) * r);
    match kind {
        GroupKind::Cpu => {
            p.rect_stroke(rr(1.3, 1.3), 2.0, s, StrokeKind::Middle);
            p.rect_filled(rr(0.6, 0.6), 1.0, col);
            for i in 0..3 {
                let o = (i as f32 - 1.0) * 0.4 * r;
                for (a, b) in [(Vec2::new(o, -0.65 * r), Vec2::new(o, -0.95 * r)), (Vec2::new(o, 0.65 * r), Vec2::new(o, 0.95 * r)), (Vec2::new(-0.65 * r, o), Vec2::new(-0.95 * r, o)), (Vec2::new(0.65 * r, o), Vec2::new(0.95 * r, o))] {
                    p.line_segment([c + a, c + b], s);
                }
            }
        }
        GroupKind::Gpu => {
            p.rect_stroke(rr(2.0, 1.2), 2.0, s, StrokeKind::Middle);
            p.circle_stroke(c + Vec2::new(-0.45 * r, 0.0), 0.38 * r, s);
            p.circle_stroke(c + Vec2::new(0.45 * r, 0.0), 0.38 * r, s);
        }
        GroupKind::Storage => {
            p.rect_stroke(rr(1.9, 1.1), 2.0, s, StrokeKind::Middle);
            p.line_segment([c + Vec2::new(-0.6 * r, 0.2 * r), c + Vec2::new(0.2 * r, 0.2 * r)], s);
            p.circle_filled(c + Vec2::new(0.6 * r, 0.2 * r), 0.12 * r, col);
        }
        GroupKind::Cooler => {
            p.circle_stroke(c, 0.9 * r, s);
            p.circle_stroke(c, 0.45 * r, s);
        }
        GroupKind::Memory => {
            p.rect_stroke(rr(2.0, 0.8), 1.0, s, StrokeKind::Middle);
            for i in 0..4 {
                p.rect_filled(Rect::from_center_size(c + Vec2::new((i as f32 - 1.5) * 0.42 * r, 0.0), Vec2::new(0.25, 0.35) * r), 0.0, col);
            }
        }
        GroupKind::Motherboard | GroupKind::Other => {
            p.rect_stroke(rr(1.7, 1.7), 2.0, s, StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(-0.25, -0.25) * r, Vec2::splat(0.6 * r)), 1.0, s, StrokeKind::Middle);
            p.line_segment([c + Vec2::new(0.25, 0.45) * r, c + Vec2::new(0.6, 0.45) * r], s);
            p.line_segment([c + Vec2::new(0.45, -0.5) * r, c + Vec2::new(0.45, 0.1) * r], s);
        }
    }
}

/// A case fan seen from the front: frame, ring, seven blades and a hub.
fn big_fan(p: &egui::Painter, c: Pos2, r: f32, angle: f32, col: Color32) {
    use std::f32::consts::TAU;
    let frame = Rect::from_center_size(c, Vec2::splat(r * 2.12));
    p.rect_stroke(frame, r * 0.22, Stroke::new((r * 0.035).max(1.0), col.linear_multiply(0.35)), StrokeKind::Inside);
    for k in 0..4 {
        let a = TAU * (k as f32 + 0.5) / 4.0;
        p.circle_stroke(c + Vec2::angled(a) * r * 1.3, (r * 0.07).max(1.5), Stroke::new(1.0_f32, col.linear_multiply(0.3)));
    }
    p.circle_filled(c, r, Color32::from_black_alpha(90));
    p.circle_stroke(c, r, Stroke::new((r * 0.05).max(1.0), col.linear_multiply(0.7)));
    let hub = r * 0.4;
    for i in 0..7 {
        let a = angle + i as f32 * TAU / 7.0;
        // A swept blade: root on the hub, tip leaning back along the rotation.
        let pts = vec![
            c + Vec2::angled(a - 0.32) * hub,
            c + Vec2::angled(a + 0.12) * hub,
            c + Vec2::angled(a + 0.42) * r * 0.93,
            c + Vec2::angled(a + 0.05) * r * 0.95,
            c + Vec2::angled(a - 0.22) * r * 0.7,
        ];
        p.add(egui::Shape::convex_polygon(pts, col.linear_multiply(0.55), Stroke::NONE));
    }
    p.circle_filled(c, hub, Color32::from_rgb(16, 18, 23));
    p.circle_stroke(c, hub, Stroke::new((r * 0.04).max(1.0), col));
}

impl App {
    pub(super) fn draw_nodes(&self, p: &egui::Painter, g: &Graph, v: View, rect: Rect, hover: Option<Pos2>, wire_from: Option<(&Port, Pos2)>) -> Option<String> {
        let ts = |w: Pos2| to_screen(v, rect, w.x, w.y);
        let zoom = v.zoom;
        let mut tip = None;
        // Physical links first (under everything).
        for n in &g.nodes {
            let r = node_rect(v, rect, n);
            let end = match n.kind {
                NKind::Fan(_) => Pos2::new(r.left(), r.bottom() - FBODY * 0.5 * zoom),
                _ => r.left_center(),
            };
            match &n.anchor {
                Some(Anchor::Device(b)) => physical(p, ts(Pos2::new(b.2, (b.1 + b.3) / 2.0)), end),
                Some(Anchor::Node(id)) => {
                    if let Some(t) = g.nodes.iter().find(|m| &m.id == id) {
                        let tr = node_rect(v, rect, t);
                        physical(p, tr.right_bottom() - Vec2::new(0.0, 0.25 * zoom), end);
                    }
                }
                None => {}
            }
        }
        let wires = g.wires();
        let hot = |port: &Port| hover.is_some_and(|h| g.port_pos(port).is_some_and(|w| ts(w).distance(h) < (0.35 * zoom).max(9.0)));
        let ww = (0.07 * zoom).clamp(1.5, 3.0);
        for (a, b, col) in &wires {
            if let (Some(pa), Some(pb)) = (g.port_pos(a), g.port_pos(b)) {
                wire(p, ts(pa), ts(pb), *col, ww);
            }
        }
        if let Some((from, to)) = wire_from {
            if let Some(pa) = g.port_pos(from) {
                let (a, b) = if from.is_out() { (ts(pa), to) } else { (to, ts(pa)) };
                wire(p, a, b, Color32::WHITE, ww);
            }
        }
        let fsz = (0.5 * zoom).min(16.0);
        let text = fsz >= 5.0;
        let font = |k: f32| FontId::proportional(fsz * k);
        let hsz = (0.42 * HEAD * zoom).clamp(fsz, 16.0);
        let htext = hsz >= 6.5;
        let hfont = FontId::proportional(hsz);
        for n in &g.nodes {
            let r = node_rect(v, rect, n);
            if !r.intersects(rect) {
                continue;
            }
            let rad = (0.28 * zoom).clamp(3.0, 12.0);
            let sel = self.canvas.node_sel.as_ref() == node_sel_of(n).as_ref() || self.canvas.nodes_sel.contains(&n.id);
            let hov = hover.is_some_and(|h| r.contains(h));
            let col = match n.kind {
                NKind::Temps(_) => TEMP_COL,
                NKind::Curve(_) => CURVE_COL,
                NKind::Fan(_) => FAN_COL,
                NKind::Chart(_) => super::charts::CHART_COL,
            };
            p.add(glass::shape(r, glass::Glass::card(rad)));
            p.rect_filled(r, rad, Color32::from_rgba_premultiplied(9, 10, 13, 190));
            let head = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + HEAD * zoom));
            let rad8 = rad.round() as u8;
            p.rect_filled(head, CornerRadius { nw: rad8, ne: rad8, sw: 0, se: 0 }, col.linear_multiply(0.22));
            let stroke = if sel {
                Stroke::new(1.8_f32, ACCENT)
            } else if hov {
                Stroke::new(1.0_f32, Color32::from_gray(130))
            } else {
                Stroke::new(1.0_f32, col.linear_multiply(0.45))
            };
            p.rect_stroke(r, rad, stroke, StrokeKind::Outside);
            let pad = 0.3 * zoom;
            match &n.kind {
                NKind::Temps(gr) => {
                    let ic = Pos2::new(head.left() + pad + 0.3 * zoom, head.center().y);
                    hw_icon(p, ic, 0.3 * zoom, gr.kind, col);
                    if htext {
                        let t = elide(p, &gr.name, r.width() - 1.3 * zoom);
                        p.text(Pos2::new(ic.x + 0.55 * zoom, head.center().y), Align2::LEFT_CENTER, t, hfont.clone(), Color32::WHITE);
                    }
                    if gr.temps.is_empty() && text {
                        p.text(Pos2::new(r.left() + pad, head.bottom() + ROW * 0.5 * zoom), Align2::LEFT_CENTER, "No temperature", font(0.9), MUTED);
                    }
                    for (i, s) in gr.temps.iter().enumerate() {
                        let y = head.bottom() + ROW * (i as f32 + 0.5) * zoom;
                        let val = sensors::valid_temp(s.value).unwrap_or(0.0);
                        if text {
                            let name = g.fans.names.get(&s.id).cloned().unwrap_or_else(|| s.name.clone());
                            p.text(Pos2::new(r.left() + pad, y), Align2::LEFT_CENTER, elide(p, &name, r.width() * 0.62), font(0.9), Color32::from_gray(200));
                            p.text(Pos2::new(r.right() - pad - 0.25 * zoom, y), Align2::RIGHT_CENTER, format!("{val:.1}°C"), font(0.95), temp_color(val));
                        }
                        if hov && hover.is_some_and(|h| (h.y - y).abs() < ROW * 0.5 * zoom) {
                            tip = Some(format!("{}: drag from the dot to a curve (or a fan) to let it follow this temperature", s.name));
                        }
                    }
                }
                NKind::Curve(c) => {
                    if htext {
                        p.text(Pos2::new(head.left() + pad + 0.2 * zoom, head.center().y), Align2::LEFT_CENTER, elide(p, &c.name, r.width() * 0.55), hfont.clone(), Color32::WHITE);
                        let out = g.state.curves.get(&c.name).map(|s| format!("{s:.0}%")).unwrap_or_else(|| "—".into());
                        p.text(Pos2::new(head.right() - pad - 0.2 * zoom, head.center().y), Align2::RIGHT_CENTER, out, hfont.clone(), CURVE_COL);
                    }
                    if zoom < WIDGET_ZOOM && text {
                        // Too small for the pickers: say what it is instead.
                        let src = match &c.kind {
                            CurveKind::Mix { func, .. } => func.label().to_string(),
                            CurveKind::Fixed { speed } => format!("{speed:.0}%"),
                            k => k.source().map(|s| g.sensor_name(s)).unwrap_or_else(|| "no temperature".into()),
                        };
                        let y = head.bottom() + CTRL * 0.5 * zoom;
                        p.text(Pos2::new(r.left() + pad, y), Align2::LEFT_CENTER, elide(p, &format!("{} · {src}", c.kind.label()), r.width() - 2.0 * pad), font(0.85), MUTED);
                    }
                    let body = curve_body(r, zoom);
                    self.curve_preview(p, g, c, body, text.then_some(fsz));
                    if hov && tip.is_none() {
                        tip = Some(format!("{} curve: click to edit · drag its right dot onto fans", c.kind.label()));
                    }
                }
                NKind::Fan(f) => {
                    let name = g.fans.names.get(&f.id).or_else(|| f.rpm_id.as_ref().and_then(|r| g.fans.names.get(r))).cloned().unwrap_or_else(|| f.name.clone());
                    if htext {
                        p.text(Pos2::new(head.left() + pad + 0.2 * zoom, head.center().y), Align2::LEFT_CENTER, elide(p, &name, r.width() * 0.6), hfont.clone(), Color32::WHITE);
                    }
                    let linked = f.control.as_ref().and_then(|c| g.fans.links.get(c));
                    let sent = f.control.as_ref().and_then(|c| g.state.speeds.get(c));
                    if text {
                        let who = match (f.control.is_some(), linked, sent) {
                            (false, ..) => "read only",
                            (_, Some(_), Some(_)) => "curve",
                            _ => "BIOS",
                        };
                        p.text(Pos2::new(head.right() - pad, head.center().y), Align2::RIGHT_CENTER, who, font(0.8), MUTED);
                    }
                    let rpm = f.rpm.unwrap_or(0.0);
                    let (tier, rps) = spin_tier(f.rpm);
                    // The spin angle advances with the frame clock; no extra
                    // repaints are asked for (the UI already redraws ~30 times a second).
                    let angle = {
                        let t = p.ctx().input(|i| i.time);
                        let mut spin = self.canvas.fan_spin.borrow_mut();
                        let e = spin.entry(f.id.clone()).or_insert((0.0, t));
                        let dt = (t - e.1).clamp(0.0, 0.1) as f32;
                        e.0 = (e.0 + dt * rps * std::f32::consts::TAU) % std::f32::consts::TAU;
                        e.1 = t;
                        e.0
                    };
                    // A big fan filling the card: set speed in its hub, the
                    // measured speed underneath.
                    let foot = FAN_FOOT * zoom;
                    let area = Rect::from_min_max(Pos2::new(r.left(), head.bottom()), Pos2::new(r.right(), r.bottom() - foot));
                    let fr = (area.width().min(area.height()) * 0.5 - 0.25 * zoom).max(2.0);
                    let set = sent.copied().or(f.pct);
                    let col = if rps > 0.0 { FAN_COL } else { MUTED };
                    big_fan(p, area.center(), fr, angle, col);
                    if text {
                        let pct = set.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "—".into());
                        let psz = (fr * 0.3).clamp(6.0, 34.0);
                        let pcol = if sent.is_some() { Color32::WHITE } else { Color32::from_gray(200) };
                        p.text(area.center(), Align2::CENTER_CENTER, pct, FontId::proportional(psz), pcol);
                        let fy = r.bottom() - foot * 0.55;
                        let rt = format!("{rpm:.0} RPM");
                        let rw = p.layout_no_wrap(rt.clone(), font(1.0), Color32::WHITE).size().x;
                        let tw = p.layout_no_wrap(tier.to_string(), font(0.75), Color32::WHITE).size().x;
                        let x0 = r.center().x - (rw + 0.3 * zoom + tw) / 2.0;
                        p.text(Pos2::new(x0, fy), Align2::LEFT_CENTER, rt, font(1.0), Color32::from_gray(225));
                        p.text(Pos2::new(x0 + rw + 0.3 * zoom, fy), Align2::LEFT_CENTER, tier, font(0.75), col);
                    }
                    if hov && tip.is_none() {
                        tip = Some(match (&f.control, linked) {
                            (None, _) => format!("{name}: speed reading only (this fan can't be set from here)"),
                            (Some(_), Some(c)) => format!("{name}: follows \"{c}\" · drag its left dot away to unplug"),
                            (Some(_), None) => format!("{name}: under BIOS control · drag a curve's right dot here"),
                        });
                    }
                }
                NKind::Chart(c) => {
                    // Another graph being dragged over this one: dropping combines them.
                    let target = hov
                        && matches!(&self.canvas.drag, Some(Drag::Devices { orig, nodes, .. }) if orig.is_empty() && nodes.len() == 1 && nodes[0].0 != n.id && super::charts::chart_id(&nodes[0].0).is_some());
                    super::charts::draw_chart(p, r, head, c, zoom, &g.fans.names, target);
                    if hov && tip.is_none() {
                        tip = Some("Graph: click to change it · drop it onto another graph to combine them".into());
                    }
                }
            }
            for (port, wp) in Graph::ports(n) {
                let c = ts(wp);
                let pr = (0.17 * zoom).clamp(3.5, 7.0);
                let on = wires.iter().any(|(a, b, _)| a == &port || b == &port);
                let pc = match port {
                    Port::TempOut(_) => TEMP_COL,
                    Port::CurveIn(_) | Port::CurveOut(_) => CURVE_COL,
                    Port::FanIn(_) => FAN_COL,
                };
                let big = if hot(&port) { 1.35 } else { 1.0 };
                p.circle_filled(c, pr * big, if on { pc } else { Color32::from_rgb(20, 22, 27) });
                p.circle_stroke(c, pr * big, Stroke::new(1.4_f32, pc));
            }
        }
        tip
    }

    /// A curve's shape: temperature 20..100 °C across, speed up.
    fn curve_preview(&self, p: &egui::Painter, g: &Graph, c: &FanCurve, r: Rect, fsz: Option<f32>) {
        p.rect_filled(r, 3.0, Color32::from_black_alpha(70));
        let (t0, t1) = (T0, T1);
        let at = |t: f32, s: f32| g_at(r, t, s);
        for s in [25.0, 50.0, 75.0] {
            p.line_segment([at(t0, s), at(t1, s)], Stroke::new(0.6_f32, Color32::from_white_alpha(14)));
        }
        for t in [40.0, 60.0, 80.0] {
            p.line_segment([at(t, 0.0), at(t, 100.0)], Stroke::new(0.6_f32, Color32::from_white_alpha(14)));
        }
        match &c.kind {
            CurveKind::Mix { curves, func } => {
                if let Some(f) = fsz {
                    let mut y = r.top() + f * 0.9;
                    p.text(Pos2::new(r.left() + 6.0, y), Align2::LEFT_CENTER, format!("{} of", func.label()), FontId::proportional(f * 0.85), MUTED);
                    for part in curves.iter().take(4) {
                        y += f * 1.15;
                        let v = g.state.curves.get(part).map(|s| format!("{s:.0}%")).unwrap_or_default();
                        p.text(Pos2::new(r.left() + 10.0, y), Align2::LEFT_CENTER, part, FontId::proportional(f * 0.85), Color32::from_gray(210));
                        p.text(Pos2::new(r.right() - 6.0, y), Align2::RIGHT_CENTER, v, FontId::proportional(f * 0.85), CURVE_COL);
                    }
                    if curves.is_empty() {
                        p.text(r.center(), Align2::CENTER_CENTER, "Drag curves into the left dot", FontId::proportional(f * 0.8), MUTED);
                    }
                }
            }
            kind => {
                let pts: Vec<Pos2> = (0..=80).map(|i| {
                    let t = t0 + (t1 - t0) * i as f32 / 80.0;
                    at(t, kind.at(t))
                }).collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.6_f32, CURVE_COL)));
                for (t, s) in handles(kind) {
                    let h = at(t, s);
                    p.circle_filled(h, 3.2, CURVE_COL);
                    p.circle_stroke(h, 4.6, Stroke::new(1.0_f32, Color32::from_white_alpha(120)));
                }
                let temp = kind.source().and_then(|s| sensors::temp_of(&g.state.hw, s));
                if let (Some(t), Some(s)) = (temp, g.state.curves.get(&c.name)) {
                    let d = at(t.clamp(t0, t1), *s);
                    p.circle_filled(d, 3.5, Color32::WHITE);
                    if let Some(f) = fsz {
                        p.text(Pos2::new(r.left() + 5.0, r.top() + f * 0.7), Align2::LEFT_CENTER, format!("{t:.0}°C"), FontId::proportional(f * 0.8), temp_color(t));
                    }
                } else if let (Some(f), true) = (fsz, kind.source().is_none() && !matches!(kind, CurveKind::Fixed { .. })) {
                    p.text(r.center(), Align2::CENTER_CENTER, "Drag a temperature here", FontId::proportional(f * 0.8), MUTED);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Side panel

    pub(super) fn node_panel(&mut self, ui: &mut egui::Ui, sel: NodeSel) {
        let state = sensors::state();
        let mut st = self.settings.lock().unwrap().clone();
        let before = st.fans.clone();
        let close = ui
            .horizontal(|ui| {
                ui.label(RichText::new(match &sel {
                    NodeSel::Curve(_) => "Fan curve",
                    NodeSel::Fan(_) => "Fan",
                    NodeSel::Temps(_) => "Temperatures",
                    NodeSel::Chart(_) => "Graph",
                }).size(11.5).color(MUTED).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.button("×").clicked()).inner
            })
            .inner;
        if close {
            self.canvas.node_sel = None;
            return;
        }
        let fs = &mut st.fans;
        let mut new_sel = Some(sel.clone());
        match &sel {
            NodeSel::Curve(name) => {
                let Some(i) = fs.curves.iter().position(|c| &c.name == name) else {
                    self.canvas.node_sel = None;
                    return;
                };
                let mut nm = name.clone();
                let r = ui.add(egui::TextEdit::singleline(&mut nm).font(FontId::proportional(18.0)).desired_width(f32::INFINITY));
                if r.changed() && !nm.trim().is_empty() && !fs.curves.iter().any(|c| c.name == nm) {
                    fans::rename_curve(fs, name, &nm);
                    new_sel = Some(NodeSel::Curve(nm.clone()));
                }
                let names: Vec<String> = fs.curves.iter().map(|c| c.name.clone()).collect();
                let c = fs.curves.iter_mut().find(|c| c.name == nm).unwrap();
                let out = state.curves.get(&c.name).copied();
                ui.horizontal(|ui| {
                    ui.label("Type");
                    egui::ComboBox::from_id_salt("curve-kind").selected_text(c.kind.label()).show_ui(ui, |ui| {
                        for k in ["Linear", "Graph", "Curved", "Mix", "Fixed"] {
                            if ui.selectable_label(c.kind.label() == k, k).clicked() && c.kind.label() != k {
                                c.kind.change_to(k);
                            }
                        }
                    });
                    if let Some(o) = out {
                        ui.label(RichText::new(format!("now {o:.0}%")).color(CURVE_COL).strong());
                    }
                });
                let _ = i;
                if let Some(s) = c.kind.source() {
                    let t = sensors::temp_of(&state.hw, s);
                    let sname = state.hw.iter().find(|h| h.sensors.iter().any(|x| x.id == s)).map(|h| {
                        let x = h.sensors.iter().find(|x| x.id == s).unwrap();
                        format!("{} · {}", h.name, x.name)
                    }).unwrap_or_else(|| s.to_string());
                    ui.label(RichText::new(format!("Reads {sname}{}", t.map(|t| format!(" ({t:.1}°C)")).unwrap_or_default())).color(MUTED).size(12.5));
                } else if !matches!(c.kind, CurveKind::Mix { .. } | CurveKind::Fixed { .. }) {
                    ui.label(RichText::new("Drag a temperature's dot onto this curve's left dot to pick what it reads.").color(AMBER).size(12.5));
                }
                ui.add_space(4.0);
                match &mut c.kind {
                    CurveKind::Linear { temp_min, temp_max, speed_min, speed_max, .. } => {
                        egui::Grid::new("lin").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                            ui.label("From");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(temp_min).range(0.0..=120.0).suffix("°C").speed(0.2));
                                ui.label("at");
                                ui.add(egui::DragValue::new(speed_min).range(0.0..=100.0).suffix("%").speed(0.2));
                            });
                            ui.end_row();
                            ui.label("To");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(temp_max).range(0.0..=120.0).suffix("°C").speed(0.2));
                                ui.label("at");
                                ui.add(egui::DragValue::new(speed_max).range(0.0..=100.0).suffix("%").speed(0.2));
                            });
                            ui.end_row();
                        });
                    }
                    CurveKind::Graph { points, .. } => {
                        let mut remove = None;
                        for (pi, pt) in points.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut pt[0]).range(0.0..=120.0).suffix("°C").speed(0.2));
                                ui.label("at");
                                ui.add(egui::DragValue::new(&mut pt[1]).range(0.0..=100.0).suffix("%").speed(0.2));
                                if ui.small_button("−").on_hover_text("Remove point").clicked() {
                                    remove = Some(pi);
                                }
                            });
                        }
                        if let Some(pi) = remove {
                            points.remove(pi);
                        }
                        if ui.button("Add point").clicked() {
                            let last = points.last().copied().unwrap_or([30.0, 30.0]);
                            points.push([(last[0] + 10.0).min(110.0), (last[1] + 10.0).min(100.0)]);
                        }
                        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    }
                    CurveKind::Mix { curves, func } => {
                        ui.horizontal(|ui| {
                            ui.label("Take the");
                            egui::ComboBox::from_id_salt("mixf").selected_text(func.label()).show_ui(ui, |ui| {
                                for f in MixFunc::ALL {
                                    ui.selectable_value(func, f, f.label());
                                }
                            });
                            ui.label("of");
                        });
                        let mut remove = None;
                        for (pi, part) in curves.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(part);
                                if let Some(v) = state.curves.get(part) {
                                    ui.label(RichText::new(format!("{v:.0}%")).color(CURVE_COL));
                                }
                                if ui.small_button("−").clicked() {
                                    remove = Some(pi);
                                }
                            });
                        }
                        if let Some(pi) = remove {
                            curves.remove(pi);
                        }
                        let others: Vec<&String> = names.iter().filter(|n| **n != nm && !curves.contains(n)).collect();
                        if !others.is_empty() {
                            egui::ComboBox::from_id_salt("mixadd").selected_text("Add a curve…").show_ui(ui, |ui| {
                                for o in others {
                                    if ui.selectable_label(false, o.as_str()).clicked() {
                                        curves.push(o.clone());
                                    }
                                }
                            });
                        }
                    }
                    CurveKind::Fixed { speed } => {
                        ui.add(egui::Slider::new(speed, 0.0..=100.0).suffix("%").fixed_decimals(0));
                    }
                }
                if !matches!(c.kind, CurveKind::Mix { .. } | CurveKind::Fixed { .. }) {
                    ui.horizontal(|ui| {
                        ui.label("Hysteresis");
                        ui.add(egui::DragValue::new(&mut c.hysteresis).range(0.0..=15.0).suffix("°C").speed(0.1));
                    })
                    .response
                    .on_hover_text("How far the temperature has to move before the fans follow, so they don't hunt up and down.");
                }
                let cname = c.name.clone();
                // A bigger preview.
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 120.0), Sense::hover());
                let g = Graph { nodes: Vec::new(), extra: Vec::new(), state: state.clone(), fans: fs.clone() };
                if let Some(c) = fs.curves.iter().find(|c| c.name == cname) {
                    self.curve_preview(ui.painter(), &g, c, r, Some(13.0));
                }
                let used: Vec<String> = fs.links.iter().filter(|(_, v)| **v == cname).map(|(k, _)| k.clone()).collect();
                ui.label(RichText::new(if used.is_empty() { "Not driving any fans yet: drag its right dot onto a fan.".to_string() } else { format!("Drives {} fan{}", used.len(), if used.len() == 1 { "" } else { "s" }) }).color(MUTED).size(12.5));
                ui.add_space(6.0);
                if ui.button(RichText::new("Delete curve").color(RED)).clicked() {
                    fans::delete_curve(fs, &cname);
                    new_sel = None;
                }
            }
            NodeSel::Fan(id) => {
                let fan = sensors::groups(&state.hw).into_iter().flat_map(|g| g.fans).find(|f| &f.id == id);
                let Some(fan) = fan else {
                    ui.label(RichText::new("This fan isn't reported right now.").color(MUTED));
                    self.canvas.node_sel = None;
                    return;
                };
                let key = fan.control.clone().unwrap_or(fan.id.clone());
                let mut nm = fs.names.get(&key).cloned().unwrap_or_else(|| fan.name.clone());
                if ui.add(egui::TextEdit::singleline(&mut nm).font(FontId::proportional(18.0)).desired_width(f32::INFINITY)).changed() {
                    if nm.trim().is_empty() || nm == fan.name {
                        fs.names.remove(&key);
                    } else {
                        fs.names.insert(key.clone(), nm.clone());
                    }
                }
                ui.label(RichText::new(format!("{:.0} RPM{}", fan.rpm.unwrap_or(0.0), fan.pct.map(|p| format!(" · {p:.0}%")).unwrap_or_default())).color(FAN_COL).size(16.0));
                match &fan.control {
                    None => {
                        ui.label(RichText::new("This fan only reports its speed; it can't be set from here.").color(MUTED));
                    }
                    Some(ctl) => {
                        let cur = fs.links.get(ctl).cloned();
                        ui.horizontal(|ui| {
                            ui.label("Curve");
                            egui::ComboBox::from_id_salt("fancurve").selected_text(cur.clone().unwrap_or_else(|| "None (BIOS)".into())).show_ui(ui, |ui| {
                                if ui.selectable_label(cur.is_none(), "None (BIOS)").clicked() {
                                    fs.links.remove(ctl);
                                }
                                for c in fs.curves.iter().map(|c| c.name.clone()).collect::<Vec<_>>() {
                                    if ui.selectable_label(cur.as_deref() == Some(&c), &c).clicked() {
                                        fs.links.insert(ctl.clone(), c);
                                    }
                                }
                            });
                        });
                        let msg = if !fs.control {
                            ("Fan control is off, so the BIOS runs this fan. Turn it on under Fans in the side panel's overview or in Settings.", AMBER)
                        } else if state.fan_control {
                            ("Fan Control is running, so Polychrome leaves the fans to it.", AMBER)
                        } else if state.speeds.contains_key(ctl) {
                            ("Polychrome is setting this fan from its curve.", ACCENT)
                        } else if cur.is_some() {
                            ("The curve has no temperature right now, so the BIOS runs this fan.", AMBER)
                        } else {
                            ("No curve: the BIOS runs this fan.", MUTED)
                        };
                        ui.label(RichText::new(msg.0).color(msg.1).size(12.5));
                    }
                }
                let mut list = Vec::new();
                if let Some(r) = &fan.rpm_id {
                    list.push((r.clone(), "Speed (RPM)".to_string()));
                }
                if let Some(c) = &fan.control {
                    list.push((c.clone(), "Duty (%)".to_string()));
                }
                super::charts::graph_toggles(ui, fs, &format!("f:{id}"), &list);
            }
            NodeSel::Temps(gid) => {
                let Some(g) = sensors::groups(&state.hw).into_iter().find(|g| &g.id == gid) else {
                    self.canvas.node_sel = None;
                    return;
                };
                ui.label(RichText::new(&g.name).size(18.0).strong().color(Color32::WHITE));
                for s in &g.temps {
                    ui.horizontal(|ui| {
                        let t = sensors::valid_temp(s.value).unwrap_or(0.0);
                        ui.label(RichText::new(format!("{t:.1}°C")).color(temp_color(t)).strong());
                        ui.label(&s.name);
                        if ui.small_button("New curve").on_hover_text("Make a fan curve that follows this temperature").clicked() {
                            let name = fans::unique_name(&fs.curves, &s.name);
                            fs.curves.push(fans::new_curve(name.clone(), "Linear", &s.id));
                            new_sel = Some(NodeSel::Curve(name));
                        }
                    });
                }
                if !g.fans.is_empty() {
                    ui.label(RichText::new(format!("{} fan header{}", g.fans.len(), if g.fans.len() == 1 { "" } else { "s" })).color(MUTED).size(12.5));
                }
                let list: Vec<(String, String)> = g.temps.iter().map(|s| (s.id.clone(), fs.names.get(&s.id).cloned().unwrap_or_else(|| s.name.clone()))).collect();
                super::charts::graph_toggles(ui, fs, &format!("t:{gid}"), &list);
            }
            NodeSel::Chart(cid) => {
                let owner = fs.charts.iter().find(|c| c.id == *cid).and_then(|c| c.owner.clone());
                let owner_name = owner.and_then(|o| self.canvas.owner_names.get(&o).cloned());
                if !super::charts::chart_panel(ui, fs, *cid, owner_name) {
                    new_sel = None;
                }
            }
        }
        self.canvas.node_sel = new_sel;
        if st.fans != before {
            self.settings.lock().unwrap().fans = st.fans;
            self.mark_dirty();
        }
    }

    /// Fan controls in the overview panel and the Settings tab.
    pub(crate) fn fans_controls(&mut self, ui: &mut egui::Ui) {
        let s0 = crate::prof::scope("fans: sensors::state");
        let state = sensors::state();
        drop(s0);
        let mut fs = self.settings.lock().unwrap().fans.clone();
        let before = fs.clone();
        ui.horizontal(|ui| {
            toggle(ui, &mut fs.control);
            ui.label("Let Polychrome set fan speeds from the curves");
        });
        if state.fan_control {
            ui.label(RichText::new("Fan Control is running: Polychrome only shows readings until it is closed, so the two don't fight over the fans.").color(AMBER).size(12.5));
        }
        ui.horizontal(|ui| {
            let mut show = !fs.hide_nodes;
            toggle(ui, &mut show);
            fs.hide_nodes = !show;
            ui.label("Show fans and temperatures on the device grid");
        });
        let (txt, col) = if !state.live {
            (if state.note.is_empty() { "Starting the sensor helper…".to_string() } else { state.note.clone() }, MUTED)
        } else if state.admin {
            ("Sensors: full access".to_string(), ACCENT)
        } else {
            (state.note.clone(), AMBER)
        };
        ui.horizontal_wrapped(|ui| {
            dot(ui, col);
            ui.label(RichText::new(txt).color(col).size(12.5));
        });
        use sensors::TaskState;
        if self.canvas.sens_task.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(10)) && self.canvas.sens_job.is_none() {
                        let _t = crate::prof::scope("fans: schtasks check");
                        self.canvas.sens_task = Some((Instant::now(), sensors::task_state()));
        }
        let task = self.canvas.sens_task.as_ref().map(|(_, s)| *s).unwrap_or(TaskState::Missing);
        let mut setup: Option<bool> = None;
        ui.horizontal_wrapped(|ui| {
            if self.canvas.sens_job.is_some() {
                ui.spinner();
                ui.label("Waiting for administrator permission…");
                return;
            }
            match task {
                TaskState::Ready => {
                    if ui.small_button("Remove full sensor access").clicked() {
                        setup = Some(false);
                    }
                    if !crate::pawnio::installed() && crate::pawnio::installer().is_some()
                        && ui.button("Install the PawnIO driver").on_hover_text("Motherboard fans and CPU temperatures need it. Asks for administrator permission once.").clicked()
                    {
                        setup = Some(true);
                    }
                }
                TaskState::Stale => {
                    if ui.button("Set up full sensor access again").clicked() {
                        setup = Some(true);
                    }
                }
                TaskState::Missing => {
                    if ui.button("Set up full sensor access").on_hover_text("Asks once for administrator permission (UAC) and adds a task that starts the sensor helper with administrator rights from then on. Needed for motherboard fans, CPU and drive temperatures. Also installs the PawnIO driver (included with Polychrome) if it is missing.").clicked() {
                        setup = Some(true);
                    }
                }
            }
            if ui.button("New curve").clicked() {
                let name = fans::unique_name(&fs.curves, "Curve");
                fs.curves.push(fans::new_curve(name.clone(), "Linear", ""));
                self.canvas.node_sel = Some(NodeSel::Curve(name));
            }
            // Looking for Fan Control lists every process: once every 10 s, not every frame.
            if self.canvas.fc_config.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(10)) {
                self.canvas.fc_config = Some((Instant::now(), fans::fan_control_config()));
            }
            if let Some(p) = self.canvas.fc_config.as_ref().and_then(|(_, p)| p.clone()) {
                if ui.button("Import from Fan Control").on_hover_text(p.display().to_string()).clicked() {
                    match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| fans::import_fan_control(&t)) {
                        Ok(imp) => {
                            let msg = fans::merge(&mut fs, imp);
                            self.toast(msg, true);
                        }
                        Err(e) => self.toast(format!("Could not read Fan Control's settings: {e}"), false),
                    }
                }
            }
        });
        if let Some(install) = setup {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(sensors::setup_elevated(install));
                ctx.request_repaint();
            });
            self.canvas.sens_job = Some(rx);
        }
        if let Some(rx) = &self.canvas.sens_job {
            if let Ok(r) = rx.try_recv() {
                self.canvas.sens_job = None;
                self.canvas.sens_task = None;
                match r {
                    Ok(m) => self.toast(m, true),
                    Err(e) => self.toast(e, false),
                }
            }
        }
        if fs != before {
            self.settings.lock().unwrap().fans = fs;
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wires_connect_and_unplug() {
        let mut fs = FanSettings::default();
        fs.curves.push(fans::new_curve("a".into(), "Linear", ""));
        fs.curves.push(fans::new_curve("m".into(), "Mix", ""));
        let name = |_: &str| "CPU".to_string();
        let t = Port::TempOut("/cpu/t0".into());
        assert!(connect(&mut fs, &Port::CurveIn("a".into()), &t, &name));
        assert_eq!(fs.curves[0].kind.source(), Some("/cpu/t0"));
        assert!(connect(&mut fs, &Port::CurveOut("a".into()), &Port::FanIn("/lpc/c0".into()), &name));
        assert!(connect(&mut fs, &Port::CurveOut("a".into()), &Port::FanIn("/lpc/c1".into()), &name));
        assert!(connect(&mut fs, &Port::CurveOut("a".into()), &Port::CurveIn("m".into()), &name));
        assert!(!connect(&mut fs, &Port::CurveOut("m".into()), &Port::CurveIn("m".into()), &name));
        assert!(!connect(&mut fs, &t, &Port::CurveOut("a".into()), &name));
        assert_eq!(fs.links.len(), 2);
        // Temperature straight onto a fan makes a curve.
        assert!(connect(&mut fs, &t, &Port::FanIn("/lpc/c2".into()), &name));
        assert_eq!(fs.links["/lpc/c2"], "CPU");
        assert_eq!(unplug(&mut fs, &Port::FanIn("/lpc/c0".into())), Some(Port::CurveOut("a".into())));
        assert_eq!(unplug(&mut fs, &Port::CurveIn("a".into())), Some(t));
        assert_eq!(fs.curves[0].kind.source(), None);
    }
}

// ---------------------------------------------------------------------------
// Editing curves in place (like Fan Control's curve cards)

/// Pickers and draggable points only show when the card is big enough.
const WIDGET_ZOOM: f32 = 20.0;
const T0: f32 = 20.0;
const T1: f32 = 100.0;

fn curve_body(r: Rect, zoom: f32) -> Rect {
    let pad = 0.3 * zoom;
    Rect::from_min_max(Pos2::new(r.left() + pad, r.top() + (HEAD + CTRL) * zoom), Pos2::new(r.right() - pad, r.bottom() - pad))
}

/// Screen point of (temperature, speed) in a curve graph.
fn g_at(r: Rect, t: f32, s: f32) -> Pos2 {
    Pos2::new(r.left() + (t - T0) / (T1 - T0) * r.width(), r.bottom() - s / 100.0 * r.height())
}

/// (temperature, speed) under a screen point, rounded to whole numbers.
fn g_inv(r: Rect, p: Pos2) -> (f32, f32) {
    let t = T0 + (p.x - r.left()) / r.width() * (T1 - T0);
    let s = (r.bottom() - p.y) / r.height() * 100.0;
    (t.clamp(0.0, 120.0).round(), s.clamp(0.0, 100.0).round())
}

/// The points of a curve you can drag.
fn handles(k: &CurveKind) -> Vec<(f32, f32)> {
    match k {
        CurveKind::Linear { temp_min, temp_max, speed_min, speed_max, .. } => vec![(*temp_min, *speed_min), (*temp_max, *speed_max)],
        CurveKind::Graph { points, .. } => points.iter().map(|p| (p[0], p[1])).collect(),
        _ => Vec::new(),
    }
}

fn set_handle(k: &mut CurveKind, i: usize, t: f32, s: f32) {
    match k {
        CurveKind::Linear { temp_min, temp_max, speed_min, speed_max, .. } => {
            if i == 0 {
                *temp_min = t.min(*temp_max - 1.0);
                *speed_min = s;
            } else {
                *temp_max = t.max(*temp_min + 1.0);
                *speed_max = s;
            }
        }
        CurveKind::Graph { points, .. } => {
            // Keep the points in order: a point can't pass its neighbours.
            let lo = if i > 0 { points[i - 1][0] + 1.0 } else { 0.0 };
            let hi = points.get(i + 1).map(|p| p[0] - 1.0).unwrap_or(120.0);
            if let Some(p) = points.get_mut(i) {
                *p = [t.clamp(lo, hi.max(lo)), s];
            }
        }
        _ => {}
    }
}

impl App {
    /// The "New curve" button: a curve card in the middle of the view.
    pub(super) fn new_curve_at(&mut self, w: Pos2) {
        let mut st = self.settings.lock().unwrap();
        let name = fans::unique_name(&st.fans.curves, "Curve");
        st.fans.curves.push(fans::new_curve(name.clone(), "Graph", ""));
        st.fans.nodes.insert(format!("c:{name}"), [w.x - CW / 2.0, w.y - (HEAD + CTRL + CGRAPH) / 2.0]);
        drop(st);
        self.canvas.node_sel = Some(NodeSel::Curve(name));
        self.mark_dirty();
    }

    /// Type and temperature pickers and draggable points on each curve card.
    pub(super) fn node_widgets(&mut self, ui: &mut egui::Ui, g: &Graph, v: View, rect: Rect) {
        if v.zoom < WIDGET_ZOOM {
            return;
        }
        let temps: Vec<(String, String)> = sensors::groups(&g.state.hw)
            .iter()
            .flat_map(|gr| {
                let hw = gr.name.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
                gr.temps.iter().map(move |s| (s.id.clone(), format!("{} · {hw}", s.name)))
            })
            .collect();
        let mut fs = self.settings.lock().unwrap().fans.clone();
        let before = fs.clone();
        let mut select = None;
        for n in &g.nodes {
            let NKind::Curve(c) = &n.kind else { continue };
            let r = node_rect(v, rect, n);
            if !r.intersects(rect) {
                continue;
            }
            let Some(cur) = fs.curves.iter_mut().find(|k| k.name == c.name) else { continue };
            let pad = 0.3 * v.zoom;
            let ctrl = Rect::from_min_max(
                Pos2::new(r.left() + pad, r.top() + HEAD * v.zoom),
                Pos2::new(r.right() - pad, r.top() + (HEAD + CTRL) * v.zoom),
            );
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ctrl).layout(egui::Layout::left_to_right(egui::Align::Center)));
            cu.spacing_mut().item_spacing.x = 4.0;
            cu.style_mut().spacing.interact_size.y = 18.0;
            let src = cur.kind.source().unwrap_or("").to_string();
            let label = cur.kind.label();
            egui::ComboBox::from_id_salt(("ntype", &c.name)).width(64.0).selected_text(label).show_ui(&mut cu, |ui| {
                for k in ["Linear", "Graph", "Curved", "Mix", "Fixed"] {
                    if ui.selectable_label(label == k, k).clicked() && label != k {
                        cur.kind.change_to(k);
                    }
                }
            });
            match &mut cur.kind {
                CurveKind::Fixed { speed } => {
                    cu.add(egui::Slider::new(speed, 0.0..=100.0).suffix("%").fixed_decimals(0).show_value(true));
                }
                CurveKind::Mix { func, .. } => {
                    egui::ComboBox::from_id_salt(("nmix", &c.name)).width(cu.available_width() - 10.0).selected_text(func.label()).show_ui(&mut cu, |ui| {
                        for f in MixFunc::ALL {
                            ui.selectable_value(func, f, f.label());
                        }
                    });
                }
                kind => {
                    let w = (cu.available_width() - 10.0).max(40.0);
                    let max_chars = (w / 6.5) as usize;
                    let mut txt = temps.iter().find(|(i, _)| *i == src).map(|(_, l)| l.clone()).unwrap_or_else(|| "Pick a temperature…".into());
                    if txt.chars().count() > max_chars {
                        txt = txt.chars().take(max_chars.saturating_sub(1)).collect::<String>() + "…";
                    }
                    egui::ComboBox::from_id_salt(("nsrc", &c.name)).width(w).selected_text(txt).show_ui(&mut cu, |ui| {
                        for (id, l) in &temps {
                            if ui.selectable_label(*id == src, l).clicked() {
                                kind.set_source(id);
                            }
                        }
                    });
                }
            }
            // The graph: click selects, double-click adds a point (Graph).
            let body = curve_body(r, v.zoom);
            let gr = ui.interact(body, ui.id().with(("cgraph", &c.name)), Sense::click());
            if gr.double_clicked() {
                if let (CurveKind::Graph { points, .. }, Some(p)) = (&mut cur.kind, gr.interact_pointer_pos()) {
                    let (t, s) = g_inv(body, p);
                    if !points.iter().any(|q| q[0] == t) {
                        points.push([t, s]);
                        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    }
                }
            } else if gr.clicked() {
                select = Some(c.name.clone());
            }
            let pts = handles(&cur.kind);
            let mut remove = None;
            for (i, (t, s)) in pts.iter().enumerate() {
                let pc = g_at(body, *t, *s);
                let hr = ui
                    .interact(Rect::from_center_size(pc, Vec2::splat(14.0)), ui.id().with(("cpt", &c.name, i)), Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text(format!("{t:.0}°C → {s:.0}%"));
                if hr.dragged() {
                    if let Some(p) = hr.interact_pointer_pos() {
                        let (nt, ns) = g_inv(body, p);
                        set_handle(&mut cur.kind, i, nt, ns);
                    }
                    select = Some(c.name.clone());
                }
                if hr.secondary_clicked() && pts.len() > 2 {
                    remove = Some(i);
                }
            }
            if let (Some(i), CurveKind::Graph { points, .. }) = (remove, &mut cur.kind) {
                points.remove(i);
            }
        }
        if let Some(n) = select {
            self.canvas.node_sel = Some(NodeSel::Curve(n));
            self.canvas.sel.clear();
            self.selected = None;
        }
        if fs != before {
            self.settings.lock().unwrap().fans = fs;
            self.mark_dirty();
        }
    }
}
