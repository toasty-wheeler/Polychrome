//! A rolling history of every reading (temperatures, fan speeds, the HM Hub's
//! power) so the device grid can draw graphs of them. One sample per second
//! per reading, the last 15 minutes.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

pub const KEEP_SECS: f32 = 15.0 * 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Celsius,
    Rpm,
    Percent,
    Volts,
    Amps,
    Watts,
}

impl Unit {
    pub fn suffix(self) -> &'static str {
        match self {
            Unit::Celsius => "°C",
            Unit::Rpm => " RPM",
            Unit::Percent => "%",
            Unit::Volts => " V",
            Unit::Amps => " A",
            Unit::Watts => " W",
        }
    }
    pub fn format(self, v: f32) -> String {
        match self {
            Unit::Volts => format!("{v:.2}{}", self.suffix()),
            Unit::Amps => format!("{v:.2}{}", self.suffix()),
            Unit::Watts | Unit::Celsius => format!("{v:.1}{}", self.suffix()),
            Unit::Rpm | Unit::Percent => format!("{v:.0}{}", self.suffix()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Series {
    pub name: String,
    pub unit: Unit,
    /// (seconds since start, value), oldest first.
    pub points: VecDeque<(f32, f32)>,
}

impl Series {
    pub fn last(&self) -> Option<f32> {
        self.points.back().map(|p| p.1)
    }
}

struct Store {
    t0: Instant,
    series: BTreeMap<String, Series>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut g = STORE.lock().unwrap();
    f(g.get_or_insert_with(|| Store { t0: Instant::now(), series: BTreeMap::new() }))
}

/// Seconds on the readings clock.
pub fn now() -> f32 {
    with(|s| s.t0.elapsed().as_secs_f32())
}

/// Add a reading. A second reading within the same second replaces the first.
pub fn record(id: &str, name: &str, unit: Unit, v: f32) {
    if !v.is_finite() {
        return;
    }
    with(|s| {
        let t = s.t0.elapsed().as_secs_f32();
        let e = s.series.entry(id.to_string()).or_insert_with(|| Series { name: name.into(), unit, points: VecDeque::new() });
        e.name = name.into();
        e.unit = unit;
        if e.points.back().is_some_and(|(lt, _)| lt.floor() == t.floor()) {
            e.points.pop_back();
        }
        e.points.push_back((t, v));
        while e.points.front().is_some_and(|(ft, _)| t - ft > KEEP_SECS) {
            e.points.pop_front();
        }
    });
}

/// Fill in made-up history for a reading (demo mode): (seconds ago, value), oldest first.
pub fn backfill(id: &str, name: &str, unit: Unit, past: Vec<(f32, f32)>) {
    with(|s| {
        let now = s.t0.elapsed().as_secs_f32();
        if s.series.get(id).is_some_and(|e| e.points.len() > 2) {
            return;
        }
        let points = past.into_iter().map(|(ago, v)| (now - ago, v)).collect();
        s.series.insert(id.into(), Series { name: name.into(), unit, points });
    });
}

/// The histories of `ids` (missing ones are skipped).
pub fn get(ids: &[String]) -> Vec<(String, Series)> {
    with(|s| ids.iter().filter_map(|id| s.series.get(id).map(|e| (id.clone(), e.clone()))).collect())
}

/// Every reading with its name, unit and latest value.
pub fn list() -> Vec<(String, String, Unit, Option<f32>)> {
    with(|s| s.series.iter().map(|(id, e)| (id.clone(), e.name.clone(), e.unit, e.last())).collect())
}

/// Record every sensor of a helper snapshot.
pub fn record_hw(hw: &[crate::sensors::Hw]) {
    use crate::sensors::Kind;
    for h in hw {
        for s in &h.sensors {
            let Some(v) = s.value else { continue };
            let name = format!("{} · {}", h.name, s.name);
            match s.kind {
                Kind::Temp if crate::sensors::valid_temp(Some(v)).is_some() => record(&s.id, &name, Unit::Celsius, v),
                Kind::Fan => record(&s.id, &name, Unit::Rpm, v),
                Kind::Control => record(&s.id, &name, Unit::Percent, v),
                // Only the headline numbers (not every core), so pickers stay short.
                Kind::Load if headline(&s.name, &["cpu total", "gpu core"]) => record(&s.id, &name, Unit::Percent, v),
                Kind::Power if headline(&s.name, &["package", "gpu power"]) => record(&s.id, &name, Unit::Watts, v),
                _ => {}
            }
        }
    }
}

fn headline(name: &str, wanted: &[&str]) -> bool {
    let n = name.to_lowercase();
    wanted.iter().any(|w| n.contains(w))
}

/// Ids of the HM Hub's readings.
pub const HUB: [(&str, &str, Unit); 5] = [
    ("hub/volts", "HM Hub · Bus voltage", Unit::Volts),
    ("hub/amps", "HM Hub · Total current", Unit::Amps),
    ("hub/watts", "HM Hub · Power", Unit::Watts),
    ("hub/upper", "HM Hub · Upper USB-C", Unit::Amps),
    ("hub/lower", "HM Hub · Lower USB-C", Unit::Amps),
];

fn hub_values(p: &crate::devices::hmhub::Power) -> [f32; 5] {
    [p.volts, p.total(), p.volts * p.total(), p.upper_c, p.lower_c]
}

/// Record one of the HM Hub's power samples.
pub fn record_hub(p: &crate::devices::hmhub::Power) {
    for ((id, name, unit), v) in HUB.iter().zip(hub_values(p)) {
        record(id, name, *unit, v);
    }
}

/// Made-up hub history (demo mode): (seconds ago, sample), oldest first.
pub fn backfill_hub(past: &[(f32, crate::devices::hmhub::Power)]) {
    for (k, (id, name, unit)) in HUB.iter().enumerate() {
        backfill(id, name, *unit, past.iter().map(|(ago, p)| (*ago, hub_values(p)[k])).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_sample_per_second() {
        record("test/a", "A", Unit::Celsius, 40.0);
        record("test/a", "A", Unit::Celsius, 41.0);
        let g = get(&["test/a".into(), "test/missing".into()]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].1.points.len(), 1);
        assert_eq!(g[0].1.last(), Some(41.0));
        assert_eq!(Unit::Volts.format(5.081), "5.08 V");
    }
}
