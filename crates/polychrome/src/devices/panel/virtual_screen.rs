//! Virtual screens (New virtual device › Screens): every screen model
//! Polychrome drives, shown on the Screens tab like a plugged-in one. Frames
//! are drawn for the preview and go nowhere.

use super::{Candidate, Panel, Readout, ReadoutOpts};
use image::RgbaImage;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct Model {
    /// Id after "screen:" in the virtual device list.
    pub id: String,
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub round: bool,
    /// Number displays: what they show (empty for picture screens).
    pub readouts: &'static [Readout],
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Every screen model, in a stable order.
pub fn models() -> &'static [Model] {
    static MODELS: OnceLock<Vec<Model>> = OnceLock::new();
    MODELS.get_or_init(|| {
        let mut v: Vec<Model> = Vec::new();
        let mut pic = |name: String, w: u32, h: u32, round: bool| {
            v.push(Model { id: slug(&name), name, w, h, round, readouts: &[] });
        };
        pic("Logitech G19 screen".into(), super::g19::W, super::g19::H, false);
        for (name, w, h, round) in super::lianli::models() {
            pic(name, w, h, round);
        }
        for (w, h) in super::thermalright::sizes() {
            pic(format!("Thermalright Vision screen {w} x {h}"), w, h, false);
        }
        for (w, h) in [(320, 480), (480, 800), (600, 1024)] {
            pic(format!("Turzx smart screen {w} x {h}"), w, h, false);
        }
        for (name, size) in super::kraken::models() {
            pic(format!("{name} screen"), size, size, true);
        }
        for name in super::corsair::models() {
            pic(name.into(), 480, 480, true);
        }
        for (name, size, round) in super::jpeg_hid::models() {
            pic(format!("{name} screen"), size, size, round);
        }
        for name in super::steelseries::models() {
            pic(format!("{name} screen"), super::steelseries::W, super::steelseries::H, false);
        }
        for (name, w, h) in super::bulk_lcd::models() {
            pic(format!("{name} screen"), w, h, false);
        }
        pic("Gigabyte AORUS graphics card LCD".into(), crate::devices::aorus_lcd::W as u32, crate::devices::aorus_lcd::H as u32, false);
        pic("HM HUB screen".into(), crate::devices::hmhub::W as u32, crate::devices::hmhub::H as u32, false);
        for (name, readouts) in super::deepcool::models() {
            v.push(Model { id: slug(name), name: name.into(), w: 0, h: 0, round: false, readouts });
        }
        let my = super::bulk_lcd::MYSTIQUE_NAME;
        v.push(Model { id: slug(my), name: my.into(), w: 0, h: 0, round: false, readouts: super::bulk_lcd::MYSTIQUE_READOUTS });
        v
    })
}

pub fn model(id: &str) -> Option<&'static Model> {
    models().iter().find(|m| m.id == id)
}

fn active() -> &'static Mutex<Vec<String>> {
    static ACTIVE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(Vec::new()))
}

/// The virtual screens the user added (model ids).
pub fn set_active(ids: Vec<String>) {
    *active().lock().unwrap() = ids;
}

fn is_active(id: &str) -> bool {
    active().lock().unwrap().iter().any(|a| a == id)
}

/// The added virtual screens, as if they were plugged in.
pub fn candidates() -> Vec<Candidate> {
    let ids = active().lock().unwrap().clone();
    ids.iter()
        .filter_map(|id| model(id))
        .map(|m| Candidate {
            key: format!("panel:virtual:{}", m.id),
            name: format!("Virtual {}", m.name),
            note: "",
            default_on: true,
            open: Arc::new(move || Ok(Box::new(Virtual { m }) as Box<dyn Panel>)),
        })
        .collect()
}

struct Virtual {
    m: &'static Model,
}

impl Virtual {
    fn here(&self) -> Result<(), String> {
        if is_active(&self.m.id) {
            Ok(())
        } else {
            Err("Virtual screen removed".into())
        }
    }
}

impl Panel for Virtual {
    fn size(&self) -> (u32, u32) {
        (self.m.w, self.m.h)
    }
    fn max_fps(&self) -> f32 {
        20.0
    }
    fn show(&mut self, _frame: &RgbaImage) -> Result<(), String> {
        self.here()
    }
    fn round(&self) -> bool {
        self.m.round
    }
    fn readouts(&self) -> &'static [Readout] {
        self.m.readouts
    }
    fn show_readout(&mut self, _what: Readout, _stats: &crate::sensors::PcStats, _opts: ReadoutOpts) -> Result<(), String> {
        self.here()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_model_listed_once() {
        let m = models();
        assert!(m.len() > 30, "{} screens", m.len());
        let ids: std::collections::HashSet<_> = m.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), m.len(), "ids are unique");
        assert!(m.iter().all(|m| (m.w > 0 && m.h > 0) != !m.readouts.is_empty()));
    }
}
