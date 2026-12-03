//! Opt-in frame profiler: with POLYCHROME_PROFILE=1 the UI logs, every five
//! seconds, its frame rate and the average milliseconds per frame each
//! section took. Costs nothing when off.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Instant;

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("POLYCHROME_PROFILE").is_some())
}

struct Acc {
    since: Instant,
    frames: u32,
    sections: BTreeMap<&'static str, f64>,
}

thread_local! {
    static ACC: RefCell<Option<Acc>> = const { RefCell::new(None) };
}

fn add(name: &'static str, secs: f64) {
    ACC.with(|a| {
        let mut a = a.borrow_mut();
        let a = a.get_or_insert_with(|| Acc { since: Instant::now(), frames: 0, sections: BTreeMap::new() });
        *a.sections.entry(name).or_default() += secs;
    });
}

pub struct Scope(&'static str, Instant);

impl Drop for Scope {
    fn drop(&mut self) {
        add(self.0, self.1.elapsed().as_secs_f64());
    }
}

/// Time until the returned guard drops (None when profiling is off).
pub fn scope(name: &'static str) -> Option<Scope> {
    on().then(|| Scope(name, Instant::now()))
}

/// Call once per frame with eframe's CPU time for the previous frame.
pub fn frame(prev_cpu: Option<f32>) {
    if !on() {
        return;
    }
    if let Some(c) = prev_cpu {
        add("whole frame (eframe: ui + tessellate + paint)", c as f64);
    }
    ACC.with(|a| {
        let mut a = a.borrow_mut();
        let a = a.get_or_insert_with(|| Acc { since: Instant::now(), frames: 0, sections: BTreeMap::new() });
        a.frames += 1;
        let el = a.since.elapsed().as_secs_f64();
        if el < 5.0 {
            return;
        }
        let n = a.frames.max(1) as f64;
        let mut v: Vec<_> = a.sections.iter().map(|(k, s)| (*k, s / n * 1000.0)).collect();
        v.sort_by(|x, y| y.1.total_cmp(&x.1));
        let parts: Vec<String> = v.iter().map(|(k, ms)| format!("{k} {ms:.2}")).collect();
        log::info!("profile: {:.1} fps; ms per frame: {}", n / el, parts.join(" | "));
        *a = Acc { since: Instant::now(), frames: 0, sections: BTreeMap::new() };
    });
}
