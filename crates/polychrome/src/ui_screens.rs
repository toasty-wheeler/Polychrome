//! Screens on the Devices canvas: a live preview box for the AORUS LCD and
//! the HM Hub, and their settings panels (picture upload, modes, overlay,
//! hub album, brightness, and the hub's voltage/current graphs).

use super::*;
use crate::devices::{aorus_lcd as lcd, hmhub, DeviceDesc};
use crate::screens::{self, Fit, HubCmd, LcdCmd, Media, Screens, HUB_KEY, LCD_KEY};
use egui::{Pos2, Rect, TextureHandle};
use std::collections::HashMap;

pub struct ScreenUi {
    pub screens: Screens,
    tex: HashMap<(u64, usize), (TextureHandle, Instant)>,
    pub lcd_fit: Fit,
    pub hub_fit: Fit,
    /// Seconds shown in the power graphs.
    pub window_s: f32,
    hover_t: Option<f32>,
}

impl ScreenUi {
    pub fn new(demo: bool) -> ScreenUi {
        ScreenUi {
            screens: Screens::spawn(demo),
            tex: HashMap::new(),
            lcd_fit: Fit::Fill,
            hub_fit: Fit::Fill,
            window_s: 120.0,
            hover_t: None,
        }
    }

    /// The screens as canvas devices (no LEDs).
    pub fn views(&self) -> Vec<DevView> {
        let st = self.screens.state.lock().unwrap();
        let mut out = Vec::new();
        if let Some(l) = &st.lcd {
            out.push(view(
                LCD_KEY,
                "AORUS LCD Edge View",
                "GIGABYTE",
                Some(l.firmware.clone()),
                None,
                l.error.clone(),
            ));
        }
        if let Some(h) = &st.hub {
            out.push(view(
                HUB_KEY,
                "HM Hub Pro screen",
                "HM",
                h.info.map(|i| i.fw_text()),
                Some(h.port.clone()),
                h.error.clone(),
            ));
        }
        out
    }

