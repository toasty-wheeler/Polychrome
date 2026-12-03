//! Undo and redo for the lighting and fan setup.
//!
//! The history holds snapshots of the parts of the settings a user edits on
//! the Devices tab (devices, brightness, saved colours, fan curves and links).
//! A change is recorded once it settles: not while a mouse button is held or
//! a text field has focus, so a drag or typing a name is one step.

use super::*;

const LIMIT: usize = 200;

#[derive(Default)]
pub struct History {
    undo: Vec<String>,
    redo: Vec<String>,
    base: Option<String>,
    checked: Option<Instant>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Snap {
    devices: std::collections::BTreeMap<String, crate::settings::DeviceSettings>,
    master_brightness: f32,
    saved_spectra: Vec<(String, Vec<crate::settings::Color>)>,
    fans: crate::fans::FanSettings,
}

fn take(st: &Settings) -> String {
    #[derive(serde::Serialize)]
    struct SnapRef<'a> {
        devices: &'a std::collections::BTreeMap<String, crate::settings::DeviceSettings>,
        master_brightness: f32,
        saved_spectra: &'a Vec<(String, Vec<crate::settings::Color>)>,
        fans: &'a crate::fans::FanSettings,
    }
    serde_json::to_string(&SnapRef {
        devices: &st.devices,
        master_brightness: st.master_brightness,
        saved_spectra: &st.saved_spectra,
        fans: &st.fans,
    })
    .unwrap_or_default()
}

fn restore(st: &mut Settings, s: &str) -> bool {
    match serde_json::from_str::<Snap>(s) {
        Ok(v) => {
            st.devices = v.devices;
            st.master_brightness = v.master_brightness;
            st.saved_spectra = v.saved_spectra;
            // A layout migration is never undone (it would run again).
            let layout = st.fans.layout.max(v.fans.layout);
            st.fans = v.fans;
            st.fans.layout = layout;
            true
        }
        Err(e) => {
            log::warn!("undo: could not restore a snapshot: {e}");
            false
        }
    }
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

impl App {
    /// Whether the user is in the middle of a change (dragging, typing).
    fn editing_now(&self, ctx: &egui::Context) -> bool {
        ctx.input(|i| i.pointer.any_down()) || self.canvas.drag.is_some() || ctx.memory(|m| m.focused().is_some())
    }

    /// Record the settings if they changed since the last step. `force` checks
    /// even when nothing happened this frame.
    pub(super) fn track_history(&mut self, ctx: &egui::Context, force: bool) {
        if self.editing_now(ctx) {
            return;
        }
        let input = ctx.input(|i| !i.events.is_empty() || i.pointer.any_released());
        let stale = self.history.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        if !(force || input || stale || self.dirty_at.is_some()) {
            return;
        }
        self.history.checked = Some(Instant::now());
        let now = take(&self.settings.lock().unwrap());
        let h = &mut self.history;
        match h.base.take() {
            Some(b) if b != now => {
                h.undo.push(b);
                if h.undo.len() > LIMIT {
                    h.undo.remove(0);
                }
                h.redo.clear();
            }
            _ => {}
        }
        h.base = Some(now);
    }

    pub(super) fn undo(&mut self, ctx: &egui::Context) {
        self.track_history(ctx, true);
        let Some(prev) = self.history.undo.pop() else {
            return;
        };
        if let Some(cur) = self.history.base.take() {
            self.history.redo.push(cur);
        }
        restore(&mut self.settings.lock().unwrap(), &prev);
        self.history.base = Some(prev);
        self.after_history_jump();
    }

    pub(super) fn redo(&mut self, ctx: &egui::Context) {
        self.track_history(ctx, true);
        let Some(next) = self.history.redo.pop() else {
            return;
        };
        if let Some(cur) = self.history.base.take() {
            self.history.undo.push(cur);
        }
        restore(&mut self.settings.lock().unwrap(), &next);
        self.history.base = Some(next);
        self.after_history_jump();
    }

    fn after_history_jump(&mut self) {
        self.canvas.drag = None;
        self.mark_dirty();
    }

    /// Ctrl+Z undoes; Ctrl+Y and Ctrl+Shift+Z redo. Text fields keep their own.
    pub(super) fn history_keys(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        use egui::{Key, Modifiers};
        let redo = ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
        if redo {
            self.redo(ctx);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
            self.undo(ctx);
        }
    }

    /// The undo and redo buttons in the top bar.
    pub(super) fn history_buttons(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Drawn arrows: the UI font has no undo/redo symbols.
        let b = |ui: &mut egui::Ui, mirror: bool, on: bool, tip: &str| {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), if on { Sense::click() } else { Sense::hover() });
            let resp = resp.on_hover_text(tip);
            let col = if !on {
                Color32::from_white_alpha(60)
            } else if resp.hovered() {
                Color32::WHITE
            } else {
                Color32::from_gray(200)
            };
            if on && resp.hovered() {
                ui.painter().rect_filled(r.shrink(1.0), 6.0, Color32::from_white_alpha(18));
            }
            let s = if mirror { -1.0 } else { 1.0 };
            let c = r.center() + Vec2::new(0.0, 2.0);
            // A hook: an arc over the top, ending in an arrowhead on the left (undo).
            let pts: Vec<egui::Pos2> = (0..=16)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / 16.0 * 1.25);
                    c + Vec2::new(s * a.cos() * 7.0, -a.sin() * 6.0)
                })
                .collect();
            let tip_pt = pts[0];
            ui.painter().add(egui::Shape::line(pts, Stroke::new(1.8_f32, col)));
            ui.painter().add(egui::Shape::convex_polygon(
                vec![tip_pt + Vec2::new(-s * 3.5, -1.0), tip_pt + Vec2::new(s * 3.5, -1.0), tip_pt + Vec2::new(0.0, 4.5)],
                col,
                Stroke::NONE,
            ));
            on && resp.clicked()
        };
        if b(ui, false, self.history.can_undo(), "Undo (Ctrl+Z)") {
            self.undo(&ctx);
        }
        if b(ui, true, self.history.can_redo(), "Redo (Ctrl+Y)") {
            self.redo(&ctx);
        }
    }
}
