//! The window: device list, per-device lighting controls with a live LED
//! preview, game (Chroma SDK) status, and settings.

use crate::engine::{DevView, SharedSnapshot, Snapshot};
use crate::logbuf::Lines;
use crate::sdk::{ServerStatus, SharedHub};
use crate::settings::{EffectKind, GameMode, Settings};
use chroma_types::Rgb;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "ui_canvas.rs"]
pub mod canvas;
#[path = "ui_screens.rs"]
pub mod screens_ui;
#[path = "ui_shapes.rs"]
pub mod shapes;
#[path = "ui_glass.rs"]
pub mod glass;
#[path = "ui_fx.rs"]
pub mod fx_ui;
#[path = "ui_history.rs"]
mod history;
#[path = "ui_multi.rs"]
mod multi;
#[path = "ui_wifi.rs"]
pub mod wifi_ui;
#[path = "ui_panels.rs"]
pub mod panels_ui;
#[path = "ui_virtual.rs"]
mod virtual_ui;

const ACCENT: Color32 = Color32::from_rgb(0x44, 0xD6, 0x9A);
const AMBER: Color32 = Color32::from_rgb(0xF2, 0xB2, 0x3E);
const RED: Color32 = Color32::from_rgb(0xF0, 0x5A, 0x5A);
const BG: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const PANEL: Color32 = Color32::from_rgb(0x1B, 0x1E, 0x25);
const CARD: Color32 = Color32::from_rgb(0x23, 0x27, 0x30);
const MUTED: Color32 = Color32::from_rgb(0x8C, 0x93, 0xA1);
/// Translucent fill for cards and pills sitting on glass.
const GLASS_CARD: Color32 = Color32::from_rgba_premultiplied(14, 15, 17, 26);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Devices,
    Games,
    Settings,
    Log,
}

pub struct SelfTest {
    pub dir: std::path::PathBuf,
    pub frame: u32,
    pub pending: Option<String>,
    pub queue: Vec<(u32, &'static str)>,
    /// Synthetic input, one event per frame (tests the canvas mouse handling).
    pub inject: std::collections::VecDeque<(egui::Event, egui::Modifiers)>,
    /// Results of the interaction checks, written to interaction.txt.
    pub log: Vec<String>,
    /// Positions remembered between steps (name, x, y).
    pub memo: Vec<(String, f32, f32)>,
}

pub struct App {
    pub settings: Arc<Mutex<Settings>>,
    pub hub: SharedHub,
    pub snap: SharedSnapshot,
    pub logs: Lines,
    pub selected: Option<String>,
    pub tab: Tab,
    pub dirty_at: Option<Instant>,
    pub toast: Option<(String, bool, Instant)>,
    pub autostart: bool,
    pub start_hidden: bool,
    pub first_frame: bool,
    pub selftest: Option<SelfTest>,
    pub _tray: Option<tray_icon::TrayIcon>,
    /// Cached system-wide Chroma install state (refreshed every few seconds).
    pub sys_status: Option<(std::time::Instant, crate::system_chroma::SystemStatus)>,
    /// Cached install state of the Logitech / LightFX wrappers.
    pub wrap_status: Option<(std::time::Instant, crate::system_chroma::WrapperStatus)>,
    /// The "OBS is supported via a script" notice was closed (until OBS restarts).
    pub obs_hint_closed: bool,
    /// Self-test: scroll the Games tab to the wrapper section once.
    pub scroll_wrappers: bool,
    /// Running elevated install/remove.
    pub sys_job: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// Cached state of the OpenRGB admin task (for the port it was checked for).
    pub orgb_task: Option<(u16, crate::openrgb_host::TaskState)>,
    pub orgb_job: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// Layout canvas state (view, selections, drag).
    pub canvas: canvas::CanvasState,
    /// Undo and redo of the lighting and fan setup.
    pub history: history::History,
    /// GPU LCD and HM Hub screens (preview boxes + panels).
    pub screens: screens_ui::ScreenUi,
    /// Bottom of the floating top bar (canvas content starts below it).
    pub top_h: f32,
    /// Settings → Wi-Fi lights.
    pub wifi: wifi_ui::WifiUi,
    pub vdev: virtual_ui::VdevUi,
    /// Settings → Screens.
    pub panels: panels_ui::PanelsUi,
}

fn c32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

pub fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = CARD;
    v.selection.bg_fill = ACCENT.linear_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.hyperlink_color = ACCENT;
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);
    v.widgets.active.corner_radius = CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);
    // Translucent controls so the glass shows through.
    v.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(14);
    v.widgets.inactive.bg_fill = Color32::from_white_alpha(18);
    v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(30);
    v.widgets.hovered.bg_fill = Color32::from_white_alpha(34);
    v.widgets.active.weak_bg_fill = Color32::from_white_alpha(44);
    v.widgets.active.bg_fill = Color32::from_white_alpha(48);
    v.extreme_bg_color = Color32::from_rgba_premultiplied(8, 9, 12, 150);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 7.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.slider_width = 220.0;
    });
}

impl App {
    fn mark_dirty(&mut self) {
        self.dirty_at = Some(Instant::now());
    }

    fn toast(&mut self, msg: impl Into<String>, ok: bool) {
        self.toast = Some((msg.into(), ok, Instant::now()));
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(st) = self.selftest.as_mut() {
            if let Some((e, m)) = st.inject.pop_front() {
                raw.modifiers = m;
                raw.events.push(e);
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::prof::frame(frame.info().cpu_usage);
        let _p = crate::prof::scope("update (all ui code)");
        if self.first_frame {
            self.first_frame = false;
            if self.start_hidden {
                crate::tray::hide_window();
            }
            // Tests: start minimized to the taskbar.
            if std::env::var_os("POLYCHROME_TEST_MINIMIZED").is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
        // Tests: hide to the tray a moment after starting.
        if ctx.cumulative_pass_nr() == 30 && std::env::var_os("POLYCHROME_TEST_HIDDEN").is_some() {
            crate::tray::hide_window();
            // And bring it back after a while, as the tray icon would.
            if let Some(secs) = std::env::var("POLYCHROME_TEST_HIDDEN").ok().and_then(|s| s.parse::<u64>().ok()) {
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(secs));
                    crate::tray::show_window();
                    ctx.request_repaint();
                });
            }
        }
        // Close button hides to the tray (unless disabled in settings).
        if ctx.input(|i| i.viewport().close_requested()) {
            let to_tray = self.settings.lock().unwrap().close_to_tray && self._tray.is_some();
            if to_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                crate::tray::hide_window();
            } else {
                self.settings.lock().unwrap().save();
            }
        }
        if let Some(t) = self.dirty_at {
            if t.elapsed() > Duration::from_millis(800) {
                self.settings.lock().unwrap().save();
                self.dirty_at = None;
            }
        }
        self.run_selftest(ctx);
        // Minimized or in the tray: draw nothing and check back once a second.
        // (Lighting and fan curves run on their own threads.) Painting a
        // minimized window has no vsync to pace it, so it ran flat out.
        if !crate::tray::window_shown() {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }

        let p = crate::prof::scope("snapshot copy");
        let mut snap = self.snap.lock().unwrap().clone();
        snap.devices.extend(self.screens.views());
        drop(p);
        let p = crate::prof::scope("backdrop");
        let animated = self.settings.lock().unwrap().animated_backdrop;
        backdrop(ctx, &snap, animated);
        drop(p);
        self.screens.gc();
        // Nothing selected shows the overview; drop a device that was unplugged.
        if self
            .selected
            .as_ref()
            .map(|k| !snap.devices.iter().any(|d| &d.desc.key == k))
            .unwrap_or(false)
        {
            self.selected = None;
        }