    fn frame_tex(&mut self, ctx: &egui::Context, m: &Media, i: usize) -> egui::TextureId {
        let now = Instant::now();
        let e = self.tex.entry((m.version, i)).or_insert_with(|| {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [screens::W as usize, screens::H as usize],
                &m.frames[i],
            );
            (
                ctx.load_texture(
                    format!("screen-{}-{i}", m.version),
                    img,
                    egui::TextureOptions::LINEAR,
                ),
                now,
            )
        });
        e.1 = now;
        e.0.id()
    }

    /// Forget frames not drawn for a while.
    pub fn gc(&mut self) {
        self.tex
            .retain(|_, (_, t)| t.elapsed() < Duration::from_secs(15));
    }

    /// Paint the frame of `m` that is due at time `t`.
    fn paint_media(&mut self, p: &egui::Painter, r: Rect, m: &Media, t: f32) {
        if m.frames.is_empty() {
            return;
        }
        let i = if m.frames.len() > 1 && m.delay_ms > 0 {
            ((t * 1000.0) as u64 / m.delay_ms as u64) as usize % m.frames.len()
        } else {
            0
        };
        let id = self.frame_tex(p.ctx(), m, i);
        p.image(
            id,
            r,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    /// Draw what the screen is showing into `r` (the canvas box).
    pub fn paint(&mut self, p: &egui::Painter, key: &str, r: Rect, alpha: f32) {
        let t = self.screens.t0.elapsed().as_secs_f32();
        p.rect_filled(r, CornerRadius::same(4), Color32::BLACK);
        let st = self.screens.state.clone();
        let st = st.lock().unwrap();
        let fs = (r.height() / 9.0).clamp(7.0, 30.0);
        if key == LCD_KEY {
            let Some(l) = &st.lcd else { return };
            if !l.on {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "Screen off",
                    FontId::proportional(fs),
                    MUTED,
                );
                return;
            }
            match (&l.media, l.mode) {
                (Some(m), lcd::MODE_GIF) => {
                    let m = m.clone();
                    self.paint_media(p, r, &m, t);
                }
                _ => builtin(p, r, l.mode, t, fs),
            }
            // Live readings, cycling like the panel does.
            let on: Vec<usize> = (0..8).filter(|&i| l.overlay[i] && i != 6).collect();
            if let (Some(s), false) = (l.stats, on.is_empty()) {
                let i = on[(t / l.interval.max(1) as f32) as usize % on.len()];
                let (val, label) = stat_text(&s, i);
                let card = Rect::from_min_size(
                    r.left_bottom() + Vec2::new(r.width() * 0.04, -r.height() * 0.36),
                    Vec2::new(r.width() * 0.38, r.height() * 0.3),
                );
                p.rect_filled(card, CornerRadius::same(4), Color32::from_black_alpha(150));
                p.text(
                    card.left_top() + Vec2::new(card.width() * 0.07, card.height() * 0.08),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(fs * 0.7),
                    Color32::from_white_alpha(170),
                );
                p.text(
                    card.left_bottom() + Vec2::new(card.width() * 0.07, -card.height() * 0.08),
                    Align2::LEFT_BOTTOM,
                    val,
                    FontId::proportional(fs * 1.35),
                    Color32::WHITE,
                );
            }
            if let Some(j) = &l.job {
                job_bar(p, r, j);
            }
        } else if key == HUB_KEY {
            let Some(h) = &st.hub else { return };
            let page = h.config.map(|c| c.start_page()).unwrap_or(0);
            let last = h.power.back().map(|x| x.1);
            match page {
                1 if !h.album.is_empty() => {
                    let iv = h.config.map(|c| c.slide_interval()).unwrap_or(3).max(1) as f32;
                    let n = h.album.len();
                    let m = h.album[(t / iv) as usize % n].media.clone();
                    self.paint_media(p, r, &m, t);
                }
                1 => {
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Album (empty)",
                        FontId::proportional(fs),
                        MUTED,
                    );
                }
                2 => {
                    let n = 48;
                    for k in 0..n {
                        let x0 = egui::lerp(r.left()..=r.right(), k as f32 / n as f32);
                        let x1 = egui::lerp(r.left()..=r.right(), (k + 1) as f32 / n as f32);
                        let c = Rgb::hue(k as f32 / n as f32);
                        p.rect_filled(
                            Rect::from_x_y_ranges(x0..=x1 + 0.5, r.y_range()),
                            CornerRadius::ZERO,
                            c32(c),
                        );
                    }
                }
                _ => power_page(p, r, last, fs),
            }
            if page != 0 {
                if let Some(pw) = last {
                    let chip = format!("{:.2} V  {:.2} A", pw.volts, pw.total());
                    let pos = r.right_bottom() + Vec2::new(-r.width() * 0.03, -r.height() * 0.05);
                    let g = p.layout_no_wrap(chip, FontId::monospace(fs * 0.8), Color32::WHITE);
                    let bg = Rect::from_min_size(
                        pos - g.size() - Vec2::splat(fs * 0.25),
                        g.size() + Vec2::splat(fs * 0.5),
                    );
                    p.rect_filled(bg, CornerRadius::same(4), Color32::from_black_alpha(160));
                    p.galley(pos - g.size(), g, Color32::WHITE);
                }
            }
            if let Some(j) = &h.job {
                job_bar(p, r, j);
            }
        }
        if alpha < 1.0 {
            p.rect_filled(
                r,
                CornerRadius::same(4),
                Color32::from_black_alpha(((1.0 - alpha) * 255.0) as u8),
            );
        }
    }
}

