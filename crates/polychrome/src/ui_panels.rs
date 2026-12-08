//! Settings → Screens: the screens Polychrome fills itself (G19, Lian Li,
//! Turzx, Thermalright, NZXT Kraken, Corsair). Each shows live readings, a
//! picture or GIF, or its own screen; with a live preview.

use super::*;
use crate::panels::{self, Source};
use crate::screens::Fit;
use std::collections::HashMap;

#[derive(Default)]
pub struct PanelsUi {
    tex: HashMap<String, (u64, egui::TextureHandle)>,
    open_readings: Option<String>,
}

impl PanelsUi {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let views = panels::views();
        section(ui, "Screens", |ui| {
            ui.label("Logitech G19, Lian Li (Galahad II LCD, HydroShift II LCD, Uni Fan TL LCD, Universal Screen, Lancool 207 Digital), Turzx, Thermalright Vision, NZXT Kraken Z/Elite, Corsair, SteelSeries Apex OLED, ID-Cooling, ASRock, ASUS (Ryujin III, Strix Glacial, Strix SLC IV), Trofeo, ZMatrices, Lian Li HydroShift II OLED Curved and Mystique screens: each can show live readings, a picture or GIF, or its own screen. DeepCool Digital coolers and cases show CPU and GPU numbers.");
            if views.is_empty() {
                ui.label(RichText::new("No supported screen is plugged in.").color(MUTED));
                return;
            }
            for v in &views {
                ui.add_space(6.0);
                ui.separator();
                self.screen(ui, v);
            }
        });
        // Forget textures of screens that are gone.
        self.tex.retain(|k, _| views.iter().any(|v| &v.key == k));
    }

    fn screen(&mut self, ui: &mut egui::Ui, v: &panels::View) {
        let mut c = panels::cfg(&v.key);
        let before = c.clone();
        let mut on = c.on.unwrap_or(v.default_on);
        ui.horizontal(|ui| {
            if toggle(ui, &mut on).changed() {
                c.on = Some(on);
            }
            ui.label(RichText::new(&v.name).strong());
            if let Some((w, h)) = v.size {
                ui.label(RichText::new(format!("{w}×{h}")).color(MUTED).size(12.0));
            }
            if !v.connected {
                ui.label(RichText::new("unplugged").color(MUTED).size(12.0));
            }
        });
        if !v.status.is_empty() && on {
            ui.horizontal(|ui| {
                dot(ui, if v.ok { ACCENT } else { AMBER });
                ui.label(RichText::new(&v.status).color(if v.ok { MUTED } else { AMBER }).size(12.5));
            });
        }
        if !v.note.is_empty() && (!v.ok || !on || (v.size.is_none() && v.readouts.is_empty())) {
            ui.label(RichText::new(v.note).color(MUTED).size(12.0));
        }
        if !on {
            if c != before {
                panels::set_cfg(&v.key, c);
            }
            return;
        }

        if !v.readouts.is_empty() {
            // A number display: what it shows, and how.
            ui.horizontal(|ui| {
                ui.label("Show");
                let current = if c.readout_cycle {
                    "Each in turn (5 s)".to_string()
                } else {
                    c.readout.filter(|r| v.readouts.contains(r)).unwrap_or(v.readouts[0]).label().to_string()
                };
                egui::ComboBox::from_id_salt(format!("readout-{}", v.key))
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for r in &v.readouts {
                            if ui.selectable_label(!c.readout_cycle && c.readout == Some(*r), r.label()).clicked() {
                                c.readout = Some(*r);
                                c.readout_cycle = false;
                            }
                        }
                        if v.readouts.len() > 1 && ui.selectable_label(c.readout_cycle, "Each in turn (5 s)").clicked() {
                            c.readout_cycle = true;
                        }
                    });
                ui.checkbox(&mut c.fahrenheit, "°F");
                ui.checkbox(&mut c.alarm, "Warn at 90 °C");
            });
            ui.label(RichText::new("Readings come from Polychrome's sensor helper (CPU and graphics card temperature, usage, power and clock).").color(MUTED).size(12.0));
            if c != before {
                panels::set_cfg(&v.key, c);
            }
            return;
        }

        ui.horizontal_top(|ui| {
            // Preview.
            if let Some(p) = &v.preview {
                let e = self.tex.get(&v.key);
                if e.map(|(n, _)| *n != v.preview_n).unwrap_or(true) {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [p.width() as usize, p.height() as usize],
                        p.as_raw(),
                    );
                    let t = ui.ctx().load_texture(format!("panel-{}", v.key), img, egui::TextureOptions::LINEAR);
                    self.tex.insert(v.key.clone(), (v.preview_n, t));
                }
                if let Some((_, t)) = self.tex.get(&v.key) {
                    let s = t.size_vec2();
                    let scale = (160.0 / s.x.max(s.y)).min(1.0);
                    ui.add(egui::Image::new((t.id(), s * scale)));
                }
            }

            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if v.streams || c.source == Source::Readings {
                        ui.radio_value(&mut c.source, Source::Readings, "Live readings");
                    }
                    ui.radio_value(&mut c.source, Source::Picture, "Picture or GIF");
                    if v.has_builtin {
                        ui.radio_value(&mut c.source, Source::Builtin, "Its own screen");
                    }
                });
                if !v.streams {
                    ui.label(RichText::new("This screen stores each picture in its own memory, so it shows pictures and GIFs, not live readings.").color(MUTED).size(12.0));
                }
                let picture = c.source == Source::Picture || (c.source == Source::Readings && c.picture_behind);
                if c.source == Source::Readings && v.streams {
                    ui.horizontal(|ui| {
                        let n = if c.readings.is_empty() { "CPU, GPU and fans".to_string() } else { format!("{} chosen", c.readings.len()) };
                        let open = self.open_readings.as_deref() == Some(v.key.as_str());
                        if ui.button(if open { "Done" } else { "Choose readings" }).clicked() {
                            self.open_readings = if open { None } else { Some(v.key.clone()) };
                        }
                        ui.label(RichText::new(n).color(MUTED).size(12.5));
                        ui.checkbox(&mut c.picture_behind, "Picture behind");
                    });
                    if self.open_readings.as_deref() == Some(v.key.as_str()) {
                        readings_picker(ui, &v.key, &mut c.readings);
                    }
                }
                if picture {
                    ui.horizontal(|ui| {
                        let name = c
                            .picture
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "No picture".into());
                        if ui.button("Choose…").clicked() {
                            if let Some(p) = super::screens_ui::pick_image("Picture or GIF for the screen") {
                                c.picture = Some(p);
                            }
                        }
                        ui.label(RichText::new(name).color(MUTED).size(12.5));
                        egui::ComboBox::from_id_salt(format!("fit-{}", v.key))
                            .selected_text(c.fit.label())
                            .show_ui(ui, |ui| {
                                for f in Fit::ALL {
                                    ui.selectable_value(&mut c.fit, f, f.label());
                                }
                            });
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Brightness");
                    let mut b = c.brightness as f32;
                    if ui.add(egui::Slider::new(&mut b, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
                        c.brightness = b as u8;
                    }
                });
            });
        });
        if c != before {
            panels::set_cfg(&v.key, c);
        }
    }
}

fn readings_picker(ui: &mut egui::Ui, key: &str, chosen: &mut Vec<String>) {
    let all = crate::readings::list();
    if all.is_empty() {
        ui.label(RichText::new("No readings yet. Temperatures and fans appear once the sensor helper runs (Settings → Fans).").color(MUTED).size(12.0));
        return;
    }
    if chosen.is_empty() {
        *chosen = panels::default_ids(&all);
    }
    egui::ScrollArea::vertical()
        .id_salt(format!("readings-{key}"))
        .max_height(180.0)
        .show(ui, |ui| {
            for (id, name, unit, v) in &all {
                let mut on = chosen.contains(id);
                let value = v.map(|v| unit.format(v)).unwrap_or_default();
                if ui.checkbox(&mut on, format!("{name}  {value}")).changed() {
                    if on {
                        chosen.push(id.clone());
                    } else {
                        chosen.retain(|x| x != id);
                    }
                }
            }
        });
    ui.label(RichText::new("Shown in the order picked. Up to 6 fit comfortably.").color(MUTED).size(12.0));
}