        self.history_keys(ctx);
        let p = crate::prof::scope("top bar");
        self.top_bar(ctx, &snap);
        drop(p);
        let _tab = crate::prof::scope("tab (canvas + panel)");
        match self.tab {
            Tab::Devices => self.devices_tab(ctx, &snap),
            Tab::Games => self.games_tab(ctx, &snap),
            Tab::Settings => self.settings_tab(ctx, &snap),
            Tab::Log => self.log_tab(ctx),
        }
        if self.tab == Tab::Devices {
            self.virtual_window(ctx);
        }
        self.track_history(ctx, false);
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

impl App {
    fn top_bar(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let pl = crate::prof::scope("top bar: hub lock");
        let (rest, bridge) = {
            let h = self.hub.lock().unwrap();
            (h.rest_status.clone(), h.bridge_status.clone())
        };
        drop(pl);
        // Floats over the content (an Area, not a panel) so the canvas and
        // its devices show through the glass.
        let screen = ctx.screen_rect();
        let bar = egui::Area::new(egui::Id::new("top"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min + Vec2::new(24.0, 18.0))
            .constrain(false)
            .show(ctx, |ui| {
            ui.set_width(screen.width() - 48.0);
            let slot = ui.painter().add(egui::Shape::Noop);
            let row = ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                let t = ctx.input(|i| i.time) as f32;
                for k in 0..24 {
                    let a = k as f32 / 24.0 * std::f32::consts::TAU;
                    let p = r.center() + Vec2::new(a.cos(), a.sin()) * 8.0;
                    ui.painter().circle_filled(p, 2.2, c32(Rgb::hue(k as f32 / 24.0 + t * 0.05)));
                }
                ui.label(RichText::new("Polychrome").size(19.0).strong().color(Color32::WHITE));
                ui.add_space(18.0);
                for (tab, label) in [(Tab::Devices, "Devices"), (Tab::Games, "Games"), (Tab::Settings, "Settings"), (Tab::Log, "Log")] {
                    let sel = self.tab == tab;
                    let txt = RichText::new(label).size(14.5).color(if sel { Color32::WHITE } else { MUTED });
                    if ui.selectable_label(sel, txt).clicked() {
                        self.tab = tab;
                    }
                }
                ui.add_space(14.0);
                let ph = crate::prof::scope("top bar: undo buttons");
                self.history_buttons(ui);
                drop(ph);
                let _pp = crate::prof::scope("top bar: pills");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let orgb_ok = snap.openrgb.starts_with("Connected");
                    pill(ui, "OpenRGB", if orgb_ok { ACCENT } else { MUTED }, &snap.openrgb);
                    let (c, tip) = match bridge {
                        ServerStatus::Listening(p) => (ACCENT, format!("Bridge DLL connections on 127.0.0.1:{p}")),
                        ServerStatus::PortBusy(p) => (RED, format!("Port {p} is in use (is Polychrome already running?)")),
                        ServerStatus::Starting => (MUTED, "Starting".into()),
                    };
                    pill(ui, "Game bridge", c, &tip);
                    let (c, tip) = match rest {
                        ServerStatus::Listening(p) => (ACCENT, format!("Chroma SDK REST API on http://localhost:{p}/razer/chromasdk")),
                        ServerStatus::PortBusy(p) => (AMBER, format!("Port {p} is taken, usually by Razer's own Chroma SDK service. Games using the REST API talk to Razer until it's stopped; Polychrome retries every 5 s.")),
                        ServerStatus::Starting => (MUTED, "Starting".into()),
                    };
                    pill(ui, "Chroma SDK", c, &tip);
                });
            });
            let r = row.response.rect.expand2(Vec2::new(12.0, 7.0));
            ui.painter().set(slot, glass::shape(r, glass::Glass::panel(r.height() / 2.0)));
            let mut bottom = r.bottom();
            if !snap.conflicts.is_empty() {
                ui.add_space(14.0);
                let slot = ui.painter().add(egui::Shape::Noop);
                let row = ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("⚠").color(AMBER).size(15.0));
                    ui.label(RichText::new(format!(
                        "Also running: {}. They write to the same devices, so lights may flicker or get overridden. Quit them to let Polychrome take over.",
                        snap.conflicts.join(", ")
                    )).color(Color32::from_rgb(0xF5, 0xDE, 0xB0)));
                });
                let r = row.response.rect.expand2(Vec2::new(12.0, 7.0));
                ui.painter().set(slot, egui::Shape::Vec(vec![
                    glass::shape(r, glass::Glass::panel(12.0)),
                    egui::Shape::rect_filled(r, 12.0, Color32::from_rgba_unmultiplied(0x60, 0x40, 0x00, 70)),
                ]));
                bottom = r.bottom();
            }
            if !snap.obs_running {
                self.obs_hint_closed = false;
            } else if !snap.obs_script && !self.obs_hint_closed {
                ui.add_space(14.0);
                let slot = ui.painter().add(egui::Shape::Noop);
                let row = ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("ℹ").color(ACCENT).size(15.0));
                    ui.label(RichText::new("OBS Studio is running. Polychrome supports it through a script you add in OBS once: your keyboard lights up while you record or stream.").color(Color32::WHITE));
                    if ui.small_button("Show me").clicked() {
                        self.tab = Tab::Games;
                    }
                    if ui.small_button("Dismiss").clicked() {
                        self.obs_hint_closed = true;
                    }
                });
                let r = row.response.rect.expand2(Vec2::new(12.0, 7.0));
                ui.painter().set(slot, glass::shape(r, glass::Glass::panel(12.0)));
                bottom = r.bottom();
            }
            bottom
        });
        self.top_h = bar.inner + 10.0;
        if let Some((msg, ok, t)) = &self.toast {
            if t.elapsed() < Duration::from_secs(6) {
                let (msg, ok) = (msg.clone(), *ok);
                egui::Area::new(egui::Id::new("toast"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -28.0))
                    .show(ctx, |ui| {
                        let tint = if ok { Color32::from_rgba_unmultiplied(0x20, 0x90, 0x60, 60) } else { Color32::from_rgba_unmultiplied(0xB0, 0x30, 0x30, 70) };
                        let slot = ui.painter().add(egui::Shape::Noop);
                        let r = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 9)).show(ui, |ui| {
                            ui.label(RichText::new(msg).color(Color32::WHITE));
                        }).response.rect;
                        ui.painter().set(slot, egui::Shape::Vec(vec![glass::shape(r, glass::Glass::panel(r.height() / 2.0)), egui::Shape::rect_filled(r, r.height() / 2.0, tint)]));
                    });
            }
        }
    }

    // ------------------------------------------------------------------
    // Devices
    // ------------------------------------------------------------------

    fn device_detail(&mut self, ui: &mut egui::Ui, d: &DevView, snap: &Snapshot) {
        let key = d.desc.key.clone();
        let mut s = self.settings.lock().unwrap().device_or_default(&key);
        let before = format!("{s:?}");

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&d.desc.name)
                    .size(20.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Close")
                    .on_hover_text("Back to the overview (Esc)")
                    .clicked()
                {
                    self.selected = None;
                    self.canvas.sel.clear();
                    self.canvas.editing = None;
                }
            });
        });
        {
            {
                let mut sub = vec![
                    d.desc.vendor.clone(),
                    d.desc.backend.to_string(),
                    format!("{} LEDs", d.desc.leds.len()),
                ];
                if let Some(f) = &d.desc.firmware {
                    sub.push(format!("firmware {f}"));
                }
                if let Some(sn) = &d.desc.serial {
                    sub.push(sn.clone());
                }
                ui.label(RichText::new(sub.join("  ·  ")).color(MUTED));
            }
            ui.horizontal(|ui| {
                toggle(ui, &mut s.enabled);
                ui.label(RichText::new("Control this device").color(MUTED));
            });
        }
        let src_col = if d.source.starts_with("Game") {
            ACCENT
        } else {
            MUTED
        };
        ui.horizontal(|ui| {
            dot(ui, src_col);
            ui.label(RichText::new(&d.source).color(src_col));
        });
        if d.source.starts_with("Background") {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("It sits on the background, so it plays the background's colours. Drag it off to use its own effect below.").color(MUTED).size(12.5));
                if ui.small_button("Edit background").clicked() {
                    self.select_background();
                }
            });
        }
        if let Some(e) = &d.error {
            ui.label(RichText::new(format!("⚠ {e}")).color(RED));
        }
        ui.add_space(6.0);

        self.lighting_section(ui, d, &mut s);
        if d.desc.backend == crate::devices::wallpaper::BACKEND {
            let mut w = self.settings.lock().unwrap().wallpaper.clone();
            section(ui, "Wallpaper", |ui| {
                if canvas::background::wallpaper_editor(ui, &mut w) {
                    self.settings.lock().unwrap().wallpaper = w;
                    self.mark_dirty();
                }
            });
        }
        if let Some(list) = self.canvas.dev_readings.get(&d.desc.key).cloned() {
            let mut st = self.settings.lock().unwrap();
            let changed = canvas::charts::graph_toggles(ui, &mut st.fans, &format!("d:{}", d.desc.key), &list);
            drop(st);
            if changed {
                self.mark_dirty();
            }
        }

        section(ui, "Games", |ui| {
            ui.radio_value(&mut s.games, GameMode::Auto, "Let games control it")
                .on_hover_text("Uses the game's lighting for this kind of device. If the game only lights a keyboard, this device mirrors the keyboard.");
            ui.radio_value(
                &mut s.games,
                GameMode::MirrorKeyboard,
                "Always mirror the game's keyboard lighting",
            );
            ui.radio_value(&mut s.games, GameMode::Off, "Never: always show my effect");
            let rest_busy = matches!(
                self.hub.lock().unwrap().rest_status,
                ServerStatus::PortBusy(_)
            );
            if rest_busy && snap.sessions.is_empty() {
                ui.label(RichText::new("Razer's Chroma SDK service is holding the game port, so games are talking to it instead. See the Games tab.").color(AMBER).size(12.5));
            }
        });

        ui.horizontal_wrapped(|ui| {
            let multi = self.canvas.sel.len() > 1 && self.canvas.sel.contains(&key);
            let label = if multi {
                format!(
                    "Copy this effect to the {} selected devices",
                    self.canvas.sel.len()
                )
            } else {
                "Copy this effect to all devices".to_string()
            };
            if ui.button(label).clicked() {
                let mut all = self.settings.lock().unwrap();
                let keys: Vec<String> = if multi {
                    self.canvas.sel.clone()
                } else {
                    snap.devices.iter().map(|x| x.desc.key.clone()).collect()
                };
                for k in keys {
                    let dst = all.device(&k);
                    dst.fx = s.fx.clone();
                    dst.zones.clear();
                    dst.brightness = s.brightness;
                    dst.games = s.games;
                }
                drop(all);
                self.mark_dirty();
                self.toast("Effect copied.", true);
            }
        });

        if !d.desc.notes.is_empty() {
            ui.add_space(8.0);
            for n in &d.desc.notes {
                ui.label(RichText::new(n.as_str()).color(MUTED).size(12.5));
            }
        }

        if format!("{s:?}") != before {
            *self.settings.lock().unwrap().device(&key) = s;
            self.mark_dirty();
        }
    }

    // ------------------------------------------------------------------
    // Games
    // ------------------------------------------------------------------

    /// "Make games see Chroma": install the bridge system-wide (elevated).
    fn system_chroma_section(&mut self, ui: &mut egui::Ui) {
        use crate::system_chroma::{self as sc, SysDll};
        if let Some(rx) = &self.sys_job {
            if let Ok(r) = rx.try_recv() {
                self.sys_job = None;
                self.sys_status = None;
                self.wrap_status = None;
                match r {
                    Ok(m) => {
                        log::info!("system-wide Chroma: {}", m.replace('\n', "; "));
                        self.toast("Done. Restart running games so they pick it up.", true);
                    }
                    Err(e) => {
                        log::warn!("system-wide Chroma: {e}");
                        self.toast(e, false);
                    }
                }
            }
        }
        let stale = self
            .sys_status
            .as_ref()
            .map(|(t, _)| t.elapsed().as_secs() >= 3)
            .unwrap_or(true);
        if stale && self.sys_job.is_none() {
            self.sys_status = Some((std::time::Instant::now(), sc::status()));
        }
        let st = self.sys_status.as_ref().unwrap().1.clone();
        let busy = self.sys_job.is_some();
        let mut start: Option<&'static str> = None;

        section(ui, "Make games see Chroma (all games)", |ui| {
            ui.label("Many games only offer their Razer Chroma option when Razer's Chroma SDK is installed. This puts Polychrome's bridge where games look for it (System32 / SysWOW64, plus the Chroma SDK registry entry), so every Chroma game turns its lighting on and sends it here. Needs administrator permission once.");
            let state = |d: SysDll| match d {
                SysDll::Ours => ("Polychrome", ACCENT),
                SysDll::Other => ("Razer's", AMBER),
                SysDll::Missing => ("not installed", MUTED),
            };
            for (label, d) in [("64-bit games", st.dll64), ("32-bit games", st.dll32)] {
                let (t, c) = state(d);
                ui.horizontal(|ui| {
                    dot(ui, c);
                    ui.label(RichText::new(format!("{label}: {t}")).color(c));
                });
            }
            ui.horizontal(|ui| {
                let (t, c) = if st.key {
                    ("present", ACCENT)
                } else {
                    ("missing", MUTED)
                };
                dot(ui, c);
                ui.label(RichText::new(format!("Chroma SDK registry entry: {t}")).color(c));
            });
            if st.razer_present() {
                ui.label(RichText::new("Razer's Chroma SDK is installed, so games already show the option, but their lighting goes to Razer. Installing replaces Razer's DLL (a backup is kept and put back when you remove it). A Razer update may restore its own DLL; install again if that happens.").color(MUTED).size(12.5));
            }
            ui.label(RichText::new("Games that check Razer's digital signature on the DLL still refuse it; nothing but Razer's own DLL can pass that check.").color(MUTED).size(12.5));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if busy {
                    ui.spinner();
                    ui.label("Waiting for administrator permission…");
                } else if st.installed() {
                    if ui
                        .button("Remove")
                        .on_hover_text(if st.backup {
                            "Puts Razer's original DLLs back"
                        } else {
                            "Deletes Polychrome's DLLs from System32 / SysWOW64"
                        })
                        .clicked()
                    {
                        start = Some("remove");
                    }
                    if ui.button("Reinstall").clicked() {
                        start = Some("install");
                    }
                } else if ui.button("Install for all games").clicked() {
                    start = Some("install");
                }
            });
        });

        if let Some(action) = start {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(sc::run_elevated(action));
                ctx.request_repaint();
            });
            self.sys_job = Some(rx);
        }
    }

    /// Logitech LightSync, Alienware LightFX (system-wide) and Corsair iCUE (per game).
    fn wrappers_section(&mut self, ui: &mut egui::Ui) {
        use crate::system_chroma::{self as sc, LogiState, SysDll};
        let stale = self.wrap_status.as_ref().map(|(t, _)| t.elapsed().as_secs() >= 3).unwrap_or(true);
        if self.wrap_status.is_none() || (stale && self.sys_job.is_none()) {
            self.wrap_status = Some((std::time::Instant::now(), sc::wrapper_status()));
        }
        let st = self.wrap_status.as_ref().unwrap().1.clone();
        let busy = self.sys_job.is_some();
        let mut start: Option<&'static str> = None;

        if std::mem::take(&mut self.scroll_wrappers) {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        section(ui, "Logitech, Alienware and Corsair games", |ui| {
            ui.label("Games with Logitech LightSync (LED SDK) or Alienware AlienFX (LightFX) lighting can send it here too. This installs Polychrome's bridge where those games look for it: LightFX.dll in System32 / SysWOW64, and Logitech's LED SDK entry in the registry. Needs administrator permission once.");
            let fx = |d: SysDll| match d {
                SysDll::Ours => ("Polychrome".to_string(), ACCENT),
                SysDll::Other => ("Alienware's".to_string(), AMBER),
                SysDll::Missing => ("not installed".to_string(), MUTED),
            };
            let logi = |d: &LogiState| match d {
                LogiState::Ours => ("Polychrome".to_string(), ACCENT),
                LogiState::Other(p) => (format!("another app ({})", p), AMBER),
                LogiState::Missing => ("not installed".to_string(), MUTED),
            };
            for (label, (t, c)) in [
                ("LightSync, 64-bit games", logi(&st.logi64)),
                ("LightSync, 32-bit games", logi(&st.logi32)),
                ("LightFX, 64-bit games", fx(st.lightfx64)),
                ("LightFX, 32-bit games", fx(st.lightfx32)),
            ] {
                ui.horizontal(|ui| {
                    dot(ui, c);
                    ui.label(RichText::new(format!("{label}: {t}")).color(c));
                });
            }
            if matches!(st.logi64, LogiState::Other(_)) || matches!(st.logi32, LogiState::Other(_)) {
                ui.label(RichText::new("Logitech G HUB / LGS is set up to receive LightSync games. Installing sends those games here instead; removing puts Logitech's entry back.").color(MUTED).size(12.5));
            }
            let ghub = self.hub.lock().map(|h| h.ghub_status.clone()).unwrap_or_default();
            if st.logi_signed {
                ui.label(RichText::new("LightSync games load Logitech's own signed DLL, which Polychrome answers in place of G HUB. Games with anti-cheat or signature checks (GTA V) accept it.").color(MUTED).size(12.5));
                if let crate::sdk::ServerStatus::PortBusy(p) = ghub {
                    ui.label(RichText::new(format!("Port {p} is taken, probably by Logitech G HUB itself, so LightSync games go to G HUB. Quit or uninstall G HUB to get them here.")).color(AMBER).size(12.5));
                }
            } else if !st.signed_available {
                ui.label(RichText::new("Games that check the DLL's signature or use anti-cheat (GTA V) refuse Polychrome's own LightSync DLL. If Logitech G HUB is installed once, Polychrome keeps a copy of Logitech's signed DLL and uses that instead (G HUB can be uninstalled afterwards).").color(MUTED).size(12.5));
            }
            let orgb = self.hub.lock().map(|h| h.orgb_server_status.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                let (c, t) = match orgb {
                    crate::sdk::ServerStatus::Listening(p) => (ACCENT, format!("listening on port {p}")),
                    crate::sdk::ServerStatus::PortBusy(p) => (AMBER, format!("port {p} is taken by another OpenRGB")),
                    crate::sdk::ServerStatus::Starting => (MUTED, "starting".to_string()),
                };
                dot(ui, c);
                ui.label(RichText::new(format!("OpenRGB apps (Assetto Corsa RGB Control and others): {t}")).color(c));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if busy {
                    ui.spinner();
                    ui.label("Waiting for administrator permission…");
                } else {
                    if st.any_ours() && ui.button("Remove").clicked() {
                        start = Some("wrappers-remove");
                    }
                    let label = if st.installed() { "Reinstall" } else { "Install for LightSync and LightFX games" };
                    if ui.button(label).clicked() {
                        start = Some("wrappers-install");
                    }
                }
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Corsair iCUE games").strong());
            let mut on = self.settings.lock().unwrap().icue_pipes;
            if ui.checkbox(&mut on, "Answer iCUE games automatically (stands in for iCUE)").changed() {
                self.settings.lock().unwrap().icue_pipes = on;
                self.mark_dirty();
                crate::icue_pipe::set_enabled(on);
            }
            let (st, games) = crate::icue_pipe::status();
            ui.horizontal(|ui| {
                use crate::icue_pipe::Status;
                let (t, c) = match st {
                    Status::Listening if !games.is_empty() => (format!("Lighting from {}", games.join(", ")), ACCENT),
                    Status::Listening => ("Waiting for iCUE games".to_string(), ACCENT),
                    Status::Busy => ("iCUE is running and has the connection; quit iCUE for Polychrome to take over".to_string(), AMBER),
                    Status::Off => ("Off".to_string(), MUTED),
                };
                dot(ui, c);
                ui.label(RichText::new(t).color(c));
            });
            ui.label("Games on Corsair's CUE SDK 2/3 send their lighting here with nothing installed in the game, the way they'd talk to iCUE. Games on the newer iCUE SDK 4 need the bridge instead: pick the game's .exe and Polychrome puts its bridge in place of the game's iCUESDK…dll, keeping the original next to it; removing it below puts the original back. That also works for an SDK 2/3 game that doesn't connect on its own.");
            if ui.button("➕  Add an iCUE game…").clicked() {
                if let Some(exe) = rfd::FileDialog::new().add_filter("Game", &["exe"]).set_title("Pick the game's .exe").pick_file() {
                    match crate::games::install_cue(&exe) {
                        Ok(dlls) => {
                            let mut s = self.settings.lock().unwrap();
                            for d in &dlls {
                                let p = d.display().to_string();
                                log::info!("iCUE bridge installed: {p}");
                                if !s.bridge_installs.contains(&p) {
                                    s.bridge_installs.push(p);
                                }
                            }
                            drop(s);
                            self.mark_dirty();
                            self.toast(format!("Bridge installed in place of {} Corsair DLL(s). They're listed under the bridge DLLs above.", dlls.len()), true);
                        }
                        Err(e) => self.toast(e, false),
                    }
                }
            }
        });

        if let Some(action) = start {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(sc::run_elevated(action));
                ctx.request_repaint();
            });
            self.sys_job = Some(rx);
        }
    }

    fn obs_section(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        section(ui, "OBS Studio", |ui| {
            ui.horizontal(|ui| {
                let (t, c) = match (snap.obs_running, snap.obs_script) {
                    (true, true) => ("OBS is running, the Polychrome script is connected", ACCENT),
                    (true, false) => ("OBS is running, script not added", AMBER),
                    (false, _) => ("OBS isn't running", MUTED),
                };
                dot(ui, c);
                ui.label(RichText::new(t).color(c));
            });
            ui.label("OBS is supported through a script that you add in OBS once (Tools › Scripts › +). It uses OBS's built-in Lua, nothing else to install. While you record, the logo or Scroll Lock light of your keyboards pulses red. It turns amber when paused and purple while streaming.");
            let script = crate::obs::script_path();
            ui.horizontal(|ui| {
                ui.label(RichText::new(script.display().to_string()).monospace().size(12.0));
                if ui.small_button("Copy path").clicked() {
                    ui.ctx().copy_text(script.display().to_string());
                    self.toast("Script path copied. Paste it in OBS's script file picker.", true);
                }
                if ui.small_button("Show in folder").clicked() {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", script.display())).spawn();
                }
            });
        });
    }

    fn games_tab(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let rest = self.hub.lock().unwrap().rest_status.clone();
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(page_margin(self.top_h, 22))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                ui.set_max_width(820.0);
                ui.label(RichText::new("Games").size(22.0).strong().color(Color32::WHITE));
                ui.label(RichText::new("Games with Razer Chroma support send their lighting to Polychrome.").color(MUTED));
                ui.add_space(6.0);

                section(ui, "Chroma SDK REST API", |ui| {
                    match rest {
                        ServerStatus::Listening(p) => {
                            ui.horizontal(|ui| { dot(ui, ACCENT); ui.label(RichText::new(format!("Listening on http://localhost:{p}/razer/chromasdk")).color(ACCENT)); });
                            ui.label("Games, mods and web pages that use the REST API work with no setup.");
                        }
                        ServerStatus::PortBusy(p) => {
                            ui.horizontal(|ui| { dot(ui, AMBER); ui.label(RichText::new(format!("Port {p} is taken")).color(AMBER)); });
                            ui.label("Razer's Chroma SDK service (part of Synapse / the Razer Chroma app) is using it, so REST games talk to Razer instead. To switch them to Polychrome, quit Razer Synapse / Razer Chroma and stop the \"Razer Chroma SDK Service\" and \"Razer Chroma SDK Server\" services (or uninstall them). Polychrome takes the port over automatically within 5 seconds.");
                        }
                        ServerStatus::Starting => {
                            ui.label("Starting…");
                        }
                    }
                });

                self.system_chroma_section(ui);
                self.wrappers_section(ui);
                self.obs_section(ui, snap);

                section(ui, "Native games, one at a time (bridge DLL)", |ui| {
                    ui.label("Most games load RzChromaSDK64.dll (or RzChromaSDK.dll). Polychrome ships a drop-in bridge DLL with the same name. Put it next to a game's .exe and that game's lighting comes here, even when the system-wide install above isn't used.");
                    ui.label(RichText::new("Some newer games check that the DLL is signed by Razer and will refuse the bridge. Those need Razer's software or the REST API.").color(MUTED).size(12.5));
                    let (d64, d32) = crate::games::shipped();
                    if !d64.exists() || !d32.exists() {
                        ui.label(RichText::new(format!("Bridge DLLs not found in {}", crate::games::bridge_dir().display())).color(RED));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("➕  Add a game…").clicked() {
                            if let Some(exe) = rfd::FileDialog::new().add_filter("Game", &["exe"]).set_title("Pick the game's .exe").pick_file() {
                                match crate::games::install(&exe) {
                                    Ok(dll) => {
                                        let p = dll.display().to_string();
                                        let mut st = self.settings.lock().unwrap();
                                        if !st.bridge_installs.contains(&p) {
                                            st.bridge_installs.push(p.clone());
                                        }
                                        drop(st);
                                        self.mark_dirty();
                                        log::info!("bridge installed: {p}");
                                        self.toast(format!("Bridge installed: {p}"), true);
                                    }
                                    Err(e) => self.toast(e, false),
                                }
                            }
                        }
                        if ui.button("Open bridge folder").clicked() {
                            let _ = std::process::Command::new("explorer").arg(crate::games::bridge_dir()).spawn();
                        }
                    });
                    let installs = self.settings.lock().unwrap().bridge_installs.clone();
                    for p in installs {
                        ui.horizontal(|ui| {
                            let exists = std::path::Path::new(&p).exists();
                            ui.label(RichText::new(&p).color(if exists { Color32::WHITE } else { MUTED }).monospace().size(12.0));
                            if !exists {
                                ui.label(RichText::new("(missing)").color(MUTED));
                            }
                            if ui.small_button("Remove").clicked() {
                                match crate::games::uninstall(std::path::Path::new(&p)) {
                                    Ok(()) => {
                                        self.settings.lock().unwrap().bridge_installs.retain(|x| x != &p);
                                        self.mark_dirty();
                                        self.toast("Bridge removed.", true);
                                    }
                                    Err(e) => self.toast(e, false),
                                }
                            }
                        });
                    }
                });

                section(ui, "Connected apps", |ui| {
                    if snap.sessions.is_empty() {
                        ui.label(RichText::new("None right now.").color(MUTED));
                    }
                    for s in &snap.sessions {
                        let kinds: Vec<&str> = s.kinds.iter().map(|k| k.label()).collect();
                        ui.label(format!("{}  ·  {}  ·  {}", s.title, if s.native { "native SDK" } else { "REST API" }, if kinds.is_empty() { "idle".into() } else { kinds.join(", ") }));
                    }
                    ui.label(RichText::new("The app that changed its lighting most recently wins, like with Razer's software.").color(MUTED).size(12.5));
                });
            });
        });
    }

    // ------------------------------------------------------------------
    // Settings
    // ------------------------------------------------------------------

    fn settings_tab(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(page_margin(self.top_h, 22))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                ui.set_max_width(820.0);
                ui.label(RichText::new("Settings").size(22.0).strong().color(Color32::WHITE));
                let mut st = self.settings.lock().unwrap().clone();
                let before = format!("{:?}{:?}{:?}{:?}{:?}", st.animated_backdrop, st.close_to_tray, st.openrgb, st.openrgb_port, st.master_brightness);

                section(ui, "General", |ui| {
                    ui.checkbox(&mut st.close_to_tray, "Closing the window keeps Polychrome running in the tray");
                    ui.checkbox(&mut st.animated_backdrop, "Animated background")
                        .on_hover_text("Soft glows in your devices' colours drift behind the window. Off: a plain dark background, which uses less CPU.");
                    let mut auto = self.autostart;
                    if ui.checkbox(&mut auto, "Start with Windows (in the tray)").changed() {
                        match crate::tray::set_autostart(auto) {
                            Ok(()) => self.autostart = auto,
                            Err(e) => self.toast(format!("Could not change autostart: {e}"), false),
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label("Master brightness");
                        let mut pct = (st.master_brightness * 100.0).round();
                        if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
                            st.master_brightness = pct / 100.0;
                        }
                    });
                });

                section(ui, "Fans", |ui| {
                    ui.label("Temperatures and fans show up on the device grid next to their devices. Make fan curves there and drag their dots onto fans; one curve can drive any number of fans. Fans without a curve stay under BIOS control.");
                    self.fans_controls(ui);
                });

                let bundled = crate::openrgb_host::bundled_exe().is_some();
                let mut ram: Option<bool> = None;
                section(ui, "OpenRGB (graphics cards, RAM and more)", |ui| {
                    if bundled {
                        ui.label("RAM sticks, graphics cards and hundreds of other devices come from OpenRGB, which is included with Polychrome and runs in the background with no window. Devices Polychrome drives itself (Razer devices from OpenRazer's data, Aura USB, Kraken, Gravastar) are left out of it; only Razer devices OpenRazer doesn't support, such as newer headsets and speakers, come through OpenRGB.");
                    } else {
                        ui.label("RAM sticks and most graphics cards are lit over the SMBus/I²C bus, which needs a kernel driver. OpenRGB does that safely. Run it with its SDK server on, and its devices show up here.");
                    }
                    ui.checkbox(&mut st.openrgb, "Use devices from OpenRGB");
                    ui.horizontal(|ui| {
                        ui.label("Server port");
                        ui.add(egui::DragValue::new(&mut st.openrgb_port).range(1..=65535));
                        let ok = snap.openrgb.starts_with("Connected");
                        dot(ui, if ok { ACCENT } else { MUTED });
                        ui.label(RichText::new(&snap.openrgb).color(if ok { ACCENT } else { MUTED }));
                    });
                    if !bundled {
                        ui.label(RichText::new("In OpenRGB: open the SDK Server tab and click Start Server (or launch it with --server --startminimized).").color(MUTED).size(12.5));
                        ui.hyperlink_to("Get OpenRGB", "https://openrgb.org");
                        return;
                    }
                    let note = crate::openrgb_host::note();
                    if !note.is_empty() {
                        ui.label(RichText::new(format!("Background OpenRGB: {note}")).color(MUTED).size(12.5));
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("RAM lighting").strong());
                    let have_driver = crate::pawnio::installed();
                    if !have_driver && crate::pawnio::installer().is_none() {
                        ui.label("RAM (and some motherboards and graphics cards) need the PawnIO driver, a small signed driver OpenRGB uses to reach the SMBus. Install it, then come back here.");
                        ui.hyperlink_to("Get PawnIO (pawnio.eu)", "https://pawnio.eu");
                        return;
                    }
                    if !have_driver {
                        ui.label(RichText::new("RAM (and some motherboards and graphics cards) need the PawnIO driver, a small signed driver OpenRGB uses to reach the SMBus. It comes with Polychrome: setting up RAM access installs it.").color(MUTED).size(12.5));
                    }
                    use crate::openrgb_host::TaskState;
                    if self.orgb_task.as_ref().map(|(p, _)| *p != st.openrgb_port).unwrap_or(true) && self.orgb_job.is_none() {
                        self.orgb_task = Some((st.openrgb_port, crate::openrgb_host::task_state(st.openrgb_port)));
                    }
                    let state = self.orgb_task.as_ref().map(|(_, s)| s.clone()).unwrap_or(TaskState::Missing);
                    ui.label(RichText::new("The driver only answers programs running as administrator. Setting up RAM access asks once (a UAC prompt) and adds a task that starts Polychrome's OpenRGB with administrator rights from then on, without asking again.").color(MUTED).size(12.5));
                    ui.horizontal(|ui| {
                        if self.orgb_job.is_some() {
                            ui.spinner();
                            ui.label("Waiting for administrator permission…");
                            return;
                        }
                        match state {
                            TaskState::Ready => {
                                dot(ui, ACCENT);
                                ui.label(RichText::new("RAM access is set up").color(ACCENT));
                                if !have_driver && ui.button("Install the PawnIO driver").clicked() {
                                    ram = Some(true);
                                }
                                if ui.button("Remove").clicked() {
                                    ram = Some(false);
                                }
                            }
                            TaskState::Stale => {
                                dot(ui, AMBER);
                                ui.label(RichText::new("Set up for another folder or port").color(AMBER));
                                if ui.button("Set up again").clicked() {
                                    ram = Some(true);
                                }
                            }
                            TaskState::Missing => {
                                if ui.button("Set up RAM access").clicked() {
                                    ram = Some(true);
                                }
                            }
                        }
                    });
                });
                if let Some(install) = ram {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = ui.ctx().clone();
                    let port = st.openrgb_port;
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::openrgb_host::setup_elevated(install, port));
                        ctx.request_repaint();
                    });
                    self.orgb_job = Some(rx);
                }
                if let Some(rx) = &self.orgb_job {
                    if let Ok(r) = rx.try_recv() {
                        self.orgb_job = None;
                        self.orgb_task = None;
                        match r {
                            Ok(m) => {
                                log::info!("OpenRGB RAM access: {m}");
                                // Restart our copy so it picks up (or drops) admin rights.
                                crate::openrgb_host::stop();
                                self.toast(format!("{m} OpenRGB is restarting."), true);
                            }
                            Err(e) => {
                                log::warn!("OpenRGB RAM access: {e}");
                                self.toast(e, false);
                            }
                        }
                    }
                }

                self.panels.show(ui);

                self.wifi.show(ui, bundled, st.openrgb);

                section(ui, "Files", |ui| {
                    let dir = crate::settings::data_dir();
                    ui.label(RichText::new(format!("Settings and log: {}", dir.display())).monospace().size(12.0));
                    if ui.button("Open folder").clicked() {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                });

                if format!("{:?}{:?}{:?}{:?}{:?}", st.animated_backdrop, st.close_to_tray, st.openrgb, st.openrgb_port, st.master_brightness) != before {
                    let mut g = self.settings.lock().unwrap();
                    g.close_to_tray = st.close_to_tray;
                    g.animated_backdrop = st.animated_backdrop;
                    g.openrgb = st.openrgb;
                    g.openrgb_port = st.openrgb_port;
                    g.master_brightness = st.master_brightness;
                    drop(g);
                    self.mark_dirty();
                }
            });
        });
    }

    fn log_tab(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(page_margin(self.top_h, 14)))
            .show(ctx, |ui| {
                let lines = self.logs.lock().unwrap().clone();
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for l in lines {
                            let col = if l.contains(" WARN ") {
                                AMBER
                            } else if l.contains("ERROR") {
                                RED
                            } else {
                                Color32::from_gray(200)
                            };
                            ui.label(RichText::new(l).monospace().size(12.0).color(col));
                        }
                    });
            });
    }

    // ------------------------------------------------------------------
    // Self-test: scripted screenshots of every page (POLYCHROME_SELFTEST=<dir>)
    // ------------------------------------------------------------------

    fn run_selftest(&mut self, ctx: &egui::Context) {
        let Some(st) = self.selftest.as_mut() else {
            return;
        };
        st.frame += 1;
        // Save screenshots that arrived.
        let shots: Vec<_> = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
                .collect()
        });
        for img in shots {
            if let Some(name) = st.pending.take() {
                let path = st.dir.join(format!("{name}.png"));
                match save_png(&path, &img) {
                    Ok(()) => println!("selftest: wrote {}", path.display()),
                    Err(e) => println!("selftest: FAILED to write {}: {e}", path.display()),
                }
            }
        }
        if st.pending.is_some() || !st.inject.is_empty() {
            return;
        }
        let Some(&(at, step)) = st.queue.first() else {
            let _ = std::fs::write(
                st.dir.join("interaction.txt"),
                st.log.join(
                    "
",
                ),
            );
            println!("selftest: done");
            crate::openrgb_host::stop();
            std::process::exit(0);
        };
        if st.frame < at {
            return;
        }
        st.queue.remove(0);
        let mut snap = self.snap.lock().unwrap().clone();
        snap.devices.extend(self.screens.views());
        let pick = |name: &str| {
            snap.devices
                .iter()
                .find(|d| d.desc.name.contains(name))
                .map(|d| d.desc.key.clone())
        };
        match step {
            "overview" => {
                self.tab = Tab::Devices;
                self.selected = None;
            }
            "keyboard" => {
                self.tab = Tab::Devices;
                self.selected = pick("Huntsman");
                self.canvas.sel = self.selected.iter().cloned().collect();
            }
            "aura" => {
                self.selected = pick("Aura");
                self.canvas.sel = self.selected.iter().cloned().collect();
            }
            "edit-aura" => {
                self.selected = pick("Aura");
                self.canvas.sel = self.selected.iter().cloned().collect();
                self.canvas.editing = self.selected.clone();
                // Select the first ARGB header and move it, as a user would.
                let key = self.selected.clone().unwrap_or_default();
                let names: Vec<String> = snap
                    .devices
                    .iter()
                    .find(|d| d.desc.key == key)
                    .map(|d| {
                        d.desc
                            .leds
                            .iter()
                            .skip(8)
                            .take(30)
                            .map(|l| l.name.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let mut st = self.settings.lock().unwrap();
                let dev = st.device(&key);
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    for l in d.desc.leds.iter().skip(8).take(30) {
                        dev.led_pos
                            .insert(l.name.clone(), [l.x + l.w / 2.0 + 2.0, l.y + 0.5 + 1.5]);
                    }
                }
                drop(st);
                self.canvas.sel_leds = names.into_iter().collect();
            }
            "rotate-pump" => {
                self.canvas.editing = None;
                self.canvas.sel_leds.clear();
                self.selected = pick("Kraken");
                let key = self.selected.clone().unwrap_or_default();
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    let mut st = self.settings.lock().unwrap();
                    canvas::rotate_about_centre(&d.desc, st.device(&key), 1);
                }
            }
            "lcd" => {
                self.tab = Tab::Devices;
                self.canvas.editing = None;
                self.canvas.sel.clear();
                self.selected = Some(crate::screens::LCD_KEY.into());
            }
            "zones" => {
                use crate::settings::{EffectKind, Zone, PRESETS};
                self.tab = Tab::Devices;
                self.selected = pick("Huntsman");
                let key = self.selected.clone().unwrap_or_default();
                self.canvas.sel = vec![key.clone()];
                self.canvas.editing = Some(key.clone());
                let wasd: Vec<String> = ["W", "A", "S", "D"].iter().map(|s| s.to_string()).collect();
                let mut st = self.settings.lock().unwrap();
                let dev = st.device(&key);
                dev.fx.set_effect(EffectKind::Wave);
                dev.fx.colors = PRESETS[3].1.to_vec();
                dev.fx.direction = 45.0;
                let mut fx = dev.fx.clone();
                fx.set_effect(EffectKind::Static);
                fx.colors = vec![[255, 30, 0]];
                dev.zones = vec![Zone { name: "WASD".into(), leds: wasd.clone(), fx }];
                drop(st);
                self.canvas.sel_leds = wasd.into_iter().collect();
            }
            "ripple" => {
                use crate::settings::EffectKind;
                // Simulated presses only: keeps the real keyboard hook off.
                crate::inputs::keys::inject((0, 1));
                self.canvas.editing = None;
                self.canvas.sel_leds.clear();
                self.selected = pick("Aura");
                let key = self.selected.clone().unwrap_or_default();
                self.canvas.sel = vec![key.clone()];
                let mut st = self.settings.lock().unwrap();
                for k in snap.devices.iter().map(|d| d.desc.key.clone()).collect::<Vec<_>>() {
                    if k.starts_with("screen:") {
                        continue;
                    }
                    let dev = st.device(&k);
                    dev.zones.clear();
                    dev.fx.set_effect(EffectKind::Ripple);
                    dev.fx.colors = crate::settings::RAINBOW.to_vec();
                    dev.fx.color2 = [0, 0, 30];
                }
            }
            "fans" => {
                use crate::settings::{EffectKind, Header};
                self.selected = pick("Aura");
                let key = self.selected.clone().unwrap_or_default();
                self.canvas.sel = vec![key.clone()];
                let mut st = self.settings.lock().unwrap();
                let dev = st.device(&key);
                dev.headers = vec![Header { product: Some("be quiet! Light Wings 140mm".into()), count: 3, ..Header::new(60, 3) }, Header::new(0, 0), Header::new(30, 0)];
                dev.fx.set_effect(EffectKind::Wheel);
                dev.fx.colors = crate::settings::RAINBOW.to_vec();
                dev.fx.variant = 1;
                dev.fx.spread = 0.3;
                dev.games = crate::settings::GameMode::Off;
            }
            "argb-picker" => {
                // The fans step's board, its header picker open on a search.
                self.tab = Tab::Devices;
                self.canvas.editing = None;
                self.selected = pick("Aura");
                self.canvas.sel = self.selected.iter().cloned().collect();
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("selftest-argb"), true));
            }
            "argb-open" => {
                // Click the picker like a user, then search.
                ctx.data_mut(|d| d.remove::<bool>(egui::Id::new("selftest-argb")));
                if let Some(at) = ctx.data(|d| d.get_temp::<egui::Pos2>(egui::Id::new("selftest-argb-at"))) {
                    click_events(&mut st.inject, at, egui::Modifiers::NONE);
                }
            }
            "background" => {
                // A background around the grid, and the wallpaper switched on.
                ctx.memory_mut(|m| m.close_popup());
                self.tab = Tab::Devices;
                self.show_background(&snap);
                let mut st = self.settings.lock().unwrap();
                st.background.fx.set_effect(crate::settings::EffectKind::Wave);
                st.background.fx.colors = crate::settings::RAINBOW.to_vec();
                st.wallpaper.on = true;
                drop(st);
                self.select_background();
            }
            "bg-wallpaper" => {
                // Put the wallpaper on the background's right edge and grow
                // the background to cover it.
                let mut st = self.settings.lock().unwrap();
                let key = crate::devices::wallpaper::WallpaperCfg::default().key();
                let [x, y, w, _] = st.background.rect;
                st.device(&key).place = Some(crate::layout::Placement { x: x + w + 1.0, y: y + 1.0, rot: 0 });
                st.background.rect[2] = w + 27.0;
                st.background.rect[3] = st.background.rect[3].max(16.0);
                drop(st);
                self.canvas.view = None;
            }
            "wallpaper-panel" => {
                self.selected = pick("Wallpaper");
                self.canvas.sel = self.selected.iter().cloned().collect();
            }
            "argb-type" => {
                st.inject.push_back((egui::Event::Text("be quiet 140".into()), egui::Modifiers::NONE));
            }
            "hwmodes" => {
                self.tab = Tab::Devices;
                self.canvas.editing = None;
                self.selected = pick("AORUS GeForce");
                let key = self.selected.clone().unwrap_or_default();
                self.canvas.sel = vec![key.clone()];
                self.settings.lock().unwrap().device(&key).hw = Some(crate::settings::HwFx { mode: "Color Shift".into(), speed: 0.5, colors: vec![[255, 0, 80], [0, 160, 255]], ..Default::default() });
            }
            "kb-extras" => {
                self.tab = Tab::Devices;
                self.vdev.open = false;
                let mut s = self.settings.lock().unwrap();
                for id in ["razer:0287", "razer:028D", "razer:0226", "aurora:bloody_w60_features", "aurora:logitech_g502_features", "aurora:steelseries_qck_prism_features", "aurora:5led_headset", "aurora:corsair_sabre_features"] {
                    if !s.emulated.iter().any(|e| e == id) {
                        s.emulated.push(id.into());
                    }
                }
            }
            "kb-zoom" => {
                let s = self.settings.lock().unwrap().clone();
                let mut bb = None;
                for d in snap.devices.iter().filter(|d| d.desc.key.starts_with("emu:razer:02") || d.desc.key.starts_with("emu:aurora:")) {
                    bb = Some(crate::layout::union(bb, crate::layout::geom(&d.desc, &s.device_or_default(&d.desc.key)).bbox));
                }
                if let Some(b) = bb {
                    let zoom = (900.0 / (b.2 - b.0)).min(560.0 / (b.3 - b.1));
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(20.0 - b.0 * zoom, 90.0 - b.1 * zoom), zoom });
                }
            }
            "bg-zoom" => {
                // The wallpaper grid, close up, with the background's edge.
                let s = self.settings.lock().unwrap().clone();
                if let Some(d) = snap.devices.iter().find(|d| d.desc.backend == crate::devices::wallpaper::BACKEND) {
                    let b = crate::layout::geom(&d.desc, &s.device_or_default(&d.desc.key)).bbox;
                    let b = (b.0 - 6.0, b.1 - 3.0, b.2 + 4.0, b.3 + 2.0);
                    let zoom = (700.0 / (b.2 - b.0)).min(560.0 / (b.3 - b.1));
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(20.0 - b.0 * zoom, 110.0 - b.1 * zoom), zoom });
                }
            }
            "emu-zoom" => {
                self.vdev.open = false;
                let s = self.settings.lock().unwrap().clone();
                let mut bb = None;
                for d in snap.devices.iter().filter(|d| ["emu:mouse", "emu:mousemat", "emu:headset", "emu:keypad", "emu:chromalink"].contains(&d.desc.key.as_str())) {
                    bb = Some(crate::layout::union(bb, crate::layout::geom(&d.desc, &s.device_or_default(&d.desc.key)).bbox));
                }
                if let Some(b) = bb {
                    let zoom = (680.0 / (b.2 - b.0)).min(520.0 / (b.3 - b.1));
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(30.0 - b.0 * zoom, 90.0 - b.1 * zoom), zoom });
                }
            }
            "ambilight" => {
                self.tab = Tab::Devices;
                self.canvas.node_sel = None;
                let key = crate::devices::skydimo::EMULATED_KEY;
                let mut s = self.settings.lock().unwrap();
                s.emulated = vec!["ambilight".into()];
                s.device(key).fx.set_effect(crate::settings::EffectKind::Visor);
                drop(s);
                self.selected = Some(key.into());
            }
            "ambilight-zoom" => {
                self.selected = Some(crate::devices::skydimo::EMULATED_KEY.into());
                self.settings.lock().unwrap().device(crate::devices::skydimo::EMULATED_KEY).games = GameMode::Off;
                let s = self.settings.lock().unwrap().clone();
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == crate::devices::skydimo::EMULATED_KEY) {
                    let b = crate::layout::geom(&d.desc, &s.device_or_default(&d.desc.key)).bbox;
                    let zoom = (620.0 / (b.2 - b.0)).min(480.0 / (b.3 - b.1));
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(40.0 - b.0 * zoom, 120.0 - b.1 * zoom), zoom });
                }
            }
            "ambilight-edges" => {
                let mut s = self.settings.lock().unwrap();
                let fx = &mut s.device(crate::devices::skydimo::EMULATED_KEY).fx;
                fx.set_effect(crate::settings::EffectKind::Ambient);
                fx.variant = 2;
            }
            "fan-graph" => {
                self.tab = Tab::Devices;
                self.selected = None;
                self.canvas.sel.clear();
                self.canvas.node_sel = None;
                let mut s = self.settings.lock().unwrap();
                s.emulated.clear();
                let cfg = r#"{"FanControl":{"Controls":[
                  {"Identifier":"/lpc/nct6798d/control/0","Enable":true,"NickName":"Front intake","SelectedFanCurve":{"Name":"Linear CASE"}},
                  {"Identifier":"/lpc/nct6798d/control/2","Enable":true,"SelectedFanCurve":{"Name":"Linear CASE"}},
                  {"Identifier":"/lpc/nct6798d/control/3","Enable":true,"SelectedFanCurve":{"Name":"Mix"}}],
                  "FanCurves":[
                  {"Name":"Linear SSD","MinimumTemperature":35,"MaximumTemperature":70,"MinimumFanSpeed":40,"MaximumFanSpeed":80,"SelectedTempSource":{"Identifier":"/nvme/0/temperature/0"}},
                  {"Name":"Linear CASE","MinimumTemperature":35,"MaximumTemperature":70,"MinimumFanSpeed":5,"MaximumFanSpeed":100,"SelectedTempSource":{"Identifier":"/lpc/nct6798d/temperature/1"}},
                  {"Name":"Mix","SelectedFanCurves":[{"Name":"Linear SSD"},{"Name":"Linear CASE"}],"SelectedMixFunction":0},
                  {"Name":"Linear","MinimumTemperature":35,"MaximumTemperature":70,"MinimumFanSpeed":50,"MaximumFanSpeed":80,"SelectedTempSource":{"Identifier":"/intelcpu/0/temperature/1"}}]}}"#;
                if let Ok(imp) = crate::fans::import_fan_control(cfg) {
                    crate::fans::merge(&mut s.fans, imp);
                }
                s.fans.control = true;
                drop(s);
                self.canvas.view = None;
            }
            "fan-wire" => {
                // Drag the CPU temperature onto the unused fan 5: makes a curve for it.
                let find = |p: &canvas::nodes::Port| self.canvas.ports.iter().find(|(q, _)| q == p).map(|(_, w)| *w);
                let a = find(&canvas::nodes::Port::TempOut("/intelcpu/0/temperature/0".into()));
                let b = find(&canvas::nodes::Port::FanIn("/lpc/nct6798d/control/4".into()));
                st.log.push(format!("fan-wire: ports {:?} {:?}", a, b));
                if let (Some(a), Some(b)) = (a, b) {
                    if let (Some(a), Some(b)) = (self.canvas.screen(a.x, a.y), self.canvas.screen(b.x, b.y)) {
                        drag_events(&mut st.inject, a, b, egui::Modifiers::NONE);
                    }
                }
            }
            "check-fan-wire" => {
                let s = self.settings.lock().unwrap();
                st.log.push(format!("check-fan-wire: control/4 -> {:?} (expect \"CPU Package\"), {} curves (expect 5)", s.fans.links.get("/lpc/nct6798d/control/4"), s.fans.curves.len()));
            }
            "refit" => self.canvas.view = None,
            "multi-select" => {
                // Click fan 1, Ctrl-click fan 3 and the keyboard, then drag fan 1:
                // all three should move together.
                let fan = |c: &str| {
                    let p = canvas::nodes::Port::FanIn(format!("/lpc/nct6798d/control/{c}"));
                    self.canvas.ports.iter().find(|(q, _)| *q == p).map(|(_, w)| *w)
                };
                let kb = pick("Huntsman");
                let s = self.settings.lock().unwrap();
                let kb_box = kb.as_ref().and_then(|k| snap.devices.iter().find(|d| &d.desc.key == k)).map(|d| crate::layout::geom(&d.desc, &s.device_or_default(&d.desc.key)).bbox);
                let kb_place = kb.as_ref().and_then(|k| s.device_or_default(k).place);
                drop(s);
                st.memo.clear();
                if let (Some(a), Some(b), Some(bb), Some(pl)) = (fan("0"), fan("2"), kb_box, kb_place) {
                    st.memo.push(("fan0".into(), a.x, a.y));
                    st.memo.push(("fan2".into(), b.x, b.y));
                    st.memo.push(("kb".into(), pl.x, pl.y));
                    let scr = |x: f32, y: f32| self.canvas.screen(x, y);
                    if let (Some(a), Some(b), Some(k)) = (scr(a.x + 2.0, a.y), scr(b.x + 2.0, b.y), scr((bb.0 + bb.2) / 2.0, (bb.1 + bb.3) / 2.0)) {
                        let ctrl = egui::Modifiers::COMMAND;
                        click_events(&mut st.inject, a, egui::Modifiers::NONE);
                        click_events(&mut st.inject, b, ctrl);
                        click_events(&mut st.inject, k, ctrl);
                        drag_events(&mut st.inject, a, a + Vec2::new(0.0, 3.0 * self.canvas.zoom()), egui::Modifiers::NONE);
                    }
                } else {
                    st.log.push("multi-select: FAILED to find fans or keyboard".into());
                }
            }
            "check-multi" | "check-undo" | "check-redo" => {
                let fan = |c: &str| {
                    let p = canvas::nodes::Port::FanIn(format!("/lpc/nct6798d/control/{c}"));
                    self.canvas.ports.iter().find(|(q, _)| *q == p).map(|(_, w)| (w.x, w.y))
                };
                let kb = pick("Huntsman").and_then(|k| self.settings.lock().unwrap().device_or_default(&k).place).map(|p| (p.x, p.y));
                let now = [("fan0", fan("0")), ("fan2", fan("2")), ("kb", kb)];
                let want_dy = if step == "check-undo" { 0.0 } else { 3.0 };
                let moved: Vec<String> = now
                    .iter()
                    .map(|(n, p)| {
                        let m = st.memo.iter().find(|(k, ..)| k == n);
                        match (m, p) {
                            (Some((_, x, y)), Some((px, py))) => format!("{n} dx {:.2} dy {:.2}", px - x, py - y),
                            _ => format!("{n} missing"),
                        }
                    })
                    .collect();
                let ok = now.iter().all(|(n, p)| {
                    let m = st.memo.iter().find(|(k, ..)| k == n);
                    matches!((m, p), (Some((_, x, y)), Some((px, py))) if (px - x).abs() < 0.3 && (py - y - want_dy).abs() < 0.3)
                });
                st.log.push(format!(
                    "{step}: {} (expect dy {want_dy}) selected {} devices + nodes {:?} -> {}",
                    moved.join(", "),
                    self.canvas.sel.len(),
                    self.canvas.nodes_sel,
                    if ok { "ok" } else { "FAILED" }
                ));
            }
            "graphs-on" => {
                self.tab = Tab::Devices;
                self.selected = None;
                self.canvas.sel.clear();
                self.canvas.nodes_sel.clear();
                self.canvas.node_sel = None;
                let kb = pick("Huntsman");
                let hub = format!("d:{}", crate::screens::HUB_KEY);
                let mut s = self.settings.lock().unwrap();
                s.fans.set_charted("t:/intelcpu/0", "/intelcpu/0/temperature/0", true);
                s.fans.set_charted("f:/lpc/nct6798d/control/0", "/lpc/nct6798d/fan/0", true);
                s.fans.set_charted(&hub, "hub/volts", true);
                s.fans.set_charted(&hub, "hub/amps", true);
                if let Some(k) = &kb {
                    let d = s.device(k);
                    d.fx.set_effect(crate::settings::EffectKind::Temperature);
                    d.fx.temp_sensor.clear();
                }
                drop(s);
                self.mark_dirty();
                self.canvas.view = None;
            }
            "graph-merge" => {
                let fs = self.settings.lock().unwrap().fans.clone();
                let of = |sid: &str| fs.charts.iter().find(|c| c.series.iter().any(|x| x == sid)).map(|c| c.id);
                let bx = |id: Option<u32>| id.and_then(|id| self.canvas.chart_boxes.iter().find(|(c, _)| *c == id)).map(|(_, b)| *b);
                match (bx(of("hub/amps")), bx(of("hub/volts"))) {
                    (Some(a), Some(b)) => {
                        let scr = |b: (f32, f32, f32, f32)| self.canvas.screen((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
                        if let (Some(pa), Some(pb)) = (scr(a), scr(b)) {
                            drag_events(&mut st.inject, pa, pb, egui::Modifiers::NONE);
                        }
                    }
                    _ => st.log.push(format!("graph-merge: FAILED to find the hub graphs ({} boxes)", self.canvas.chart_boxes.len())),
                }
            }
            "check-merge" => {
                let fs = self.settings.lock().unwrap().fans.clone();
                let both = fs.charts.iter().any(|c| c.series.iter().any(|x| x == "hub/volts") && c.series.iter().any(|x| x == "hub/amps"));
                let tf = crate::sensors::default_temp(&crate::sensors::state().hw);
                st.log.push(format!(
                    "check-merge: {} graphs {:?}; temperature effect follows {:?} -> {}",
                    fs.charts.len(),
                    fs.charts.iter().map(|c| (c.id, c.series.clone(), c.attached)).collect::<Vec<_>>(),
                    tf,
                    if both && fs.charts.len() == 3 && tf.is_some() { "ok" } else { "FAILED" }
                ));
            }
            "graph-zoom" => {
                if let Some((_, b)) = self.canvas.chart_boxes.iter().find(|(id, _)| *id == 1) {
                    let zoom = 38.0;
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(60.0 - b.0 * zoom, 120.0 - (b.1 - 4.0) * zoom), zoom });
                }
            }
            "tempfx-panel" => {
                self.canvas.node_sel = None;
                self.canvas.nodes_sel.clear();
                self.selected = pick("Huntsman");
                self.canvas.sel = self.selected.iter().cloned().collect();
            }
            "undo-key" | "redo-key" => {
                let m = if step == "undo-key" { egui::Modifiers::COMMAND } else { egui::Modifiers::COMMAND | egui::Modifiers::SHIFT };
                for pressed in [true, false] {
                    st.inject.push_back((egui::Event::Key { key: egui::Key::Z, physical_key: None, pressed, repeat: false, modifiers: m }, m));
                }
            }
            "curve-zoom" => {
                self.canvas.node_sel = None;
                let p = canvas::nodes::Port::CurveIn("Linear CASE".into());
                if let Some((_, w)) = self.canvas.ports.iter().find(|(q, _)| *q == p) {
                    let zoom = 34.0;
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(60.0 - w.x * zoom, 140.0 - (w.y - 0.75) * zoom), zoom });
                }
            }
            "mb-zoom" => {
                let s = self.settings.lock().unwrap().clone();
                if let Some(d) = snap.devices.iter().find(|d| d.desc.name.contains("Aura")) {
                    let b = crate::layout::geom(&d.desc, &s.device_or_default(&d.desc.key)).bbox;
                    let zoom = 34.0;
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(40.0 - b.0 * zoom, 130.0 - b.1 * zoom), zoom });
                }
            }
            "fan-spin" => {
                self.canvas.node_sel = None;
                if let Some((_, w)) = self.canvas.ports.iter().find(|(p, _)| matches!(p, canvas::nodes::Port::FanIn(_))) {
                    let zoom = 40.0;
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(60.0 - w.x * zoom, 140.0 - w.y * zoom), zoom });
                }
            }
            "fan-zoom" => {
                self.canvas.node_sel = None;
                if let Some((_, w)) = self.canvas.ports.iter().find(|(p, _)| matches!(p, canvas::nodes::Port::TempOut(_))) {
                    let zoom = 30.0;
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(40.0 - (w.x - 10.5) * zoom, 110.0 - (w.y - 2.5) * zoom), zoom });
                }
            }
            "curved" => {
                // A Curved curve, its card close up and its panel.
                self.canvas.bg_sel = false;
                self.selected = None;
                self.canvas.sel.clear();
                let mut st = self.settings.lock().unwrap();
                let at = st.fans.nodes.get("c:Linear CASE").copied();
                if let Some(c) = st.fans.curves.iter_mut().find(|c| c.name == "Linear CASE") {
                    c.kind = crate::fans::CurveKind::Graph { source: c.kind.source().unwrap_or("").to_string(), points: vec![[30.0, 20.0], [45.0, 30.0], [60.0, 70.0], [75.0, 100.0]], smooth: true };
                }
                drop(st);
                self.canvas.node_sel = Some(canvas::nodes::NodeSel::Curve("Linear CASE".into()));
                if let Some([x, y]) = at {
                    let zoom = 40.0;
                    self.canvas.view = Some(canvas::View { offset: Vec2::new(120.0 - (x - 1.0) * zoom, 140.0 - (y - 1.0) * zoom), zoom });
                }
            }
            "fan-curve" => {
                self.canvas.node_sel = Some(canvas::nodes::NodeSel::Curve("Linear CASE".into()));
            }
            "emulator" => {
                self.tab = Tab::Devices;
                self.selected = None;
                self.canvas.sel.clear();
                self.vdev = Default::default();
                self.vdev.open = true;
                let mut s = self.settings.lock().unwrap();
                s.emulated = crate::devices::demo::VIRTUAL.iter().map(|d| d.id.to_string()).collect();
            }
            "vdev-hardware" => {
                self.vdev.view = virtual_ui::View::Hardware;
            }
            "vdev-search" => {
                self.vdev.view = virtual_ui::View::Category("Mice");
                self.vdev.search = "basilisk".into();
            }
            "vdev-screens" => {
                self.tab = Tab::Devices;
                self.vdev = Default::default();
                self.vdev.open = true;
                self.vdev.view = virtual_ui::View::Category("Screens");
                let mut s = self.settings.lock().unwrap();
                for id in ["screen:nzxt-kraken-elite-2024-screen", "screen:deepcool-ak620-digital", "orgb:Sony DualSense", "wifi:nanoleaf", "fusiongpu"] {
                    if !s.emulated.iter().any(|e| e == id) {
                        s.emulated.push(id.into());
                    }
                }
            }
            "vdev-gpus" => {
                self.vdev.view = virtual_ui::View::Category("Graphics cards");
            }
            "settings-screens" => {
                self.vdev.open = false;
                self.tab = Tab::Settings;
            }
            "check-vdev-all" => {
                use crate::devices::demo;
                let views = crate::panels::views();
                let screens: Vec<String> = views.iter().filter(|v| v.key.starts_with("panel:virtual:")).map(|v| format!("{} ({})", v.name, v.status)).collect();
                let live: Vec<String> = self.snap.lock().unwrap().devices.iter().filter(|d| ["emu:orgb:", "emu:wifi:", "emu:fusiongpu"].iter().any(|p| d.desc.key.starts_with(p))).map(|d| format!("{} ({} LEDs)", d.desc.name, d.desc.leds.len())).collect();
                let per_cat: Vec<String> = demo::CATEGORIES.iter().map(|c| format!("{c} {}", demo::hardware().iter().filter(|e| e.category == *c).count())).collect();
                st.log.push(format!("check-vdev-all: {} catalogue devices [{}]; virtual screens {screens:?}; devices {live:?}", demo::hardware().len(), per_cat.join(", ")));
            }
            "check-vdev" => {
                use crate::devices::demo;
                let mice: Vec<_> = demo::hardware().iter().filter(|e| e.category == "Mice" && demo::matches(e, "basilisk")).collect();
                let all = demo::hardware().iter().filter(|e| demo::matches(e, "basilisk")).count();
                let shown = ctx.memory(|m| m.area_rect(egui::Id::new("new-virtual-device")).is_some());
                st.log.push(format!("check-vdev: window shown {shown}, {} Basilisk mice of {all} Basilisk devices, {} catalogue devices", mice.len(), demo::hardware().len()));
            }
            "press" => {
                crate::inputs::keys::inject((3, 3));
                crate::inputs::keys::inject((2, 9));
            }
            "hubscreen" => {
                self.tab = Tab::Devices;
                self.selected = Some(crate::screens::HUB_KEY.into());
            }
            "pump" => {
                self.selected = pick("Kraken");
                let key = self.selected.clone().unwrap_or_default();
                self.settings.lock().unwrap().device(&key).games = GameMode::Off;
            }
            "drag-kraken" => {
                self.tab = Tab::Devices;
                self.canvas.editing = None;
                self.selected = None;
                self.canvas.sel.clear();
                let key = pick("Kraken").unwrap_or_default();
                let s = self.settings.lock().unwrap().device_or_default(&key);
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    let g = crate::layout::geom(&d.desc, &s);
                    let c = ((g.bbox.0 + g.bbox.2) / 2.0, (g.bbox.1 + g.bbox.3) / 2.0);
                    if let Some(p0) = self.canvas.screen(c.0, c.1) {
                        let z = self.canvas.zoom();
                        st.log.push(format!("drag-kraken: before {:?}", s.place));
                        drag_events(
                            &mut st.inject,
                            p0,
                            p0 + Vec2::new(4.0 * z, 2.0 * z),
                            egui::Modifiers::NONE,
                        );
                    }
                }
            }
            "check-drag" => {
                let key = pick("Kraken").unwrap_or_default();
                let p = self.settings.lock().unwrap().device_or_default(&key).place;
                st.log.push(format!(
                    "check-drag: after {p:?} (expect +4, +2) selected={:?}",
                    self.selected.as_deref() == Some(key.as_str())
                ));
            }
            "marquee-aura" => {
                let key = pick("Aura").unwrap_or_default();
                self.selected = Some(key.clone());
                self.canvas.sel = vec![key.clone()];
                self.canvas.editing = Some(key.clone());
                self.canvas.tool = canvas::Tool::Select;
                self.canvas.sel_leds.clear();
                let s = {
                    let mut all = self.settings.lock().unwrap();
                    all.device(&key).led_pos.clear();
                    all.device_or_default(&key)
                };
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    let g = crate::layout::geom(&d.desc, &s);
                    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                    for i in 0..8 {
                        let ((x, y), (w, h)) = (g.centres[i], g.sizes[i]);
                        b = (
                            b.0.min(x - w / 2.0),
                            b.1.min(y - h / 2.0),
                            b.2.max(x + w / 2.0),
                            b.3.max(y + h / 2.0),
                        );
                    }
                    if let (Some(a), Some(e)) = (
                        self.canvas.screen(b.0 - 0.3, b.1 - 0.3),
                        self.canvas.screen(b.2 + 0.05, b.3 + 0.05),
                    ) {
                        drag_events(&mut st.inject, a, e, egui::Modifiers::NONE);
                    }
                }
            }
            "check-marquee" => {
                st.log.push(format!(
                    "check-marquee: {} LEDs selected (expect 8)",
                    self.canvas.sel_leds.len()
                ));
            }
            "ctrl-click" => {
                let key = pick("Aura").unwrap_or_default();
                let s = self.settings.lock().unwrap().device_or_default(&key);
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    let g = crate::layout::geom(&d.desc, &s);
                    if let Some(p) = self.canvas.screen(g.centres[0].0, g.centres[0].1) {
                        let ctrl = egui::Modifiers {
                            ctrl: true,
                            command: true,
                            ..Default::default()
                        };
                        click_events(&mut st.inject, p, ctrl);
                    }
                    st.log
                        .push(format!("ctrl-click: toggling {}", d.desc.leds[0].name));
                }
            }
            "check-ctrl" => {
                let key = pick("Aura").unwrap_or_default();
                let first = snap
                    .devices
                    .iter()
                    .find(|d| d.desc.key == key)
                    .map(|d| d.desc.leds[0].name.clone())
                    .unwrap_or_default();
                st.log.push(format!(
                    "check-ctrl: {} selected (expect 7), first still selected: {} (expect false)",
                    self.canvas.sel_leds.len(),
                    self.canvas.sel_leds.contains(&first)
                ));
            }
            "drag-leds" => {
                let key = pick("Aura").unwrap_or_default();
                let s = self.settings.lock().unwrap().device_or_default(&key);
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    let g = crate::layout::geom(&d.desc, &s);
                    if let Some(p) = self.canvas.screen(g.centres[1].0, g.centres[1].1) {
                        let z = self.canvas.zoom();
                        drag_events(
                            &mut st.inject,
                            p,
                            p + Vec2::new(2.0 * z, 0.0),
                            egui::Modifiers::NONE,
                        );
                    }
                }
            }
            "check-leds" => {
                let key = pick("Aura").unwrap_or_default();
                let s = self.settings.lock().unwrap().device_or_default(&key);
                if let Some(d) = snap.devices.iter().find(|d| d.desc.key == key) {
                    let l = &d.desc.leds[1];
                    let moved = s
                        .led_pos
                        .get(&l.name)
                        .map(|p| (p[0] - (l.x + l.w / 2.0), p[1] - (l.y + 0.5)));
                    st.log.push(format!("check-leds: {} LEDs moved (expect 7), {} moved by {moved:?} (expect (2.0, 0.0)), first unmoved: {}", s.led_pos.len(), l.name, !s.led_pos.contains_key(&d.desc.leds[0].name)));
                }
            }
            "games" => self.tab = Tab::Games,
            "games-wrappers" => {
                self.tab = Tab::Games;
                self.scroll_wrappers = true;
            }
            "settings" => self.tab = Tab::Settings,
            shot => {
                st.pending = Some(shot.trim_start_matches("shot:").to_string());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
        }
    }
}