fn view(
    key: &str,
    name: &str,
    vendor: &str,
    firmware: Option<String>,
    serial: Option<String>,
    error: Option<String>,
) -> DevView {
    DevView {
        desc: Arc::new(DeviceDesc {
            hw_modes: Vec::new(),
            argb_headers: 0,
            key: key.into(),
            name: name.into(),
            vendor: vendor.into(),
            backend: "Screen",
            kind: chroma_types::ChromaKind::ChromaLink,
            leds: Vec::new(),
            firmware,
            serial,
            notes: Vec::new(),
        }),
        colors: Vec::new(),
        source: "Screen".into(),
        error,
    }
}

fn stat_text(s: &crate::gpu_stats::Stats, i: usize) -> (String, &'static str) {
    match i {
        0 => (format!("{}°C", s.temp_c), "GPU TEMP"),
        1 => (format!("{} MHz", s.core_mhz), "CORE CLOCK"),
        2 => (format!("{}%", s.usage_pct), "GPU USAGE"),
        3 => (format!("{}%", s.fan_pct), "FAN"),
        4 => (format!("{} MHz", s.mem_mhz), "VRAM CLOCK"),
        5 => (
            format!("{:.1} GB", s.vram_used_mb as f32 / 1024.0),
            "VRAM USED",
        ),
        6 => ("—".into(), "FPS"),
        _ => (format!("{:.0} W", s.power_w), "POWER"),
    }
}

/// Stand-in for the panel's built-in animations (we don't have their frames).
fn builtin(p: &egui::Painter, r: Rect, mode: u8, t: f32, fs: f32) {
    let name = screens::LCD_MODES
        .iter()
        .find(|(m, _)| *m == mode)
        .map(|(_, n)| *n)
        .unwrap_or("Built-in");
    let base = match mode {
        lcd::MODE_CHIBI => Color32::from_rgb(0xF2, 0x7A, 0x1A),
        lcd::MODE_GIF => Color32::from_gray(60),
        _ => Color32::from_rgb(0xE0, 0x6A, 0x10),
    };
    for k in 0..6 {
        let ph = t * 0.6 + k as f32;
        let c = r.center()
            + Vec2::new(
                ph.sin() * r.width() * 0.3,
                (ph * 1.3).cos() * r.height() * 0.25,
            );
        p.circle_filled(c, r.height() * 0.18, base.linear_multiply(0.12));
    }
    p.text(
        r.center() - Vec2::new(0.0, fs * 0.4),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(fs * 1.3),
        Color32::WHITE,
    );
    p.text(
        r.center() + Vec2::new(0.0, fs * 0.9),
        Align2::CENTER_CENTER,
        if mode == lcd::MODE_GIF {
            "no picture uploaded yet"
        } else {
            "built-in animation"
        },
        FontId::proportional(fs * 0.7),
        MUTED,
    );
}

fn power_page(p: &egui::Painter, r: Rect, last: Option<hmhub::Power>, fs: f32) {
    let Some(pw) = last else {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            "Waiting for readings…",
            FontId::proportional(fs),
            MUTED,
        );
        return;
    };
    let big = FontId::proportional(fs * 2.2);
    p.text(
        r.left_top() + Vec2::new(r.width() * 0.06, r.height() * 0.1),
        Align2::LEFT_TOP,
        format!("{:.2} V", pw.volts),
        big.clone(),
        Color32::from_rgb(0x7C, 0xC8, 0xFF),
    );
    p.text(
        r.left_top() + Vec2::new(r.width() * 0.06, r.height() * 0.42),
        Align2::LEFT_TOP,
        format!("{:.2} A", pw.total()),
        big,
        ACCENT,
    );
    let rows = [
        ("C upper", pw.upper_c),
        ("C lower", pw.lower_c),
        ("USB-A", pw.a_port),
    ];
    for (k, (n, a)) in rows.iter().enumerate() {
        let y = r.top() + r.height() * (0.16 + 0.24 * k as f32);
        p.text(
            Pos2::new(r.left() + r.width() * 0.6, y),
            Align2::LEFT_TOP,
            format!("{n}\n{a:.2} A  {:.1} W", a * pw.volts),
            FontId::proportional(fs * 0.75),
            Color32::from_gray(210),
        );
    }
}

