//! Settings → Wi-Fi lights: scan the network, pair Hue/Nanoleaf, add lights
//! by address, and remove them. The lights are driven by the bundled OpenRGB;
//! after a change it is restarted so it picks them up.

use super::*;
use crate::wifi_lights::{self as wifi, Kind, Light, KINDS};
use std::sync::mpsc::Receiver;

enum Action {
    Add,
    Remove,
}

pub struct WifiUi {
    configured: Option<Vec<Light>>,
    scan_job: Option<Receiver<(Vec<Light>, Vec<String>)>>,
    found: Vec<Light>,
    notes: Vec<String>,
    scanned: bool,
    job: Option<(String, Receiver<Result<String, String>>)>,
    add_kind: Kind,
    add_ip: String,
    msg: Option<(String, bool)>,
}

impl Default for WifiUi {
    fn default() -> Self {
        WifiUi {
            configured: None,
            scan_job: None,
            found: Vec::new(),
            notes: Vec::new(),
            scanned: false,
            job: None,
            add_kind: Kind::Govee,
            add_ip: String::new(),
            msg: None,
        }
    }
}

impl WifiUi {
    fn start(&mut self, ctx: &egui::Context, what: String, mut l: Light, action: Action) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let dir = crate::openrgb_host::config_dir();
            let r = match action {
                Action::Add => (|| {
                    wifi::complete(&mut l)?;
                    if !l.paired() {
                        wifi::pair(&mut l)?;
                    }
                    wifi::save(&dir, &l).map_err(|e| format!("Could not save OpenRGB's settings: {e}"))?;
                    Ok(format!("Added {}. OpenRGB is restarting to pick it up.", l.title()))
                })(),
                Action::Remove => wifi::remove(&dir, &l)
                    .map(|_| format!("Removed {}.", l.title()))
                    .map_err(|e| format!("Could not save OpenRGB's settings: {e}")),
            };
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.job = Some((what, rx));
    }

    /// The "Wi-Fi lights" section. `bundled`: Polychrome's own OpenRGB is
    /// there (we can only set up lights in our copy's settings).
    pub fn show(&mut self, ui: &mut egui::Ui, bundled: bool, openrgb_on: bool) {
        section(ui, "Wi-Fi lights", |ui| {
            ui.label("Govee, Philips Hue, Nanoleaf, WLED, Yeelight, WiZ, LIFX, Kasa and Elgato lights on your network, driven through the bundled OpenRGB. They join the device grid like any other device.");
            if !bundled {
                ui.label(RichText::new("Needs the OpenRGB copy that comes with Polychrome. With your own OpenRGB, add them in its Settings → Manual Devices.").color(MUTED).size(12.5));
                return;
            }
            if !openrgb_on {
                ui.label(RichText::new("Turn on \"Use devices from OpenRGB\" above for these to show up.").color(AMBER).size(12.5));
            }
            let ctx = ui.ctx().clone();

            // Finished jobs.
            if let Some(rx) = &self.scan_job {
                if let Ok((found, notes)) = rx.try_recv() {
                    self.found = found;
                    self.notes = notes;
                    self.scanned = true;
                    self.scan_job = None;
                }
            }
            if let Some((_, rx)) = &self.job {
                if let Ok(r) = rx.try_recv() {
                    self.job = None;
                    self.configured = None;
                    if r.is_ok() {
                        crate::openrgb_host::stop(); // the engine starts it again
                    }
                    self.msg = Some(match r {
                        Ok(m) => (m, true),
                        Err(e) => (e, false),
                    });
                }
            }
            let configured = self
                .configured
                .get_or_insert_with(|| wifi::configured(&crate::openrgb_host::config_dir()))
                .clone();
            let busy = self.job.is_some();

            // Lights OpenRGB has.
            ui.add_space(4.0);
            if configured.is_empty() {
                ui.label(RichText::new("No Wi-Fi lights set up yet.").color(MUTED));
            }
            for l in &configured {
                ui.horizontal(|ui| {
                    dot(ui, if l.paired() { ACCENT } else { AMBER });
                    ui.label(l.title());
                    if l.kind == Kind::Wled {
                        ui.label(RichText::new(format!("{} LEDs", l.leds)).color(MUTED).size(12.5));
                    }
                    if ui.add_enabled(!busy, egui::Button::new("Remove")).clicked() {
                        self.start(&ctx, format!("Removing {}", l.title()), l.clone(), Action::Remove);
                    }
                });
            }

            // Scan.
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.scan_job.is_some() {
                    ui.spinner();
                    ui.label("Looking for lights (about 4 seconds)…");
                } else if ui.add_enabled(!busy, egui::Button::new("Scan the network")).clicked() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(wifi::scan(Duration::from_secs(4)));
                        ctx.request_repaint();
                    });
                    self.scan_job = Some(rx);
                    self.msg = None;
                }
            });
            for n in &self.notes {
                ui.label(RichText::new(n).color(AMBER).size(12.5));
            }
            let new: Vec<Light> = self
                .found
                .iter()
                .filter(|f| !configured.iter().any(|c| c.kind == f.kind && c.ip == f.ip))
                .cloned()
                .collect();
            if self.scanned && new.is_empty() {
                ui.label(RichText::new("Nothing new found. Lights that need LAN control turned on in their app (Govee, Yeelight) only answer once it is; you can also add a light by its address below.").color(MUTED).size(12.5));
            }
            for f in new {
                ui.horizontal(|ui| {
                    dot(ui, MUTED);
                    ui.label(f.title());
                    let label = if f.kind.needs_pairing() { "Pair" } else { "Add" };
                    if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                        self.start(&ctx, format!("Adding {}", f.title()), f.clone(), Action::Add);
                    }
                });
                if !f.kind.hint().is_empty() {
                    ui.label(RichText::new(f.kind.hint()).color(MUTED).size(12.0));
                }
            }

            // By address.
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Add by address");
                egui::ComboBox::from_id_salt("wifi_add_kind")
                    .selected_text(self.add_kind.label())
                    .show_ui(ui, |ui| {
                        for k in KINDS {
                            ui.selectable_value(&mut self.add_kind, k, k.label());
                        }
                    });
                ui.add(egui::TextEdit::singleline(&mut self.add_ip).hint_text("192.168.1.50").desired_width(130.0));
                let valid = self.add_ip.trim().parse::<std::net::IpAddr>().is_ok();
                let label = if self.add_kind.needs_pairing() { "Pair and add" } else { "Add" };
                if ui.add_enabled(valid && !busy, egui::Button::new(label)).clicked() {
                    let l = Light::new(self.add_kind, &self.add_ip);
                    self.start(&ctx, format!("Adding {}", l.title()), l, Action::Add);
                }
            });
            if !self.add_kind.hint().is_empty() {
                ui.label(RichText::new(self.add_kind.hint()).color(MUTED).size(12.0));
            }

            if let Some((what, _)) = &self.job {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("{what}…"));
                });
            } else if let Some((m, ok)) = &self.msg {
                ui.label(RichText::new(m).color(if *ok { ACCENT } else { AMBER }));
            }
        });
    }
}