fn save_png(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(f),
        img.size[0] as u32,
        img.size[1] as u32,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let data: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
    w.write_image_data(&data).map_err(|e| e.to_string())
}

// ----------------------------------------------------------------------
// Widgets
// ----------------------------------------------------------------------

fn pill(ui: &mut egui::Ui, label: &str, color: Color32, tip: &str) {
    egui::Frame::new()
        .fill(GLASS_CARD)
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                dot(ui, color);
                ui.label(
                    RichText::new(label)
                        .size(12.5)
                        .color(Color32::from_gray(220)),
                );
            });
        })
        .response
        .on_hover_text(tip);
}

fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(6.0);
    glass::frame(ui, glass::Glass::card(12.0), 14, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .size(15.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.add_space(2.0);
            body(ui);
        });
}

fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = Vec2::new(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = Color32::from_gray(70).lerp_to_gamma(ACCENT, t);
    ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    resp
}

fn color_row(ui: &mut egui::Ui, c: &mut [u8; 3]) {
    ui.horizontal(|ui| {
        egui::color_picker::color_edit_button_srgb(ui, c);
        for p in [
            [255, 0, 0],
            [255, 120, 0],
            [255, 220, 0],
            [0, 255, 80],
            [0, 200, 255],
            [40, 60, 255],
            [170, 0, 255],
            [255, 0, 150],
            [255, 255, 255],
        ] {
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
            ui.painter().rect_filled(
                r,
                CornerRadius::same(4),
                Color32::from_rgb(p[0], p[1], p[2]),
            );
            if *c == p {
                ui.painter().rect_stroke(
                    r.expand(2.0),
                    CornerRadius::same(5),
                    Stroke::new(1.5_f32, Color32::WHITE),
                    StrokeKind::Outside,
                );
            }
            if resp.clicked() {
                *c = p;
            }
        }
    });
}

