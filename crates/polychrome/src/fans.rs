//! Fan curves: what the user set up (saved in settings), how a curve turns
//! temperatures into a fan speed, and importing curves from Fan Control.
//!
//! The speeds go to the sensor helper (`sensors.rs`), which sets the fan
//! controls. Everything here is pure so it can be tested.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct FanSettings {
    /// Polychrome sets fan speeds. Off: fans stay under BIOS (or Fan Control).
    pub control: bool,
    pub curves: Vec<FanCurve>,
    /// Fan control id -> curve name.
    pub links: BTreeMap<String, String>,
    /// Nicknames for fans and sensors, by id.
    pub names: BTreeMap<String, String>,
    /// Node positions on the device grid (world units), by node id.
    pub nodes: BTreeMap<String, [f32; 2]>,
    /// Show the fan and sensor nodes on the device grid.
    pub hide_nodes: bool,
    /// Graphs of readings on the device grid.
    pub charts: Vec<Chart>,
    /// Layout version of the saved node positions (2: tall fan cards).
    pub layout: u32,
}

/// A graph of one or more readings (sensor ids, or "hub/..." for the HM Hub).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Chart {
    pub id: u32,
    pub series: Vec<String>,
    /// The card it belongs to: a node id ("t:...", "f:...") or "d:" plus a
    /// device key.
    pub owner: Option<String>,
    /// Hangs under its owner; otherwise a window of its own.
    pub attached: bool,
    /// Minutes of history shown.
    pub minutes: f32,
}

impl Default for Chart {
    fn default() -> Self {
        Chart { id: 0, series: Vec::new(), owner: None, attached: true, minutes: 5.0 }
    }
}

impl FanSettings {
    /// Fan cards became taller (layout 2): space saved fan positions in each
    /// column so they no longer overlap, keeping their order. True if changed.
    pub fn respace_fans(&mut self, height: f32) -> bool {
        if self.layout >= 2 {
            return false;
        }
        self.layout = 2;
        let mut cols: BTreeMap<i64, Vec<(String, [f32; 2])>> = BTreeMap::new();
        for (k, p) in self.nodes.iter().filter(|(k, _)| k.starts_with("f:")) {
            cols.entry((p[0] * 2.0).round() as i64).or_default().push((k.clone(), *p));
        }
        for col in cols.values_mut() {
            col.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
            let mut next = f32::MIN;
            for (k, p) in col.iter() {
                let y = p[1].max(next);
                self.nodes.insert(k.clone(), [p[0], y]);
                next = y + height;
            }
        }
        true
    }

    fn next_chart_id(&self) -> u32 {
        self.charts.iter().map(|c| c.id + 1).max().unwrap_or(1)
    }

    /// Whether a reading has a graph.
    pub fn charted(&self, id: &str) -> bool {
        self.charts.iter().any(|c| c.series.iter().any(|s| s == id))
    }

    /// Show or hide the graph of a reading. A new one hangs under `owner`.
    pub fn set_charted(&mut self, owner: &str, id: &str, on: bool) {
        if on {
            if !self.charted(id) {
                let cid = self.next_chart_id();
                self.charts.push(Chart { id: cid, series: vec![id.into()], owner: Some(owner.into()), ..Default::default() });
            }
        } else {
            for c in &mut self.charts {
                c.series.retain(|s| s != id);
            }
            self.drop_empty_charts();
        }
    }

    fn drop_empty_charts(&mut self) {
        let gone: Vec<u32> = self.charts.iter().filter(|c| c.series.is_empty()).map(|c| c.id).collect();
        self.charts.retain(|c| !c.series.is_empty());
        for id in gone {
            self.nodes.remove(&format!("g:{id}"));
        }
    }

    /// Move every reading of graph `from` into graph `into`.
    pub fn merge_charts(&mut self, from: u32, into: u32) -> bool {
        if from == into {
            return false;
        }
        let Some(src) = self.charts.iter().find(|c| c.id == from).map(|c| c.series.clone()) else {
            return false;
        };
        let Some(dst) = self.charts.iter_mut().find(|c| c.id == into) else {
            return false;
        };
        for s in src {
            if !dst.series.contains(&s) {
                dst.series.push(s);
            }
        }
        if let Some(c) = self.charts.iter_mut().find(|c| c.id == from) {
            c.series.clear();
        }
        self.drop_empty_charts();
        true
    }