fn job_bar(p: &egui::Painter, r: Rect, j: &screens::Job) {
    let bar = Rect::from_min_size(
        r.left_bottom() - Vec2::new(0.0, 6.0),
        Vec2::new(r.width(), 6.0),
    );
    p.rect_filled(bar, CornerRadius::ZERO, Color32::from_black_alpha(180));
    let mut fill = bar;
    fill.set_width(bar.width() * j.pct.clamp(0.0, 1.0));
    p.rect_filled(fill, CornerRadius::ZERO, ACCENT);
}

fn fmt_secs(s: f32) -> String {
    let s = s.max(0.0) as u32;
    if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

const IMAGE_EXT: &[&str] = &["gif", "png", "jpg", "jpeg", "bmp", "webp"];

pub(super) fn pick_image(title: &str) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Images and GIFs", IMAGE_EXT)
        .set_title(title)
        .pick_file()
}

fn dropped(ui: &egui::Ui) -> Vec<std::path::PathBuf> {
    ui.ctx().input(|i| {
        i.raw
            .dropped_files
            .iter()
            .filter_map(|f| f.path.clone())
            .filter(|p| {
                p.extension()
                    .map(|e| IMAGE_EXT.contains(&e.to_string_lossy().to_ascii_lowercase().as_str()))
                    .unwrap_or(false)
            })
            .collect()
    })
}

fn job_line(ui: &mut egui::Ui, j: &screens::Job) {
    let el = j.started.elapsed().as_secs_f32();
    let left = match j.eta_s {
        Some(eta) => format!("  ·  about {} left", fmt_secs(eta - el)),
        None if j.pct > 0.02 => format!("  ·  about {} left", fmt_secs(el / j.pct - el)),
        None => String::new(),
    };
    ui.label(RichText::new(format!("{}…{left}", j.what)).color(ACCENT));
    ui.add(egui::ProgressBar::new(j.pct.clamp(0.0, 1.0)).desired_height(6.0));
}

fn fit_row(ui: &mut egui::Ui, fit: &mut Fit) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Fit").color(MUTED));
        for f in Fit::ALL {
            ui.selectable_value(fit, f, f.label());
        }
    });
}

fn preview_box(ui: &mut egui::Ui, w: f32) -> (egui::Response, Rect) {
    let size = Vec2::new(w, w * screens::H as f32 / screens::W as f32);
    let (r, resp) = ui.allocate_exact_size(size, Sense::hover());
    (resp, r)
}

