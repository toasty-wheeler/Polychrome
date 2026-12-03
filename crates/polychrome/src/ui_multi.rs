//! Editing several selected windows at once.
//!
//! Each frame on the Devices tab takes a snapshot of the selected devices and
//! fan settings, lets the canvas and panel run, and then looks at what changed.
//! When exactly one selected device (or curve, or fan) changed, the same
//! change goes to the other selected ones of that kind. Only the settings that
//! changed are copied, so a colour change keeps each device's own speed.

use super::*;
use crate::fans::FanSettings;
use crate::settings::DeviceSettings;
use serde_json::Value;
use std::collections::BTreeMap;

/// Device settings that stay per device: layout, zones, painted LEDs and
/// header setup. Everything else (on/off, games, the effect, brightness, the
/// built-in mode) follows the selection.
const DEVICE_OWN: [&str; 7] = ["zones", "custom", "zone_leds", "headers", "place", "led_pos", "strip"];

pub struct Before {
    devices: BTreeMap<String, DeviceSettings>,
    fans: FanSettings,
}

/// Apply the difference between `before` and `after` to `target`. Objects are
/// merged key by key; a tagged object whose "type" changed is replaced whole.
pub fn merge(before: &Value, after: &Value, target: &mut Value) {
    if before == after {
        return;
    }
    match (before, after, &mut *target) {
        (Value::Object(b), Value::Object(a), Value::Object(t)) if b.get("type") == a.get("type") && t.get("type") == b.get("type") => {
            for (k, av) in a {
                match (b.get(k), t.get_mut(k)) {
                    (Some(bv), _) if bv == av => {}
                    (Some(bv), Some(tv)) => merge(bv, av, tv),
                    _ => {
                        t.insert(k.clone(), av.clone());
                    }
                }
            }
        }
        _ => *target = after.clone(),
    }
}

/// The settings of a device that follow the selection.
fn shared(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| !DEVICE_OWN.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()),
        _ => Value::Null,
    }
}

/// Copy the shared settings that changed from `before` to `after` onto `target`.
pub fn spread_device(before: &DeviceSettings, after: &DeviceSettings, target: &mut DeviceSettings) {
    let (Ok(b), Ok(a), Ok(mut full)) = (serde_json::to_value(before), serde_json::to_value(after), serde_json::to_value(&*target)) else {
        return;
    };
    let (b, a) = (shared(&b), shared(&a));
    let mut t = shared(&full);
    merge(&b, &a, &mut t);
    if let (Value::Object(t), Value::Object(f)) = (t, &mut full) {
        for (k, v) in t {
            f.insert(k, v);
        }
    }
    if let Ok(s) = serde_json::from_value(full) {
        *target = s;
    }
}

/// Copy a curve's changed settings (not its name) onto `target`.
pub fn spread_curve(before: &crate::fans::FanCurve, after: &crate::fans::FanCurve, target: &mut crate::fans::FanCurve) {
    let (Ok(b), Ok(a), Ok(mut t)) = (serde_json::to_value(before), serde_json::to_value(after), serde_json::to_value(&*target)) else {
        return;
    };
    let strip = |mut v: Value| {
        if let Value::Object(o) = &mut v {
            o.remove("name");
        }
        v
    };
    let name = t.get("name").cloned();
    let mut body = strip(t.clone());
    merge(&strip(b), &strip(a), &mut body);
    t = body;
    if let (Value::Object(o), Some(n)) = (&mut t, name) {
        o.insert("name".into(), n);
    }
    if let Ok(c) = serde_json::from_value(t) {
        *target = c;
    }
}

impl App {
    pub(super) fn selection_snapshot(&self) -> Before {
        let st = self.settings.lock().unwrap();
        Before {
            devices: self.canvas.sel.iter().map(|k| (k.clone(), st.device_or_default(k))).collect(),
            fans: st.fans.clone(),
        }
    }