/// A small filled status circle (the default fonts have no "●" glyph).
fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// Self-test input: press at `a`, drag to `b` in a few steps, release.
fn drag_events(
    q: &mut std::collections::VecDeque<(egui::Event, egui::Modifiers)>,
    a: egui::Pos2,
    b: egui::Pos2,
    m: egui::Modifiers,
) {
    use egui::{Event, PointerButton};
    q.push_back((Event::PointerMoved(a), m));
    q.push_back((
        Event::PointerButton {
            pos: a,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: m,
        },
        m,
    ));
    for k in 1..=6 {
        q.push_back((Event::PointerMoved(a + (b - a) * (k as f32 / 6.0)), m));
    }
    q.push_back((
        Event::PointerButton {
            pos: b,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: m,
        },
        m,
    ));
    for _ in 0..3 {
        q.push_back((Event::PointerMoved(b), egui::Modifiers::NONE));
    }
}

/// Self-test input: a single click at `a`.
fn click_events(
    q: &mut std::collections::VecDeque<(egui::Event, egui::Modifiers)>,
    a: egui::Pos2,
    m: egui::Modifiers,
) {
    use egui::{Event, PointerButton};
    q.push_back((Event::PointerMoved(a), m));
    q.push_back((
        Event::PointerButton {
            pos: a,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: m,
        },
        m,
    ));
    q.push_back((
        Event::PointerButton {
            pos: a,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: m,
        },
        m,
    ));
    for _ in 0..3 {
        q.push_back((Event::PointerMoved(a), egui::Modifiers::NONE));
    }
}