impl App {
    pub(super) fn screen_detail(&mut self, ui: &mut egui::Ui, d: &DevView) {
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
                }
            });
        });
        let mut sub = vec![d.desc.vendor.clone()];
        if let Some(f) = &d.desc.firmware {
            sub.push(format!("firmware {f}"));
        }
        if let Some(s) = &d.desc.serial {
            sub.push(s.clone());
        }
        ui.label(RichText::new(sub.join("  ·  ")).color(MUTED));
        ui.add_space(4.0);
        if d.desc.key == LCD_KEY {
            self.lcd_panel(ui);
        } else {
            let list: Vec<(String, String)> = crate::readings::HUB.iter().map(|(id, name, _)| (id.to_string(), name.trim_start_matches("HM Hub · ").to_string())).collect();
            let mut st = self.settings.lock().unwrap();
            let changed = super::canvas::charts::graph_toggles(ui, &mut st.fans, &format!("d:{}", d.desc.key), &list);
            drop(st);
            if changed {
                self.mark_dirty();
            }
            self.hub_panel(ui);
        }
    }

    fn lcd_panel(&mut self, ui: &mut egui::Ui) {
        let sui = &mut self.screens;
        let state = sui.screens.state.clone();
        let w = ui.available_width();
        let (_, r) = preview_box(ui, w);
        sui.paint(ui.painter(), LCD_KEY, r, 1.0);
        let st = state.lock().unwrap();
        let Some(l) = st.lcd.as_ref() else { return };
        if let Some(e) = &l.error {
            ui.label(RichText::new(format!("⚠ {e}")).color(RED));
        }
        if let Some(n) = &l.notice {
            ui.label(RichText::new(n).color(ACCENT));
        }
        if let Some(j) = &l.job {
            job_line(ui, j);
        }
        let busy = l.job.is_some();
        let (mode, on, mut overlay, mut interval) = (l.mode, l.on, l.overlay, l.interval);
        let media_name = l.media_name.clone();
        let pending = l.pending.as_ref().map(|p| {
            (
                p.name.clone(),
                p.media.clone(),
                p.frames,
                p.blob.len(),
                p.eta_s,
                p.note.clone(),
                p.fit,
            )
        });
        drop(st);

        section(ui, "Picture", |ui| {
            ui.label(
                RichText::new(match &media_name {
                    Some(n) => format!("On the panel: {n}"),
                    None => "Nothing uploaded from Polychrome yet.".into(),
                })
                .color(MUTED),
            );
            fit_row(ui, &mut sui.lcd_fit);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new("Choose image or GIF…"))
                    .clicked()
                {
                    if let Some(p) = pick_image("Picture for the graphics card screen") {
                        sui.screens.lcd(LcdCmd::Prepare(p, sui.lcd_fit));
                    }
                }
                ui.label(RichText::new("or drop one here").color(MUTED));
            });
            if !busy {
                if let Some(p) = dropped(ui).into_iter().next() {
                    sui.screens.lcd(LcdCmd::Prepare(p, sui.lcd_fit));
                }
            }
            if let Some((name, media, frames, bytes, eta, note, fit)) = pending {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Ready to send: {name}")).strong());
                let (_, r) = preview_box(ui, (ui.available_width() * 0.6).max(160.0));
                sui.paint_media(
                    ui.painter(),
                    r,
                    &media,
                    sui.screens.t0.elapsed().as_secs_f32(),
                );
                ui.label(
                    RichText::new(format!(
                        "{frames} frame{}  ·  {} KB  ·  takes about {}",
                        if frames == 1 { "" } else { "s" },
                        bytes.div_ceil(1024),
                        fmt_secs(eta)
                    ))
                    .color(MUTED),
                );
                if let Some(n) = note {
                    ui.label(RichText::new(n).color(AMBER));
                }
                if fit != sui.lcd_fit {
                    ui.label(
                        RichText::new("Fit changed: choose the file again to apply it.")
                            .color(MUTED),
                    );
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Upload to the panel"))
                        .clicked()
                    {
                        sui.screens.lcd(LcdCmd::Upload);
                    }
                    if ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked() {
                        sui.screens.lcd(LcdCmd::CancelPending);
                    }
                });
                ui.label(
                    RichText::new("The panel keeps its picture after power-off. Leave the PC alone during the upload; the graphics card's lighting pauses meanwhile.")
                        .small()
                        .color(MUTED),
                );
            }
        });

        section(ui, "Display", |ui| {
            ui.horizontal(|ui| {
                let mut o = on;
                if toggle(ui, &mut o).changed() && !busy {
                    sui.screens.lcd(LcdCmd::Power(o));
                }
                ui.label(RichText::new("Screen on").color(MUTED));
            });
            ui.horizontal_wrapped(|ui| {
                for (m, n) in screens::LCD_MODES {
                    if ui
                        .add_enabled(!busy, egui::Button::new(*n).selected(mode == *m))
                        .clicked()
                        && mode != *m
                    {
                        sui.screens.lcd(LcdCmd::Mode(*m));
                    }
                }
            });
        });

        section(ui, "Live readings", |ui| {
            ui.label(RichText::new("Shown over the picture, one at a time.").color(MUTED));
            let mut changed = false;
            egui::Grid::new("lcd-overlay")
                .num_columns(2)
                .show(ui, |ui| {
                    for (i, n) in screens::OVERLAY_NAMES.iter().enumerate() {
                        changed |= ui.checkbox(&mut overlay[i], *n).changed();
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Each for").color(MUTED));
                changed |= ui
                    .add(egui::Slider::new(&mut interval, 1..=30).suffix(" s"))
                    .drag_stopped();
            });
            if changed && !busy {
                sui.screens.lcd(LcdCmd::Overlay(overlay, interval));
            }
        });
    }

    fn hub_panel(&mut self, ui: &mut egui::Ui) {
        let sui = &mut self.screens;
        let state = sui.screens.state.clone();
        let w = ui.available_width();
        let (_, r) = preview_box(ui, w);
        sui.paint(ui.painter(), HUB_KEY, r, 1.0);
        let now = sui.screens.t0.elapsed().as_secs_f32();
        let st = state.lock().unwrap();
        let Some(h) = st.hub.as_ref() else { return };
        if let Some(e) = &h.error {
            ui.label(RichText::new(format!("⚠ {e}")).color(RED));
        }
        if let Some(n) = &h.notice {
            ui.label(RichText::new(n).color(ACCENT));
        }
        if let Some(j) = &h.job {
            job_line(ui, j);
        }
        let busy = h.job.is_some();

        // ---- Power ----
        section(ui, "Power", |ui| {
            if let Some((_, p)) = h.power.back() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{:.3} V", p.volts))
                            .size(18.0)
                            .color(VOLT),
                    );
                    ui.label(
                        RichText::new(format!("{:.2} A", p.total()))
                            .size(18.0)
                            .color(ACCENT),
                    );
                    ui.label(
                        RichText::new(format!("{:.1} W", p.volts * p.total()))
                            .size(18.0)
                            .color(Color32::WHITE),
                    );
                });
            } else {
                ui.label(RichText::new("Waiting for readings…").color(MUTED));
            }
            ui.horizontal(|ui| {
                for (s, n) in [(60.0, "1 min"), (120.0, "2 min"), (600.0, "10 min")] {
                    ui.selectable_value(&mut sui.window_s, s, n);
                }
                if ui.small_button("Clear").clicked() {
                    sui.screens.hub(HubCmd::ClearPower);
                }
            });
            let hover = graphs(ui, &h.power, now, sui.window_s, sui.hover_t);
            sui.hover_t = hover;
        });

        // ---- Album ----
        let info = h.info;
        let album: Vec<(String, std::sync::Arc<Media>)> = h
            .album
            .iter()
            .map(|a| (a.name.clone(), a.media.clone()))
            .collect();
        let frames = h.album_frames();
        let dirty = h.album_dirty;
        let mut cfg = h.config;
        drop(st);

        section(ui, "Album", |ui| {
            let cap = info.map(|i| i.max_frames());
            ui.label(
                RichText::new(match cap {
                    Some(c) => format!(
                        "{} picture{}, {frames} of {c} frames used",
                        album.len(),
                        if album.len() == 1 { "" } else { "s" }
                    ),
                    None => format!("{} pictures", album.len()),
                })
                .color(MUTED),
            );
            let t = sui.screens.t0.elapsed().as_secs_f32();
            for (i, (name, m)) in album.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (_, r) = preview_box(ui, 96.0);
                    sui.paint_media(ui.painter(), r, m, t);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(name).strong());
                        ui.label(
                            RichText::new(if m.frames.len() > 1 {
                                format!("{} frames · {} ms", m.frames.len(), m.delay_ms)
                            } else {
                                "still".into()
                            })
                            .color(MUTED),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!busy && i > 0, egui::Button::new("▲").small())
                                .clicked()
                            {
                                sui.screens.hub(HubCmd::Move(i, true));
                            }
                            if ui
                                .add_enabled(
                                    !busy && i + 1 < album.len(),
                                    egui::Button::new("▼").small(),
                                )
                                .clicked()
                            {
                                sui.screens.hub(HubCmd::Move(i, false));
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Remove").small())
                                .clicked()
                            {
                                sui.screens.hub(HubCmd::Remove(i));
                            }
                        });
                    });
                });
            }
            fit_row(ui, &mut sui.hub_fit);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new("Add image or GIF…"))
                    .clicked()
                {
                    if let Some(p) = pick_image("Add to the hub's album") {
                        sui.screens.hub(HubCmd::Add(p, sui.hub_fit));
                    }
                }
                ui.label(RichText::new("or drop files here").color(MUTED));
            });
            if !busy {
                for p in dropped(ui) {
                    sui.screens.hub(HubCmd::Add(p, sui.hub_fit));
                }
            }
            if ui
                .add_enabled(!busy && dirty, egui::Button::new("Write album to the hub"))
                .on_hover_text("Replaces the album stored on the hub")
                .clicked()
            {
                sui.screens.hub(HubCmd::Write);
            }
        });

        // ---- Screen settings ----
        section(ui, "Screen", |ui| {
            let Some(c) = cfg.as_mut() else {
                ui.label(RichText::new("Reading the hub's settings…").color(MUTED));
                return;
            };
            let before = *c;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Shows").color(MUTED));
                let mut sp = c.start_page();
                for (v, n) in [(0, "Power"), (1, "Album"), (2, "sRGB test")] {
                    ui.selectable_value(&mut sp, v, n);
                }
                c.set_start_page(sp);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Brightness").color(MUTED));
                let mut b = c.brightness();
                ui.add(egui::Slider::new(&mut b, 1..=30));
                c.set_brightness(b);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Rotation").color(MUTED));
                let mut o = c.orientation();
                for (v, n) in [(0, "0°"), (2, "90°"), (1, "180°"), (3, "270°")] {
                    ui.selectable_value(&mut o, v, n);
                }
                c.set_orientation(o);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Next picture every").color(MUTED));
                let mut s = c.slide_interval();
                ui.add(egui::Slider::new(&mut s, 1..=200).suffix(" s"));
                c.set_slide_interval(s);
            });
            ui.horizontal(|ui| {
                let mut rnd = c.slide_random();
                if toggle(ui, &mut rnd).changed() {
                    c.set_slide_random(rnd);
                }
                ui.label(RichText::new("Shuffle").color(MUTED));
            });
            if *c != before {
                sui.screens.hub(HubCmd::Config(*c));
            }
        });
    }
}