    pub(super) fn spread_edits(&mut self, before: Before) {
        let mut st = self.settings.lock().unwrap();
        let mut changed = false;

        // Devices.
        if self.canvas.sel.len() > 1 {
            let edited: Vec<&String> = self
                .canvas
                .sel
                .iter()
                .filter(|k| before.devices.get(*k).is_some_and(|b| shared_differs(b, &st.device_or_default(k))))
                .collect();
            if let [src] = edited[..] {
                let (b, a) = (before.devices[src].clone(), st.device_or_default(src));
                for k in self.canvas.sel.iter().filter(|k| *k != src) {
                    spread_device(&b, &a, st.device(k));
                }
                changed = true;
            }
        }

        // Curves, by position (a rename keeps it).
        let curve_idx: Vec<usize> = before
            .fans
            .curves
            .iter()
            .enumerate()
            .filter(|(_, c)| self.canvas.nodes_sel.contains(&format!("c:{}", c.name)))
            .map(|(i, _)| i)
            .collect();
        if curve_idx.len() > 1 && st.fans.curves.len() == before.fans.curves.len() {
            let edited: Vec<usize> = curve_idx
                .iter()
                .copied()
                .filter(|&i| {
                    let (b, a) = (&before.fans.curves[i], &st.fans.curves[i]);
                    b.kind != a.kind || b.hysteresis != a.hysteresis
                })
                .collect();
            if let [src] = edited[..] {
                let (b, a) = (before.fans.curves[src].clone(), st.fans.curves[src].clone());
                for &i in curve_idx.iter().filter(|&&i| i != src) {
                    spread_curve(&b, &a, &mut st.fans.curves[i]);
                }
                changed = true;
            }
        }

        // Fans: which curve drives them.
        let controls: Vec<&String> = self
            .canvas
            .fan_controls
            .iter()
            .filter(|(id, _)| self.canvas.nodes_sel.contains(id))
            .map(|(_, c)| c)
            .collect();
        if controls.len() > 1 {
            let edited: Vec<&&String> = controls.iter().filter(|c| before.fans.links.get(**c) != st.fans.links.get(**c)).collect();
            if let [src] = edited[..] {
                let src: &String = src;
                let link = st.fans.links.get(src).cloned();
                for c in controls.iter().filter(|c| **c != src) {
                    match &link {
                        Some(l) => st.fans.links.insert((*c).clone(), l.clone()),
                        None => st.fans.links.remove(*c),
                    };
                }
                changed = true;
            }
        }
        drop(st);
        if changed {
            self.mark_dirty();
        }
    }

    /// A line at the top of the panel when several windows are selected.
    pub(super) fn multi_note(&self, ui: &mut egui::Ui) {
        let n_dev = self.canvas.sel.len();
        let count = |p: &str| self.canvas.nodes_sel.iter().filter(|id| id.starts_with(p)).count();
        let (n_curve, n_fan, n_temp) = (count("c:"), count("f:"), count("t:"));
        if n_dev + n_curve + n_fan + n_temp < 2 {
            return;
        }
        let mut parts = Vec::new();
        for (n, one, many) in [(n_dev, "device", "devices"), (n_curve, "curve", "curves"), (n_fan, "fan", "fans"), (n_temp, "temperature card", "temperature cards")] {
            if n > 0 {
                parts.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        }
        let shared = n_dev > 1 || n_curve > 1 || n_fan > 1;
        let text = if shared {
            format!("{} selected · changes here apply to every selected window of the same kind", parts.join(", "))
        } else {
            format!("{} selected · drag any of them to move them together", parts.join(", "))
        };
        ui.label(RichText::new(text).size(12.0).color(ACCENT));
        ui.add_space(4.0);
    }
}

fn shared_differs(a: &DeviceSettings, b: &DeviceSettings) -> bool {
    let p = |s: &DeviceSettings| serde_json::to_value(s).map(|v| shared(&v)).ok();
    p(a) != p(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::EffectKind;

    #[test]
    fn only_the_changed_setting_spreads() {
        let mut a = DeviceSettings::default();
        a.fx.speed = 1.0;
        a.fx.color = [255, 0, 0];
        let mut a2 = a.clone();
        a2.fx.color = [0, 0, 255];
        let mut other = DeviceSettings::default();
        other.fx.speed = 3.0;
        other.place = Some(crate::layout::Placement { x: 5.0, y: 6.0, rot: 0 });
        spread_device(&a, &a2, &mut other);
        assert_eq!(other.fx.color, [0, 0, 255]);
        assert_eq!(other.fx.speed, 3.0);
        assert_eq!(other.place.map(|p| p.x), Some(5.0));

        let mut a = a;
        a.fx.effect = EffectKind::Spectrum;
        let mut e = a.clone();
        e.fx.effect = EffectKind::Static;
        let mut other2 = DeviceSettings::default();
        other2.fx.effect = EffectKind::Fire;
        spread_device(&a, &e, &mut other2);
        assert_eq!(other2.fx.effect, EffectKind::Static);
    }

    #[test]
    fn curve_edits_keep_each_name_and_source() {
        use crate::fans::{CurveKind, FanCurve};
        let lin = |name: &str, src: &str| FanCurve {
            name: name.into(),
            kind: CurveKind::Linear { source: src.into(), temp_min: 30.0, temp_max: 70.0, speed_min: 20.0, speed_max: 100.0 },
            hysteresis: 2.0,
        };
        let b = lin("CPU", "/cpu");
        let mut a = b.clone();
        if let CurveKind::Linear { temp_max, .. } = &mut a.kind {
            *temp_max = 80.0;
        }
        let mut t = lin("Case", "/case");
        spread_curve(&b, &a, &mut t);
        assert_eq!(t.name, "Case");
        assert_eq!(t.kind.source(), Some("/case"));
        assert!(matches!(t.kind, CurveKind::Linear { temp_max, .. } if temp_max == 80.0));
    }
}