/// The window background behind the glass: a dark base with large, slowly
/// drifting colour blobs taken from the devices' current colours, so the
/// glass has something to bend and the UI echoes the lighting.
fn backdrop(ctx: &egui::Context, snap: &Snapshot, animated: bool) {
    let rect = ctx.screen_rect();
    let p = ctx.layer_painter(egui::LayerId::background());
    p.rect_filled(rect, 0.0, BG);
    if !animated {
        return;
    }
    let t = ctx.input(|i| i.time) as f32;
    let mut cols: Vec<Color32> = snap
        .devices
        .iter()
        .filter(|d| !d.colors.is_empty())
        .map(|d| {
            let n = d.colors.len() as u32;
            let (r, g, b) = d.colors.iter().fold((0u32, 0u32, 0u32), |a, c| {
                (a.0 + c.r as u32, a.1 + c.g as u32, a.2 + c.b as u32)
            });
            Color32::from_rgb((r / n) as u8, (g / n) as u8, (b / n) as u8)
        })
        .filter(|c| c.r() as u16 + c.g() as u16 + c.b() as u16 > 40)
        .collect();
    if cols.is_empty() {
        cols = vec![
            Color32::from_rgb(0x44, 0xD6, 0x9A),
            Color32::from_rgb(0x5B, 0x6C, 0xFF),
            Color32::from_rgb(0xC0, 0x4C, 0xE0),
        ];
    }
    let n = cols.len().clamp(3, 6);
    let size = rect.size();
    for k in 0..n {
        let c = cols[k % cols.len()];
        let f = k as f32 * 1.7;
        let centre = rect.min
            + Vec2::new(
                (0.5 + 0.42 * (t * 0.045 + f).sin()) * size.x,
                (0.5 + 0.40 * (t * 0.037 + f * 1.3).cos()) * size.y,
            );
        let radius = size.x.max(size.y) * (0.32 + 0.06 * (t * 0.05 + f).sin());
        soft_blob(&p, centre, radius, c, 0.30);
    }
    // Vignette-ish dark wash keeps text contrast even with bright lighting.
    p.rect_filled(rect, 0.0, Color32::from_black_alpha(40));
}