const VOLT: Color32 = Color32::from_rgb(0x7C, 0xC8, 0xFF);

/// Voltage and current over the last `window` seconds; returns the hovered time.
fn graphs(
    ui: &mut egui::Ui,
    data: &std::collections::VecDeque<(f32, hmhub::Power)>,
    now: f32,
    window: f32,
    hover_t: Option<f32>,
) -> Option<f32> {
    let t0 = now - window;
    let pts: Vec<&(f32, hmhub::Power)> = data.iter().filter(|(t, _)| *t >= t0).collect();
    let mut new_hover = None;
    let series_v: Vec<(&str, Color32, fn(&hmhub::Power) -> f32)> = vec![("Bus", VOLT, |p| p.volts)];
    let series_a: Vec<(&str, Color32, fn(&hmhub::Power) -> f32)> = vec![
        ("Total", ACCENT, |p| p.total()),
        ("C upper", Color32::from_rgb(0xF2, 0xB2, 0x3E), |p| {
            p.upper_c
        }),
        ("C lower", Color32::from_rgb(0xD0, 0x7C, 0xF0), |p| {
            p.lower_c
        }),
        ("USB-A", Color32::from_rgb(0xF0, 0x6A, 0x6A), |p| p.a_port),
    ];
    for (title, unit, series, fixed) in [
        ("Voltage", "V", &series_v, Some((4.8_f32, 5.2_f32))),
        ("Current", "A", &series_a, None),
    ] {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong());
            for (n, c, _) in series.iter() {
                if series.len() > 1 {
                    dot(ui, *c);
                    ui.label(RichText::new(*n).small().color(MUTED));
                }
            }
        });
        let (r, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(
            r,
            CornerRadius::same(6),
            Color32::from_rgb(0x16, 0x19, 0x1F),
        );
        let plot = r.shrink2(Vec2::new(8.0, 10.0)).with_min_x(r.left() + 40.0);
        // Value range.
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for (_, pw) in &pts {
            for (_, _, f) in series.iter() {
                lo = lo.min(f(pw));
                hi = hi.max(f(pw));
            }
        }
        if lo > hi {
            (lo, hi) = fixed.unwrap_or((0.0, 1.0));
        }
        if let Some((a, b)) = fixed {
            // At least the a..b band, wider if readings leave it.
            lo = (lo - 0.05).min(a);
            hi = (hi + 0.05).max(b);
        } else {
            lo = 0.0;
            hi = (hi * 1.15).max(0.5);
        }
        let y_of = |v: f32| egui::remap(v, lo..=hi, plot.bottom()..=plot.top());
        let x_of = |t: f32| egui::remap(t, t0..=now, plot.left()..=plot.right());
        for k in 0..=4 {
            let v = egui::lerp(lo..=hi, k as f32 / 4.0);
            let y = y_of(v);
            p.line_segment(
                [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
                Stroke::new(1.0_f32, Color32::from_gray(40)),
            );
            p.text(
                Pos2::new(r.left() + 4.0, y),
                Align2::LEFT_CENTER,
                format!("{v:.2}"),
                FontId::monospace(9.5),
                MUTED,
            );
        }
        for (_, c, f) in series.iter().rev() {
            let line: Vec<Pos2> = pts
                .iter()
                .map(|(t, pw)| Pos2::new(x_of(*t), y_of(f(pw))))
                .collect();
            if line.len() >= 2 {
                p.add(egui::Shape::line(line, Stroke::new(1.6_f32, *c)));
            }
        }
        if let Some(hp) = resp.hover_pos() {
            new_hover = Some(egui::remap(hp.x, plot.left()..=plot.right(), t0..=now));
        }
        if let Some(ht) = hover_t.or(new_hover) {
            if let Some((t, pw)) = pts
                .iter()
                .min_by(|a, b| (a.0 - ht).abs().total_cmp(&(b.0 - ht).abs()))
                .filter(|_| hover_t.is_some() || new_hover.is_some())
            {
                if resp.hovered() || hover_t.is_some() {
                    let x = x_of(*t);
                    p.line_segment(
                        [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
                        Stroke::new(1.0_f32, Color32::from_gray(150)),
                    );
                    let txt: Vec<String> = series
                        .iter()
                        .map(|(n, _, f)| format!("{n} {:.3} {unit}", f(pw)))
                        .collect();
                    let txt = format!("{} ago\n{}", fmt_secs(now - t), txt.join("\n"));
                    let g = p.layout_no_wrap(txt, FontId::monospace(10.5), Color32::WHITE);
                    let left = x + 8.0 + g.size().x > plot.right();
                    let at = if left {
                        Pos2::new(x - 8.0 - g.size().x, plot.top())
                    } else {
                        Pos2::new(x + 8.0, plot.top())
                    };
                    p.rect_filled(
                        Rect::from_min_size(at - Vec2::splat(4.0), g.size() + Vec2::splat(8.0)),
                        CornerRadius::same(4),
                        Color32::from_black_alpha(210),
                    );
                    p.galley(at, g, Color32::WHITE);
                }
            }
        }
        if pts.is_empty() {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "no readings yet",
                FontId::proportional(12.0),
                MUTED,
            );
        }
    }
    new_hover
}