    /// Give every reading after the first of graph `id` a graph of its own.
    pub fn split_chart(&mut self, id: u32) {
        let Some(i) = self.charts.iter().position(|c| c.id == id) else { return };
        let rest: Vec<String> = self.charts[i].series.drain(1..).collect();
        let base = self.charts[i].clone();
        for s in rest {
            let cid = self.next_chart_id();
            self.charts.push(Chart { id: cid, series: vec![s], ..base.clone() });
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FanCurve {
    pub name: String,
    pub kind: CurveKind,
    /// Degrees the temperature must move before the speed follows.
    #[serde(default = "default_hysteresis")]
    pub hysteresis: f32,
}

fn default_hysteresis() -> f32 {
    2.0
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MixFunc {
    #[default]
    Max,
    Min,
    Average,
    Sum,
}

impl MixFunc {
    pub const ALL: [MixFunc; 4] = [MixFunc::Max, MixFunc::Min, MixFunc::Average, MixFunc::Sum];
    pub fn label(self) -> &'static str {
        match self {
            MixFunc::Max => "Highest",
            MixFunc::Min => "Lowest",
            MixFunc::Average => "Average",
            MixFunc::Sum => "Sum",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type")]
pub enum CurveKind {
    /// A straight line from (temp_min, speed_min) to (temp_max, speed_max),
    /// flat outside it.
    Linear { source: String, temp_min: f32, temp_max: f32, speed_min: f32, speed_max: f32 },
    /// Points (temperature, speed %), joined by straight lines, or by a
    /// smooth curve that never overshoots them (`smooth`, shown as "Curved").
    Graph {
        source: String,
        points: Vec<[f32; 2]>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        smooth: bool,
    },
    /// Combines other curves.
    Mix { curves: Vec<String>, func: MixFunc },
    /// Always the same speed.
    Fixed { speed: f32 },
}

impl CurveKind {
    /// The temperature sensor this curve reads, if any.
    pub fn source(&self) -> Option<&str> {
        match self {
            CurveKind::Linear { source, .. } | CurveKind::Graph { source, .. } => {
                (!source.is_empty()).then_some(source.as_str())
            }
            _ => None,
        }
    }

    pub fn set_source(&mut self, id: &str) -> bool {
        match self {
            CurveKind::Linear { source, .. } | CurveKind::Graph { source, .. } => {
                *source = id.to_string();
                true
            }
            _ => false,
        }
    }

    /// Switch to another type. Graph and Curved keep their points.
    pub fn change_to(&mut self, kind: &str) {
        match self {
            CurveKind::Graph { smooth, .. } if kind == "Graph" || kind == "Curved" => *smooth = kind == "Curved",
            _ => {
                let src = self.source().unwrap_or("").to_string();
                *self = new_curve(String::new(), kind, &src).kind;
            }
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            CurveKind::Linear { .. } => "Linear",
            CurveKind::Graph { smooth: true, .. } => "Curved",
            CurveKind::Graph { .. } => "Graph",
            CurveKind::Mix { .. } => "Mix",
            CurveKind::Fixed { .. } => "Fixed",
        }
    }

    /// Speed for a temperature (not for Mix, which needs the other curves).
    pub fn at(&self, t: f32) -> f32 {
        match self {
            CurveKind::Linear { temp_min, temp_max, speed_min, speed_max, .. } => {
                if temp_max <= temp_min {
                    return if t >= *temp_max { *speed_max } else { *speed_min };
                }
                let f = ((t - temp_min) / (temp_max - temp_min)).clamp(0.0, 1.0);
                speed_min + (speed_max - speed_min) * f
            }
            CurveKind::Graph { points, smooth: false, .. } => graph_at(points, t),
            CurveKind::Graph { points, smooth: true, .. } => smooth_at(points, t),
            CurveKind::Fixed { speed } => *speed,
            CurveKind::Mix { .. } => 0.0,
        }
        .clamp(0.0, 100.0)
    }
}

fn graph_at(points: &[[f32; 2]], t: f32) -> f32 {
    let Some(first) = points.first() else { return 0.0 };
    if t <= first[0] {
        return first[1];
    }
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b[0] {
            if b[0] <= a[0] {
                return b[1];
            }
            return a[1] + (b[1] - a[1]) * (t - a[0]) / (b[0] - a[0]);
        }
    }
    points.last().unwrap()[1]
}

/// A smooth curve through the points (monotone cubic, Fritsch-Carlson): it
/// passes through every point, eases in and out of them, and never rises
/// above or dips below its neighbours, so the fan never overshoots a point.
fn smooth_at(points: &[[f32; 2]], t: f32) -> f32 {
    let n = points.len();
    if n < 3 {
        return graph_at(points, t);
    }
    if t <= points[0][0] {
        return points[0][1];
    }
    if t >= points[n - 1][0] {
        return points[n - 1][1];
    }
    // Slopes of each segment, then a tangent at each point.
    let d: Vec<f32> = points.windows(2).map(|w| {
        let dx = w[1][0] - w[0][0];
        if dx <= 0.0 { 0.0 } else { (w[1][1] - w[0][1]) / dx }
    }).collect();
    let mut m = vec![0.0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 };
    }
    for i in 0..n - 1 {
        if d[i] == 0.0 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
            let s = a * a + b * b;
            if s > 9.0 {
                let k = 3.0 / s.sqrt();
                m[i] = k * a * d[i];
                m[i + 1] = k * b * d[i];
            }
        }
    }
    let i = points.windows(2).position(|w| t <= w[1][0]).unwrap_or(n - 2);
    let ([x0, y0], [x1, y1]) = (points[i], points[i + 1]);
    let h = x1 - x0;
    if h <= 0.0 {
        return y1;
    }
    let u = (t - x0) / h;
    let (u2, u3) = (u * u, u * u * u);
    (2.0 * u3 - 3.0 * u2 + 1.0) * y0 + (u3 - 2.0 * u2 + u) * h * m[i] + (-2.0 * u3 + 3.0 * u2) * y1 + (u3 - u2) * h * m[i + 1]
}

/// A new curve with sensible defaults.
pub fn new_curve(name: String, kind: &str, source: &str) -> FanCurve {
    let kind = match kind {
        "Graph" | "Curved" => CurveKind::Graph {
            source: source.into(),
            points: vec![[30.0, 25.0], [50.0, 40.0], [65.0, 65.0], [80.0, 100.0]],
            smooth: kind == "Curved",
        },
        "Mix" => CurveKind::Mix { curves: Vec::new(), func: MixFunc::Max },
        "Fixed" => CurveKind::Fixed { speed: 50.0 },
        _ => CurveKind::Linear { source: source.into(), temp_min: 35.0, temp_max: 70.0, speed_min: 30.0, speed_max: 100.0 },
    };
    FanCurve { name, kind, hysteresis: 2.0 }
}

/// A curve name not used yet: "Curve", "Curve 2", ...
pub fn unique_name(curves: &[FanCurve], base: &str) -> String {
    let taken = |n: &str| curves.iter().any(|c| c.name == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap()
}

/// Remembers the temperature each curve last acted on, so small wobbles
/// don't move the fans (hysteresis).
#[derive(Default, Debug)]
pub struct Evaluator {
    held: BTreeMap<String, f32>,
}

impl Evaluator {
    /// Speed (0..100) for the named curve, or None when its temperature
    /// is unknown (the fan then goes back to BIOS control).
    pub fn speed(&mut self, curves: &[FanCurve], name: &str, temp: &dyn Fn(&str) -> Option<f32>) -> Option<f32> {
        self.eval(curves, name, temp, 0)
    }

    fn eval(&mut self, curves: &[FanCurve], name: &str, temp: &dyn Fn(&str) -> Option<f32>, depth: u32) -> Option<f32> {
        if depth > 8 {
            return None; // a mix that includes itself
        }
        let c = curves.iter().find(|c| c.name == name)?;
        match &c.kind {
            CurveKind::Mix { curves: parts, func } => {
                let v: Vec<f32> = parts
                    .iter()
                    .filter_map(|p| self.eval(curves, p, temp, depth + 1))
                    .collect();
                if v.is_empty() {
                    return None;
                }
                Some(
                    match func {
                        MixFunc::Max => v.iter().cloned().fold(f32::MIN, f32::max),
                        MixFunc::Min => v.iter().cloned().fold(f32::MAX, f32::min),
                        MixFunc::Average => v.iter().sum::<f32>() / v.len() as f32,
                        MixFunc::Sum => v.iter().sum(),
                    }
                    .clamp(0.0, 100.0),
                )
            }
            CurveKind::Fixed { speed } => Some(speed.clamp(0.0, 100.0)),
            k => {
                let t = temp(k.source()?)?;
                let held = self.held.entry(c.name.clone()).or_insert(t);
                if (t - *held).abs() >= c.hysteresis.max(0.0) {
                    *held = t;
                }
                Some(k.at(*held))
            }
        }
    }
}

/// Rename a curve everywhere it is used.
pub fn rename_curve(fs: &mut FanSettings, old: &str, new: &str) {
    for c in &mut fs.curves {
        if c.name == old {
            c.name = new.to_string();
        }
        if let CurveKind::Mix { curves, .. } = &mut c.kind {
            for p in curves.iter_mut().filter(|p| *p == old) {
                *p = new.to_string();
            }
        }
    }
    for v in fs.links.values_mut().filter(|v| *v == old) {
        *v = new.to_string();
    }
    if let Some(p) = fs.nodes.remove(&format!("c:{old}")) {
        fs.nodes.insert(format!("c:{new}"), p);
    }
}

/// Delete a curve and every link to it.
pub fn delete_curve(fs: &mut FanSettings, name: &str) {
    fs.curves.retain(|c| c.name != name);
    for c in &mut fs.curves {
        if let CurveKind::Mix { curves, .. } = &mut c.kind {
            curves.retain(|p| p != name);
        }
    }
    fs.links.retain(|_, v| v != name);
    fs.nodes.remove(&format!("c:{name}"));
}

// ---------------------------------------------------------------------------
// Fan Control import

/// Fan Control's own configuration, if it is installed (scoop or portable
/// folder next to its exe, or Documents).
pub fn fan_control_config() -> Option<std::path::PathBuf> {
    let mut cands = Vec::new();
    if let Some(h) = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from) {
        cands.push(h.join(r"scoop\persist\fancontrol\Configurations\userConfig.json"));
        cands.push(h.join(r"Documents\FanControl\Configurations\userConfig.json"));
    }
    for v in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(p) = std::env::var_os(v) {
            cands.push(std::path::PathBuf::from(p).join(r"FanControl\Configurations\userConfig.json"));
        }
    }
    // A running copy tells us where it lives.
    for exe in crate::procs::process_paths("fancontrol.exe") {
        if let Some(d) = exe.parent() {
            cands.insert(0, d.join(r"Configurations\userConfig.json"));
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

/// Fan Control names NVIDIA controls through its own NvAPI plugin
/// ("NVApiWrapper/0-GA104-A/control/0"); LibreHardwareMonitor counts the same
/// fans from 1 ("/gpu-nvidia/0/control/1").
pub fn map_id(id: &str) -> String {
    if let Some(rest) = id.strip_prefix("NVApiWrapper/") {
        let mut parts = rest.split('/');
        let gpu = parts.next().unwrap_or("0");
        let idx = gpu.split('-').next().unwrap_or("0");
        let kind = parts.next().unwrap_or("");
        if let Some(n) = parts.next().and_then(|n| n.parse::<u32>().ok()) {
            let kind = if kind == "temperature" { "temperature" } else { kind };
            let n = if kind == "temperature" { n } else { n + 1 };
            return format!("/gpu-nvidia/{idx}/{kind}/{n}");
        }
    }
    id.to_string()
}

/// Rewrite an id written by another LibreHardwareMonitor version to the form
/// the helper reports: older versions name a Super I/O chip `/lpc/nct6798d`,
/// newer ones `/lpc/nct6798d/0`. `hw` are the hardware ids the helper reports.
/// Works on bare ids and on prefixed node ids such as `f:/lpc/...`.
pub fn canon_id(id: &str, hw: &[String]) -> Option<String> {
    let (prefix, bare) = match id.find(":/") {
        Some(i) => id.split_at(i + 1),
        None => ("", id),
    };
    for h in hw {
        let Some((alias, last)) = h.rsplit_once('/') else { continue };
        if alias.is_empty() || last.parse::<u32>().is_err() || hw.iter().any(|o| o == alias) {
            continue;
        }
        if bare.starts_with(&format!("{h}/")) || bare == h {
            return None;
        }
        if let Some(rest) = bare.strip_prefix(&format!("{alias}/")) {
            // "/gpu-nvidia/1/..." is a different card, not "/gpu-nvidia/0/1/...".
            if rest.split('/').next().is_some_and(|s| s.parse::<u32>().is_err()) {
                return Some(format!("{prefix}{h}/{rest}"));
            }
        }
    }
    None
}

impl FanSettings {
    /// Bring ids from Fan Control (or an older helper) in line with the ids the
    /// helper reports. Returns whether anything changed.
    pub fn fix_ids(&mut self, hw: &[String]) -> bool {
        let mut changed = false;
        let mut fix = |id: &str| -> Option<String> {
            let c = canon_id(id, hw);
            changed |= c.is_some();
            c
        };
        fn rekey<V>(m: &mut BTreeMap<String, V>, fix: &mut impl FnMut(&str) -> Option<String>) {
            let old = std::mem::take(m);
            for (k, v) in old {
                let k = fix(&k).unwrap_or(k);
                m.entry(k).or_insert(v);
            }
        }
        rekey(&mut self.links, &mut fix);
        rekey(&mut self.names, &mut fix);
        rekey(&mut self.nodes, &mut fix);
        for c in &mut self.charts {
            for s in &mut c.series {
                if let Some(n) = fix(s) {
                    *s = n;
                }
            }
            if let Some(o) = c.owner.as_mut() {
                if let Some((p, rest)) = o.split_once(':').filter(|(p, _)| *p == "f" || *p == "t") {
                    if let Some(n) = fix(rest) {
                        *o = format!("{p}:{n}");
                    }
                }
            }
        }
        for c in &mut self.curves {
            if let Some(s) = c.kind.source().and_then(|s| fix(s)) {
                c.kind.set_source(&s);
            }
        }
        changed
    }
}

pub struct Imported {
    pub curves: Vec<FanCurve>,
    pub links: BTreeMap<String, String>,
    pub names: BTreeMap<String, String>,
}

/// Read Fan Control's userConfig.json.
pub fn import_fan_control(text: &str) -> Result<Imported, String> {
    use serde_json::Value;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let fc = v.get("FanControl").or_else(|| v.get("Main")).ok_or("not a Fan Control configuration")?;
    let num = |o: &Value, k: &str| o.get(k).and_then(Value::as_f64).map(|f| f as f32);
    let src = |o: &Value| {
        o.get("SelectedTempSource")
            .and_then(|s| s.get("Identifier"))
            .and_then(Value::as_str)
            .map(map_id)
            .unwrap_or_default()
    };
    let mut curves = Vec::new();
    for c in fc.get("FanCurves").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = c.get("Name").and_then(Value::as_str) else { continue };
        let hyst = c
            .get("HysteresisConfig")
            .and_then(|h| num(h, "HysteresisValueUp"))
            .unwrap_or(2.0);
        let kind = if let Some(parts) = c.get("SelectedFanCurves").and_then(Value::as_array) {
            let func = match c.get("SelectedMixFunction").and_then(Value::as_u64) {
                Some(1) => MixFunc::Min,
                Some(2) => MixFunc::Average,
                Some(3) => MixFunc::Sum,
                _ => MixFunc::Max,
            };
            CurveKind::Mix {
                curves: parts
                    .iter()
                    .filter_map(|p| p.get("Name").and_then(Value::as_str).map(str::to_string))
                    .collect(),
                func,
            }
        } else if let Some(pts) = c.get("Points").and_then(Value::as_array) {
            let mut points: Vec<[f32; 2]> = pts
                .iter()
                .filter_map(|p| match p {
                    Value::String(s) => {
                        let mut it = s.split(',').map(|x| x.trim().parse::<f32>());
                        Some([it.next()?.ok()?, it.next()?.ok()?])
                    }
                    Value::Array(a) => Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32]),
                    Value::Object(_) => Some([num(p, "X")?, num(p, "Y")?]),
                    _ => None,
                })
                .collect();
            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
            CurveKind::Graph { source: src(c), points, smooth: false }
        } else if let (Some(a), Some(b)) = (num(c, "MinimumTemperature"), num(c, "MaximumTemperature")) {
            CurveKind::Linear {
                source: src(c),
                temp_min: a,
                temp_max: b,
                speed_min: num(c, "MinimumFanSpeed").unwrap_or(0.0),
                speed_max: num(c, "MaximumFanSpeed").unwrap_or(100.0),
            }
        } else if let (Some(a), Some(b)) = (num(c, "IdleTemperature"), num(c, "LoadTemperature")) {
            // Fan Control's trigger curve: idle speed until the load temperature.
            let (lo, hi) = (num(c, "IdleFanSpeed").unwrap_or(30.0), num(c, "LoadFanSpeed").unwrap_or(100.0));
            CurveKind::Graph { source: src(c), points: vec![[a, lo], [b, lo], [b + 0.1, hi]], smooth: false }
        } else if let Some(s) = num(c, "Speed").or_else(|| num(c, "FlatSpeed")) {
            CurveKind::Fixed { speed: s }
        } else {
            continue;
        };
        curves.push(FanCurve { name: name.to_string(), kind, hysteresis: hyst });
    }
    let mut links = BTreeMap::new();
    let mut names = BTreeMap::new();
    for c in fc.get("Controls").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = c.get("Identifier").and_then(Value::as_str).map(map_id) else { continue };
        if let Some(n) = c.get("NickName").and_then(Value::as_str) {
            names.insert(id.clone(), n.to_string());
        }
        let enabled = c.get("Enable").and_then(Value::as_bool).unwrap_or(false);
        let manual = c.get("ManualControl").and_then(Value::as_bool).unwrap_or(false);
        let curve = c.get("SelectedFanCurve").and_then(|s| s.get("Name")).and_then(Value::as_str);
        // USB pumps and fan hubs stay out: Polychrome never sends them commands.
        if id.starts_with("/usbhid/") {
            continue;
        }
        if let (true, false, Some(curve)) = (enabled, manual, curve) {
            if curves.iter().any(|k| k.name == curve) {
                links.insert(id, curve.to_string());
            }
        }
    }
    for s in fc
        .get("FanSensors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(fc.get("TemperatureSensors").and_then(Value::as_array).into_iter().flatten())
    {
        if let (Some(id), Some(n)) = (s.get("Identifier").and_then(Value::as_str), s.get("NickName").and_then(Value::as_str)) {
            names.entry(map_id(id)).or_insert_with(|| n.to_string());
        }
    }
    Ok(Imported { curves, links, names })
}

/// Merge imported curves into the settings. Curves with the same name are
/// replaced; existing links stay unless the import links the same fan.
pub fn merge(fs: &mut FanSettings, imp: Imported) -> String {
    let n = imp.curves.len();
    let l = imp.links.len();
    for c in imp.curves {
        if let Some(old) = fs.curves.iter_mut().find(|o| o.name == c.name) {
            *old = c;
        } else {
            fs.curves.push(c);
        }
    }
    fs.links.extend(imp.links);
    for (k, v) in imp.names {
        fs.names.entry(k).or_insert(v);
    }
    format!("Imported {n} curve{} and {l} fan link{} from Fan Control.", if n == 1 { "" } else { "s" }, if l == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_follow_the_helpers_naming() {
        let hw: Vec<String> = ["/lpc/nct6798d/0", "/gpu-nvidia/0", "/intelcpu/0", "/memory/dimm/0", "/memory/dimm/1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(canon_id("/lpc/nct6798d/control/4", &hw).as_deref(), Some("/lpc/nct6798d/0/control/4"));
        assert_eq!(canon_id("f:/lpc/nct6798d/fan/2", &hw).as_deref(), Some("f:/lpc/nct6798d/0/fan/2"));
        assert_eq!(canon_id("/lpc/nct6798d/0/control/4", &hw), None);
        assert_eq!(canon_id("/gpu-nvidia/0/control/1", &hw), None);
        assert_eq!(canon_id("/gpu-nvidia/1/control/1", &hw), None);
        assert_eq!(canon_id("/intelcpu/0/temperature/0", &hw), None);
        assert_eq!(canon_id("c:Linear CASE", &hw), None);

        let mut fs = FanSettings::default();
        fs.links.insert("/lpc/nct6798d/control/4".into(), "CPU".into());
        fs.names.insert("/lpc/nct6798d/fan/4".into(), "CPU fan".into());
        fs.curves.push(lin("CPU", "/lpc/nct6798d/temperature/1", 30.0, 80.0, 20.0, 100.0));
        assert!(fs.fix_ids(&hw));
        assert_eq!(fs.links.get("/lpc/nct6798d/0/control/4").map(String::as_str), Some("CPU"));
        assert_eq!(fs.names.get("/lpc/nct6798d/0/fan/4").map(String::as_str), Some("CPU fan"));
        assert_eq!(fs.curves[0].kind.source(), Some("/lpc/nct6798d/0/temperature/1"));
        assert!(!fs.fix_ids(&hw));
    }

    fn lin(name: &str, src: &str, a: f32, b: f32, lo: f32, hi: f32) -> FanCurve {
        FanCurve {
            name: name.into(),
            kind: CurveKind::Linear { source: src.into(), temp_min: a, temp_max: b, speed_min: lo, speed_max: hi },
            hysteresis: 2.0,
        }
    }

    #[test]
    fn linear_and_graph_curves() {
        let l = lin("a", "t", 35.0, 70.0, 5.0, 100.0).kind;
        assert_eq!(l.at(20.0), 5.0);
        assert_eq!(l.at(90.0), 100.0);
        assert!((l.at(52.5) - 52.5).abs() < 0.01);
        let g = CurveKind::Graph { source: "t".into(), points: vec![[30.0, 20.0], [50.0, 40.0], [70.0, 100.0]], smooth: false };
        assert_eq!(g.at(10.0), 20.0);
        assert_eq!(g.at(40.0), 30.0);
        assert_eq!(g.at(60.0), 70.0);
        assert_eq!(g.at(99.0), 100.0);

        // Curved: through every point, between its neighbours, no overshoot.
        let pts = vec![[30.0, 20.0], [50.0, 40.0], [60.0, 40.0], [70.0, 100.0]];
        let c = CurveKind::Graph { source: "t".into(), points: pts.clone(), smooth: true };
        for p in &pts {
            assert!((c.at(p[0]) - p[1]).abs() < 0.01);
        }
        let mut last = 0.0;
        for k in 0..=200 {
            let s = c.at(20.0 + k as f32 * 0.3);
            assert!(s + 1e-3 >= last, "rises only");
            last = s;
        }
        assert!((c.at(55.0) - 40.0).abs() < 0.01, "flat stretch stays flat");
        let mid = c.at(40.0);
        assert!(mid > 20.0 && mid < 40.0 && (mid - 30.0).abs() > 0.1, "bends, unlike the straight line");
        assert_eq!(c.at(10.0), 20.0);
        assert_eq!(c.at(90.0), 100.0);
    }

    #[test]
    fn mix_hysteresis_and_missing_sensors() {
        let curves = vec![
            lin("ssd", "/nvme/0/temperature/0", 35.0, 70.0, 40.0, 80.0),
            lin("case", "/lpc/t1", 35.0, 70.0, 0.0, 100.0),
            FanCurve { name: "mix".into(), kind: CurveKind::Mix { curves: vec!["ssd".into(), "case".into(), "mix".into()], func: MixFunc::Max }, hysteresis: 0.0 },
        ];
        let mut ev = Evaluator::default();
        let t = |id: &str| match id {
            "/nvme/0/temperature/0" => Some(35.0),
            "/lpc/t1" => Some(70.0),
            _ => None,
        };
        assert_eq!(ev.speed(&curves, "mix", &t), Some(100.0));
        // Under the hysteresis the held temperature doesn't move.
        let t2 = |id: &str| if id == "/lpc/t1" { Some(69.0) } else { None };
        assert_eq!(ev.speed(&curves, "case", &t2), Some(100.0));
        let t3 = |id: &str| if id == "/lpc/t1" { Some(52.5) } else { None };
        assert!((ev.speed(&curves, "case", &t3).unwrap() - 50.0).abs() < 0.01);
        // No temperature at all: no speed, the fan goes back to BIOS.
        assert_eq!(ev.speed(&curves, "ssd", &|_| None), None);
        assert_eq!(ev.speed(&curves, "nope", &t), None);
    }

    #[test]
    fn imports_fan_control_config() {
        let text = r#"{"FanControl":{"Controls":[
          {"Identifier":"NVApiWrapper/0-GA104-A/control/0","Enable":false,"NickName":"GPU 1","SelectedFanCurve":null},
          {"Identifier":"/usbhid/1E71/170E/X/control/0","Enable":true,"NickName":"Pump","SelectedFanCurve":{"Name":"Linear CASE"}},
          {"Identifier":"/lpc/nct6798d/control/0","Enable":true,"ManualControl":false,"NickName":"Front","SelectedFanCurve":{"Name":"Linear CASE"}},
          {"Identifier":"/lpc/nct6798d/control/5","Enable":false,"SelectedFanCurve":{"Name":"Mix"}}],
          "FanCurves":[
          {"Name":"Linear CASE","MinimumTemperature":35,"MaximumTemperature":70,"MinimumFanSpeed":5,"MaximumFanSpeed":100,
           "HysteresisConfig":{"HysteresisValueUp":3},"SelectedTempSource":{"Identifier":"/lpc/nct6798d/temperature/1"}},
          {"Name":"Mix","SelectedFanCurves":[{"Name":"Linear CASE"}],"SelectedMixFunction":2},
          {"Name":"G","Points":["30,20","60,80"],"SelectedTempSource":{"Identifier":"NVApiWrapper/0-GA104-A/temperature/0"}}],
          "FanSensors":[{"Identifier":"/lpc/nct6798d/fan/0","NickName":"Front fan"}]}}"#;
        let imp = import_fan_control(text).unwrap();
        assert_eq!(imp.curves.len(), 3);
        assert_eq!(imp.curves[0].hysteresis, 3.0);
        assert_eq!(imp.curves[1].kind, CurveKind::Mix { curves: vec!["Linear CASE".into()], func: MixFunc::Average });
        assert_eq!(imp.curves[2].kind.source(), Some("/gpu-nvidia/0/temperature/0"));
        assert_eq!(imp.links.len(), 1);
        assert_eq!(imp.links["/lpc/nct6798d/control/0"], "Linear CASE");
        assert_eq!(imp.names["/gpu-nvidia/0/control/1"], "GPU 1");
        assert_eq!(imp.names["/lpc/nct6798d/fan/0"], "Front fan");
        let mut fs = FanSettings::default();
        merge(&mut fs, imp);
        rename_curve(&mut fs, "Linear CASE", "Case");
        assert_eq!(fs.links["/lpc/nct6798d/control/0"], "Case");
        delete_curve(&mut fs, "Case");
        assert!(fs.links.is_empty());
        assert_eq!(fs.curves[0].kind, CurveKind::Mix { curves: vec![], func: MixFunc::Average });
    }

    #[test]
    fn reads_the_installed_fan_control_config() {
        // Only on machines with Fan Control; checks the real file parses.
        if let Some(p) = fan_control_config() {
            let t = std::fs::read_to_string(&p).unwrap();
            import_fan_control(&t).unwrap();
        }
    }

    #[test]
    fn graphs_toggle_merge_and_split() {
        let mut fs = FanSettings::default();
        fs.set_charted("t:/intelcpu/0", "/intelcpu/0/temperature/0", true);
        fs.set_charted("f:/lpc/x/control/1", "/lpc/x/fan/1", true);
        fs.set_charted("t:/intelcpu/0", "/intelcpu/0/temperature/0", true);
        assert_eq!(fs.charts.len(), 2);
        let (a, b) = (fs.charts[0].id, fs.charts[1].id);
        assert_ne!(a, b);
        fs.nodes.insert(format!("g:{b}"), [1.0, 2.0]);
        assert!(fs.merge_charts(b, a));
        assert_eq!(fs.charts.len(), 1);
        assert_eq!(fs.charts[0].series.len(), 2);
        assert!(!fs.nodes.contains_key(&format!("g:{b}")));
        fs.split_chart(a);
        assert_eq!(fs.charts.len(), 2);
        assert_eq!(fs.charts[1].owner.as_deref(), Some("t:/intelcpu/0"));
        fs.set_charted("", "/lpc/x/fan/1", false);
        assert_eq!(fs.charts.len(), 1);
        assert!(fs.charted("/intelcpu/0/temperature/0"));
    }

    #[test]
    fn tall_fan_cards_are_spaced_once() {
        let mut fs = FanSettings::default();
        fs.nodes.insert("f:a".into(), [10.0, 0.0]);
        fs.nodes.insert("f:b".into(), [10.0, 3.3]);
        fs.nodes.insert("f:c".into(), [30.0, 3.3]);
        fs.nodes.insert("c:x".into(), [10.0, 4.0]);
        assert!(fs.respace_fans(9.2));
        assert_eq!(fs.nodes["f:b"], [10.0, 9.2]);
        assert_eq!(fs.nodes["f:c"], [30.0, 3.3]);
        assert_eq!(fs.nodes["c:x"], [10.0, 4.0]);
        assert!(!fs.respace_fans(9.2));
    }
}