/// A radial gradient disc fading from `c` at `alpha` to transparent.
fn soft_blob(p: &egui::Painter, centre: egui::Pos2, radius: f32, c: Color32, alpha: f32) {
    let mut mesh = egui::Mesh::default();
    let inner = c.linear_multiply(alpha);
    let mid = c.linear_multiply(alpha * 0.35);
    mesh.colored_vertex(centre, inner);
    let seg = 48;
    for ring in [0.5_f32, 1.0] {
        let col = if ring < 1.0 { mid } else { Color32::TRANSPARENT };
        for i in 0..seg {
            let a = i as f32 / seg as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(centre + Vec2::new(a.cos(), a.sin()) * radius * ring, col);
        }
    }
    for i in 0..seg as u32 {
        let j = (i + 1) % seg as u32;
        mesh.add_triangle(0, 1 + i, 1 + j);
        let (a, b) = (1 + i, 1 + j);
        let (c2, d) = (1 + seg as u32 + i, 1 + seg as u32 + j);
        mesh.add_triangle(a, c2, d);
        mesh.add_triangle(a, d, b);
    }
    p.add(mesh);
}

/// Margins for a full-window page under the floating top bar.
fn page_margin(top_h: f32, side: i8) -> egui::Margin {
    egui::Margin {
        left: side,
        right: side,
        top: top_h.clamp(0.0, 127.0) as i8,
        bottom: 16,
    }
}
