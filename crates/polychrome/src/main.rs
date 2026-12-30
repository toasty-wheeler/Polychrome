#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Polychrome: open-source RGB lighting control with a Razer Chroma SDK
//! compatible server, so games with Chroma support light every device.

mod agents;
mod devices;
mod effects;
mod engine;
mod obs;
mod ohm;
mod fans;
mod games;
mod icue_pipe;
mod ghub;
mod gpu_stats;
mod inputs;
mod layout;
mod logbuf;
mod openrgb_host;
mod openrgb_server;
mod panels;
mod pawnio;
mod procs;
mod prof;
mod readings;
mod power;
mod screens;
mod sensors;
mod sdk;
mod settings;
mod system_chroma;
mod tray;
mod ui;
mod wifi_lights;

use chroma_types::{BRIDGE_PORT, REST_PORT};
use eframe::egui;
use std::sync::{Arc, Mutex};

fn env_port(name: &str, default: u16) -> u16 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--system-chroma") {
        // Elevated helper started by the Games tab; no window.
        let action = args.get(i + 1).map(String::as_str).unwrap_or("");
        std::process::exit(system_chroma::cli(
            action,
            args.get(i + 2).map(String::as_str),
        ));
    }
    if let Some(i) = args.iter().position(|a| a == "--lcd-test-gif") {
        std::process::exit(devices::aorus_lcd::test_gif_cli(
            args.get(i + 1).map(String::as_str),
        ));
    }
    if let Some(i) = args.iter().position(|a| a == "--lcd-mode") {
        std::process::exit(devices::aorus_lcd::mode_cli(
            args.get(i + 1).map(String::as_str),
            args.get(i + 2).map(String::as_str),
        ));
    }
    if let Some(i) = args.iter().position(|a| a == "--lcd-probe") {
        std::process::exit(devices::aorus_lcd::probe_cli(
            args.get(i + 1).map(String::as_str),
        ));
    }
    if let Some(i) = args.iter().position(|a| a == "--openrgb-list") {
        std::process::exit(devices::openrgb::list_cli(
            args.get(i + 1).map(String::as_str),
            args.get(i + 2).map(String::as_str),
        ));
    }
    if let Some(i) = args.iter().position(|a| a == "--fusion-test") {
        std::process::exit(devices::fusion_gpu::test_cli(args.get(i + 1).map(String::as_str)));
    }
    if args.iter().any(|a| a == "--kraken-status") {
        std::process::exit(devices::kraken::status_cli());
    }
    if let Some(i) = args.iter().position(|a| a == "--hub-probe") {
        std::process::exit(devices::hmhub::probe_cli(
            args.get(i + 1).map(String::as_str),
        ));
    }
    if let Some(i) = args.iter().position(|a| a == "--sensors-task") {
        std::process::exit(sensors::cli(&args[i + 1..]));
    }
    if let Some(i) = args.iter().position(|a| a == "--openrgb-task") {
        // Elevated helper started by the Settings tab; no window.
        std::process::exit(openrgb_host::cli(&args[i + 1..]));
    }
    let start_hidden = args.iter().any(|a| a == "--tray");
    let selftest = std::env::var_os("POLYCHROME_SELFTEST").map(std::path::PathBuf::from);
    let demo = selftest.is_some() || std::env::var_os("POLYCHROME_DEMO").is_some();
    panels::start(demo);
    if selftest.is_some() {
        unsafe { windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(0x8003) };
    }

    let logs = logbuf::init();
    log::info!(
        "Polychrome {} starting{}",
        env!("CARGO_PKG_VERSION"),
        if demo { " (demo devices)" } else { "" }
    );

    let settings = Arc::new(Mutex::new(settings::Settings::load()));
    let hub: sdk::SharedHub = Arc::new(Mutex::new(sdk::Hub::default()));
    let snap: engine::SharedSnapshot = Arc::new(Mutex::new(engine::Snapshot::default()));
    if args.iter().any(|a| a == "--agents") {
        agents::start(settings.clone(), snap.clone(), demo);
    }

    sdk::start_rest(hub.clone(), env_port("POLYCHROME_REST_PORT", REST_PORT));
    sdk::start_bridge(hub.clone(), env_port("POLYCHROME_BRIDGE_PORT", BRIDGE_PORT));
    icue_pipe::init(hub.clone(), settings.lock().unwrap().icue_pipes && selftest.is_none());
    ghub::start(hub.clone(), env_port("POLYCHROME_GHUB_PORT", ghub::AGENT_PORT));
    openrgb_server::start(hub.clone(), env_port("POLYCHROME_ORGB_SERVER_PORT", openrgb_server::PORT));
    if selftest.is_some() {
        // A fake game so the screenshots show game lighting.
        let mut h = hub.lock().unwrap();
        let id = h.open("Demo Game".into(), sdk::Source::Rest);
        let mut grid = vec![0x401000u32; 132];
        for c in 0..22 {
            let col = chroma_types::Rgb::hue(c as f32 / 22.0).to_colorref();
            for r in 0..6 {
                grid[r * 22 + c] = if (r + c) % 3 == 0 { col } else { 0x200800 };
            }
        }
        h.apply(
            id,
            chroma_types::ChromaKind::Keyboard,
            chroma_types::Frame::Colors(grid),
        );
    }
    engine::spawn(settings.clone(), hub.clone(), snap.clone(), demo);
    sensors::start(settings.clone(), demo);
    power::watch();

    let icon = egui::IconData {
        rgba: tray::icon_rgba(64),
        width: 64,
        height: 64,
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Polychrome")
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([820.0, 520.0])
        .with_icon(Arc::new(icon));
    if selftest.is_some() {
        viewport = viewport.with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let r = eframe::run_native(
        "Polychrome",
        options,
        Box::new(move |cc| {
            ui::style(&cc.egui_ctx);
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    tray::set_hwnd(w.hwnd.get());
                }
            }
            let tray_icon = if demo {
                None
            } else {
                tray::create(cc.egui_ctx.clone())
            };
            let selftest = selftest.map(|dir| {
                let _ = std::fs::create_dir_all(&dir);
                ui::SelfTest {
                    dir,
                    frame: 0,
                    pending: None,
                    inject: Default::default(),
                    log: Vec::new(),
                    memo: Vec::new(),
                    queue: vec![
                        (10, "overview"),
                        (30, "shot:layout"),
                        (31, "keyboard"),
                        (45, "shot:devices-keyboard"),
                        (46, "edit-aura"),
                        (60, "shot:layout-edit"),
                        (61, "rotate-pump"),
                        (63, "aura"),
                        (75, "shot:devices-aura"),
                        (76, "pump"),
                        (90, "shot:devices-pump"),
                        (91, "games"),
                        (100, "shot:games"),
                        (101, "settings"),
                        (110, "shot:settings"),
                        (111, "drag-kraken"),
                        (112, "check-drag"),
                        (113, "marquee-aura"),
                        (114, "check-marquee"),
                        (115, "ctrl-click"),
                        (116, "check-ctrl"),
                        (117, "drag-leds"),
                        (118, "check-leds"),
                        (119, "shot:interaction"),
                        (120, "lcd"),
                        (135, "shot:screen-lcd"),
                        (136, "hubscreen"),
                        (175, "shot:screen-hub"),
                        (176, "zones"),
                        (192, "shot:zones"),
                        (193, "ripple"),
                        (199, "press"),
                        (203, "press"),
                        (207, "shot:ripple"),
                        (208, "fans"),
                        (222, "shot:fans"),
                        (223, "hwmodes"),
                        (237, "shot:hwmodes"),
                        (238, "emulator"),
                        (246, "shot:emulator"),
                        (247, "vdev-hardware"),
                        (252, "shot:vdev-hardware"),
                        (253, "vdev-search"),
                        (260, "check-vdev"),
                        (262, "shot:vdev-search"),
                        (263, "emu-zoom"),
                        (275, "shot:emulated-closeup"),
                        (276, "fan-graph"),
                        (282, "refit"),
                        (292, "shot:fan-graph"),
                        (293, "fan-wire"),
                        (305, "check-fan-wire"),
                        (306, "fan-curve"),
                        (316, "shot:fan-curve"),
                        (317, "fan-zoom"),
                        (327, "shot:fan-closeup"),
                        (328, "curve-zoom"),
                        (338, "shot:curve-card"),
                        (339, "mb-zoom"),
                        (349, "shot:device-temps"),
                        (350, "fan-spin"),
                        (360, "shot:fan-spin"),
                        (361, "refit"),
                        (367, "multi-select"),
                        (369, "check-multi"),
                        (370, "undo-key"),
                        (372, "check-undo"),
                        (373, "redo-key"),
                        (375, "check-redo"),
                        (376, "shot:multi"),
                        (377, "graphs-on"),
                        (382, "shot:graphs"),
                        (383, "graph-merge"),
                        (387, "check-merge"),
                        (388, "shot:graph-merged"),
                        (389, "graph-zoom"),
                        (391, "shot:graph-zoom"),
                        (392, "refit"),
                        (393, "tempfx-panel"),
                        (396, "shot:tempfx"),
                        (397, "ambilight"),
                        (404, "ambilight-zoom"),
                        (410, "ambilight-zoom"),
                        (416, "shot:ambilight"),
                        (417, "ambilight-edges"),
                        (421, "shot:ambilight-edges"),
                        (422, "vdev-screens"),
                        (430, "shot:vdev-screens"),
                        (431, "vdev-gpus"),
                        (436, "shot:vdev-gpus"),
                        (437, "settings-screens"),
                        (452, "check-vdev-all"),
                        (454, "shot:settings-screens"),
                        (455, "kb-extras"),
                        (465, "kb-zoom"),
                        (475, "shot:kb-extras"),
                        (476, "games-wrappers"),
                        (486, "shot:games-wrappers"),
                        (487, "argb-picker"),
                        (507, "argb-open"),
                        (515, "argb-type"),
                        (525, "shot:argb-picker"),
                        (526, "background"),
                        (546, "bg-wallpaper"),
                        (566, "shot:background"),
                        (567, "wallpaper-panel"),
                        (580, "shot:wallpaper-panel"),
                        (581, "bg-zoom"),
                        (590, "shot:bg-zoom"),
                        (591, "curved"),
                        (600, "shot:curved"),
                    ],
                }
            });
            Ok(Box::new(ui::App {
                settings,
                hub,
                snap,
                logs,
                selected: None,
                tab: ui::Tab::Devices,
                dirty_at: None,
                toast: None,
                autostart: tray::autostart_enabled(),
                start_hidden,
                first_frame: true,
                selftest,
                _tray: tray_icon,
                sys_status: None,
                wrap_status: None,
                obs_hint_closed: false,
                scroll_wrappers: false,
                sys_job: None,
                orgb_task: None,
                orgb_job: None,
                canvas: Default::default(),
                history: Default::default(),
                screens: ui::screens_ui::ScreenUi::new(demo),
                top_h: 60.0,
                wifi: Default::default(),
                vdev: Default::default(),
                panels: Default::default(),
            }))
        }),
    );
    panels::stop_all();
    openrgb_host::stop();
    sensors::stop();
    r
}
