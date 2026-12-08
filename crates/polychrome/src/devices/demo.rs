//! Fake devices for screenshots and UI tests (`POLYCHROME_DEMO=1`): nothing
//! is sent to real hardware.

use super::{razer, ring, DeviceDesc, Driver, Led, Output};
use chroma_types::ChromaKind;

pub struct Demo;

impl Driver for Demo {
    fn write(&mut self, _out: &Output) -> Result<(), String> {
        Ok(())
    }
}

/// Demo motherboard: its ARGB headers can be resized and reshaped.
struct DemoAura;

impl Driver for DemoAura {
    fn write(&mut self, _out: &Output) -> Result<(), String> {
        Ok(())
    }
    fn resize(&mut self, headers: &[super::aura::HeaderCfg]) -> Option<Vec<Led>> {
        Some(super::aura::board_layout(8, &headers[..3.min(headers.len())]))
    }
}

pub fn devices() -> Vec<(DeviceDesc, Box<dyn Driver>)> {
    let kb = razer::model_for(0x0257);
    let mut out: Vec<(DeviceDesc, Box<dyn Driver>)> = Vec::new();
    let d = |key: &str, name: &str, vendor: &str, backend: &'static str, kind, leds: Vec<Led>| {
        DeviceDesc {
            hw_modes: Vec::new(),
            argb_headers: if name.contains("Aura") { 3 } else { 0 },
            key: key.into(),
            name: name.into(),
            vendor: vendor.into(),
            backend,
            kind,
            leds,
            firmware: Some("v1.0".into()),
            serial: None,
            notes: vec!["Demo device (no hardware).".into()],
        }
    };
    out.push((
        d(
            "demo:kb",
            kb.name,
            "Razer",
            "Demo",
            ChromaKind::Keyboard,
            razer::leds_for(&kb).into_iter().map(|l| l.0).collect(),
        ),
        Box::new(Demo),
    ));
    let mut pump = vec![super::logo(0.0, 0.0)];
    pump.extend(ring("Ring", 8, 0.0, 0.0, 1.8));
    out.push((
        d(
            "demo:pump",
            "NZXT Kraken X (pump)",
            "NZXT",
            "Demo",
            ChromaKind::ChromaLink,
            pump,
        ),
        Box::new(Demo),
    ));
    let board = super::aura::board_layout(8, &[(24, 0); 3]);
    out.push((
        d(
            "demo:aura",
            "ASUS Aura motherboard",
            "ASUS",
            "Demo",
            ChromaKind::ChromaLink,
            board,
        ),
        Box::new(DemoAura),
    ));
    let ram: Vec<Led> = (0..4)
        .flat_map(|s| {
            (0..8).map(move |i| {
                Led::at(
                    format!("DIMM {} · {}", s + 1, i + 1),
                    s as f32 * 1.5,
                    i as f32 * 0.6,
                )
            })
        })
        .collect();
    out.push((
        d(
            "demo:ram",
            "G.Skill Trident Z",
            "G.Skill",
            "Demo",
            ChromaKind::ChromaLink,
            ram,
        ),
        Box::new(Demo),
    ));
    let gpu_names: Vec<String> = (1..=5).map(|i| format!("GPU zone {i}")).collect();
    let mut gpu = d(
        "demo:gpu",
        "Gigabyte AORUS GeForce RTX 3070 Ti MASTER",
        "Gigabyte",
        "Demo",
        ChromaKind::ChromaLink,
        super::openrgb::gpu_layout(&gpu_names, 5),
    );
    gpu.hw_modes = DEMO_MODES
        .iter()
        .map(|n| super::HwMode { name: n.to_string(), has_speed: true, colors_min: 1, colors_max: 3, per_led: false, has_direction: false })
        .collect();
    out.push((gpu, Box::new(Demo)));
    let mut mouse = Led::at("Mouse", 0.0, 0.0);
    mouse.w = 2.0;
    out.push((
        d(
            "demo:mouse",
            "Gravastar mouse",
            "Gravastar",
            "Demo",
            ChromaKind::Mouse,
            vec![mouse],
        ),
        Box::new(Demo),
    ));
    out
}

/// Which list a virtual device is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// The Chroma SDK's device types, as games address them.
    Peripherals,
    /// Hardware Polychrome drives, by category.
    Hardware,
}

/// A built-in virtual device.
pub struct Virtual {
    pub id: &'static str,
    pub label: &'static str,
    pub group: Group,
}

const fn v(id: &'static str, label: &'static str, group: Group) -> Virtual {
    Virtual { id, label, group }
}

/// The built-in virtual devices (older settings may name any of them; the
/// window lists the peripherals and, through `hardware`, the rest).
pub const VIRTUAL: &[Virtual] = &[
    v("keyboard", "Keyboard", Group::Peripherals),
    v("blade", "Blade laptop", Group::Peripherals),
    v("mouse", "Mouse", Group::Peripherals),
    v("mousemat", "Mousemat", Group::Peripherals),
    v("headset", "Headset", Group::Peripherals),
    v("keypad", "Keypad", Group::Peripherals),
    v("chromalink", "Chroma Link", Group::Peripherals),
    v("ambilight", "Ambilight strip", Group::Hardware),
    v("ledstrip", "ARGB LED strip", Group::Hardware),
    v("fanring", "RGB fan", Group::Hardware),
    v("huntsman", "Razer Huntsman Mini", Group::Hardware),
    v("gravastar", "Gravastar mouse", Group::Hardware),
    v("motherboard", "Motherboard", Group::Hardware),
    v("ram", "RAM", Group::Hardware),
    v("gpu", "Graphics card", Group::Hardware),
    v("pump", "AIO pump", Group::Hardware),
    v("gamepad", "Gamepad", Group::Hardware),
    v("speaker", "Speaker", Group::Hardware),
    v("bulb", "Smart bulb", Group::Hardware),
    v("lightpanels", "Light panels", Group::Hardware),
    v("monitorbar", "Monitor light bar", Group::Hardware),
];

/// One device the New virtual device window offers.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Settings id (the device key is `emu:<id>`).
    pub id: String,
    pub name: String,
    /// Hardware category ("" for generic peripherals).
    pub category: &'static str,
    /// Short description (LED count, layout).
    pub detail: String,
    /// Lower-case name and category, for the search.
    hay: String,
}

impl Entry {
    pub fn new(id: String, name: String, category: &'static str, detail: String) -> Entry {
        let hay = format!("{name} {category}").to_lowercase();
        Entry { id, name, category, detail, hay }
    }
}

/// Hardware categories, in the window's order.
pub const CATEGORIES: &[&str] = &[
    "Keyboards",
    "Mice",
    "Mousemats",
    "Headsets",
    "Keypads",
    "Gamepads",
    "Laptops",
    "Speakers & mics",
    "Accessories",
    "Motherboards",
    "RAM",
    "Graphics cards",
    "Coolers & fans",
    "Cases & storage",
    "LED strips & ambilight",
    "Lights",
    "Monitors",
    "Screens",
];

/// The Chroma SDK device types games address.
pub fn peripherals() -> &'static [Entry] {
    static LIST: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        VIRTUAL
            .iter()
            .filter(|d| d.group == Group::Peripherals)
            .map(|d| Entry::new(d.id.into(), d.label.into(), "", leds_detail(d.id)))
            .collect()
    })
}

fn leds_detail(id: &str) -> String {
    emulated(id).map(|(d, _)| format!("{} LEDs", d.leds.len())).unwrap_or_default()
}

/// OpenRGB's devices (name, category), from tools/openrgb-catalogue/gen.pl.
fn openrgb_catalogue() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("openrgb_catalogue.tsv").lines().filter_map(|l| {
        let (name, cat) = l.trim_end_matches('\r').split_once('\t')?;
        let cat = CATEGORIES.iter().find(|c| **c == cat)?;
        Some((name, *cat))
    })
}

/// The built-in layout an OpenRGB device is drawn with: OpenRGB only learns
/// a device's real LEDs from the device itself.
fn openrgb_base(name: &str, category: &str) -> &'static str {
    let n = name.to_lowercase();
    match category {
        "Keyboards" => "keyboard",
        "Laptops" => "blade",
        "Mice" => "mouse",
        "Mousemats" => "mousemat",
        "Headsets" => "headset",
        "Keypads" => "keypad",
        "Gamepads" => "gamepad",
        "Speakers & mics" => "speaker",
        "Motherboards" => "motherboard",
        "RAM" => "ram",
        "Graphics cards" => "gpu",
        "Coolers & fans" if n.contains("fan") => "fanring",
        "Coolers & fans" => "pump",
        "Lights" if n.contains("nanoleaf") => "lightpanels",
        "Lights" if ["govee", "strip", "bar", "kit"].iter().any(|w| n.contains(w)) => "ledstrip",
        "Lights" => "bulb",
        "Monitors" => "monitorbar",
        "Cases & storage" | "LED strips & ambilight" => "ledstrip",
        _ => "chromalink",
    }
}

/// OpenRGB's names for the Wi-Fi lights listed under their own names.
const OPENRGB_WIFI: &[&str] = &["ElgatoKeyLight", "Govee", "KasaSmart", "LIFX", "Nanoleaf", "Philips Hue", "Philips Wiz", "Yeelight"];

/// Wi-Fi light id → layout it is drawn with.
fn wifi_base(kind: crate::wifi_lights::Kind) -> &'static str {
    use crate::wifi_lights::Kind::*;
    match kind {
        Govee | Wled | ElgatoStrip => "ledstrip",
        Nanoleaf => "lightpanels",
        _ => "bulb",
    }
}

fn wifi_kind(id: &str) -> Option<crate::wifi_lights::Kind> {
    crate::wifi_lights::KINDS.into_iter().find(|k| slug(k.label()) == id)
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

/// Every hardware device that can be emulated, by category: every device
/// Polychrome drives itself (Razer, ASUS Aura, NZXT, Gravastar, Skydimo,
/// RGB Fusion, Wi-Fi lights, screens) and every device the bundled OpenRGB
/// names.
pub fn hardware() -> &'static [Entry] {
    static CATALOG: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut v: Vec<Entry> = Vec::new();
        let mut add = |id: String, name: String, category: &'static str| {
            let detail = leds_detail(&id);
            v.push(Entry::new(id, name, category, detail));
        };
        // Razer: the drawn models, OpenRazer's matrix table and its zone table.
        let mut pids: Vec<u16> = razer::MODELS.iter().map(|m| m.pid).collect();
        pids.extend(super::razer_db::DB.iter().map(|e| e.pid));
        pids.extend(super::razer_zones::ZONES.iter().map(|e| e.pid));
        let mut seen = std::collections::HashSet::new();
        for pid in pids {
            if !seen.insert(pid) {
                continue;
            }
            let m = razer::model_for(pid);
            let cat = if m.name.contains("Blade") || m.name.contains("Book") {
                "Laptops"
            } else {
                match m.kind {
                    ChromaKind::Keyboard => "Keyboards",
                    ChromaKind::Mouse => "Mice",
                    ChromaKind::Mousepad => "Mousemats",
                    ChromaKind::Headset => "Headsets",
                    ChromaKind::Keypad => "Keypads",
                    ChromaKind::ChromaLink => "Accessories",
                }
            };
            add(format!("razer:{pid:04X}"), m.name.into(), cat);
        }
        for m in super::razer_headset::MODELS {
            if seen.insert(m.pid) {
                add(format!("rzhs:{:04X}", m.pid), m.name.into(), "Headsets");
            }
        }
        add("gravastar".into(), "Gravastar mouse".into(), "Mice");
        add("motherboard".into(), "ASUS Aura motherboard (3 ARGB headers)".into(), "Motherboards");
        add("ram".into(), "RAM, 4 sticks".into(), "RAM");
        add("gpu".into(), "Graphics card".into(), "Graphics cards");
        add("fusiongpu".into(), "Gigabyte AORUS GeForce RTX 3070 Ti MASTER (RGB Fusion)".into(), "Graphics cards");
        add("pump".into(), "AIO pump (logo + ring)".into(), "Coolers & fans");
        add("kraken".into(), "NZXT Kraken X42 / X52 / X62 / X72".into(), "Coolers & fans");
        add("fanring".into(), "RGB fan".into(), "Coolers & fans");
        add("ledstrip".into(), "ARGB LED strip".into(), "LED strips & ambilight");
        add("ambilight".into(), "Ambilight kit (any layout)".into(), "LED strips & ambilight");
        for (id, l) in super::skydimo::models() {
            add(format!("skydimo:{id}"), format!("Skydimo {id} ({})", l.shape.label().to_lowercase()), "LED strips & ambilight");
        }
        for k in crate::wifi_lights::KINDS {
            add(format!("wifi:{}", slug(k.label())), format!("{} (Wi-Fi)", k.label()), "Lights");
        }
        for l in super::aurora::layouts() {
            // Razer models Polychrome drives itself keep their own entry.
            let razer = razer::MODELS.iter().map(|m| m.name).chain(super::razer_db::DB.iter().map(|e| e.name));
            if razer.into_iter().any(|n| n.eq_ignore_ascii_case(l.name)) {
                continue;
            }
            add(format!("aurora:{}", l.id), l.name.into(), l.category);
        }
        for m in super::monitors::MODELS {
            add(super::monitors::key(m), m.name.into(), "Monitors");
        }
        for m in super::panel::virtual_screen::models() {
            let detail = if m.readouts.is_empty() {
                format!("{} x {}{}", m.w, m.h, if m.round { ", round" } else { "" })
            } else {
                "number display".into()
            };
            v.push(Entry::new(format!("screen:{}", m.id), m.name.clone(), "Screens", detail));
        }
        // OpenRGB: everything it names that isn't listed above already.
        let mut names: std::collections::HashSet<String> = v.iter().map(|e| e.name.to_lowercase()).collect();
        let mut base_leds: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (name, cat) in openrgb_catalogue() {
            if OPENRGB_WIFI.contains(&name) || !names.insert(name.to_lowercase()) {
                continue;
            }
            let base = openrgb_base(name, cat);
            let n = *base_leds.entry(base).or_insert_with(|| emulated(base).map(|(d, _)| d.leds.len()).unwrap_or(0));
            v.push(Entry::new(format!("orgb:{name}"), name.into(), cat, format!("{n} LEDs, generic layout")));
        }
        // Each category alphabetically, categories in CATEGORIES order.
        v.sort_by(|a, b| {
            let ca = CATEGORIES.iter().position(|c| *c == a.category);
            let cb = CATEGORIES.iter().position(|c| *c == b.category);
            ca.cmp(&cb).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        v
    })
}

/// Whether every word of `query` is in the entry's name or category.
pub fn matches(e: &Entry, query: &str) -> bool {
    query.split_whitespace().all(|w| e.hay.contains(&w.to_lowercase()))
}

fn chroma_led(name: impl Into<String>, idx: usize, x: f32, y: f32, shape: super::Shape) -> Led {
    Led { chroma: Some(idx), shape, ..Led::at(name, x, y) }
}

/// One virtual device. Its key is `emu:<id>`; nothing reaches hardware, the
/// device only shows what games and effects send to it.
pub fn emulated(id: &str) -> Option<(DeviceDesc, Box<dyn Driver>)> {
    if let Some(found) = catalogue_device(id) {
        return Some(found);
    }
    use super::Shape;
    let entry = VIRTUAL.iter().find(|d| d.id == id)?;
    let label = entry.label;
    let (kind, vendor, leds): (ChromaKind, &str, Vec<Led>) = match id {
        "keyboard" => {
            let m = razer::model_for(0x024E);
            (ChromaKind::Keyboard, "Razer", razer::leds_for(&m).into_iter().map(|l| l.0).collect())
        }
        "blade" => {
            // A laptop keyboard: the main block of the Chroma keyboard grid.
            let m = razer::model_for(0x024E);
            let v = razer::leds_for(&m)
                .into_iter()
                .map(|l| l.0)
                .filter(|l| l.chroma.is_some_and(|i| (1..=14).contains(&(i % 22))))
                .collect();
            (ChromaKind::Keyboard, "Razer", v)
        }
        "mouse" => {
            // The Chroma mouse grid is 9 x 7; these are the cells Razer mice
            // light. LEDs are small dots placed along the inside of the shell
            // that `layout::body` draws around them (centre x 3, half-width
            // 2.8, from y 0 to 9).
            let dot = |name: String, idx: usize, cx: f32, cy: f32, w: f32| Led {
                w,
                ..chroma_led(name, idx, cx - w / 2.0, cy - 0.5, Shape::Dot)
            };
            let (cx, cy, hw, hh) = (3.0_f32, 4.5_f32, 2.8_f32, 4.5_f32);
            let half = |y: f32| {
                let s = ((y - cy) / hh).clamp(-1.0, 1.0);
                hw * (1.0 - s * s).sqrt() * (1.0 - 0.18 * (-s).max(0.0))
            };
            let mut v = vec![
                dot("Scroll wheel".into(), 2 * 7 + 3, cx, 1.65, 0.55),
                dot("Backlight".into(), 4 * 7 + 3, cx, 4.2, 0.5),
                dot("Logo".into(), 7 * 7 + 3, cx, 6.3, 1.1),
            ];
            for r in 1..=7 {
                let y = 1.5 + (r - 1) as f32 * 1.0;
                let x = half(y) - 0.55;
                v.push(dot(format!("Left side {r}"), r * 7, cx - x, y, 0.5));
                v.push(dot(format!("Right side {r}"), r * 7 + 6, cx + x, y, 0.5));
            }
            for c in 1..=5 {
                v.push(dot(format!("Bottom {c}"), 8 * 7 + c, cx + (c as f32 - 3.0) * 0.55, 8.35, 0.42));
            }
            (ChromaKind::Mouse, "Razer", v)
        }
        "mousemat" => {
            // 15 LEDs: down the right edge, along the bottom, up the left edge.
            let v = (0..15)
                .map(|i| {
                    let (x, y) = match i {
                        0..=4 => (8.0, i as f32 * 1.4),
                        5..=9 => (8.0 - (i - 4) as f32 * 1.6, 6.2),
                        _ => (0.0, 5.6 - (i - 10) as f32 * 1.4),
                    };
                    Led { w: 0.55, ..chroma_led(format!("LED {}", i + 1), i, x + 0.225, y, Shape::Dot) }
                })
                .collect();
            (ChromaKind::Mousepad, "Razer", v)
        }
        "headset" => {
            let v = vec![
                Led { w: 1.4, ..chroma_led("Left ear cup", 0, -0.2, 2.6, Shape::Dot) },
                Led { w: 1.4, ..chroma_led("Right ear cup", 1, 4.8, 2.6, Shape::Dot) },
                Led { w: 0.6, ..chroma_led("Band 1", 2, 1.3, 0.28, Shape::Dot) },
                Led { w: 0.6, ..chroma_led("Band 2", 3, 2.7, -0.2, Shape::Dot) },
                Led { w: 0.6, ..chroma_led("Band 3", 4, 4.1, 0.28, Shape::Dot) },
            ];
            (ChromaKind::Headset, "Razer", v)
        }
        "keypad" => {
            let v = (0..4)
                .flat_map(|r| (0..5).map(move |c| chroma_led(format!("{:02}", r * 5 + c + 1), r * 5 + c, c as f32, r as f32, Shape::Key)))
                .collect();
            (ChromaKind::Keypad, "Razer", v)
        }
        "chromalink" => {
            let mut v = vec![chroma_led("Link 1", 0, 0.0, 0.0, Shape::Logo)];
            for (i, mut l) in ring("Link", 4, 0.0, 0.0, 1.6).into_iter().enumerate() {
                l.name = format!("Link {}", i + 2);
                l.chroma = Some(i + 1);
                v.push(l);
            }
            (ChromaKind::ChromaLink, "Razer", v)
        }
        "motherboard" => (ChromaKind::ChromaLink, "Generic", super::aura::board_layout(8, &[(24, 0); 3])),
        "ram" => {
            let v = (0..4)
                .flat_map(|s| (0..8).map(move |i| Led::at(format!("DIMM {} · {}", s + 1, i + 1), s as f32 * 1.5, i as f32 * 0.6)))
                .collect();
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "gpu" => {
            let names: Vec<String> = (1..=5).map(|i| format!("GPU zone {i}")).collect();
            (ChromaKind::ChromaLink, "Generic", super::openrgb::gpu_layout(&names, 5))
        }
        "pump" => {
            let mut v = vec![super::logo(0.0, 0.0)];
            v.extend(ring("Ring", 8, 0.0, 0.0, 1.8));
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "ambilight" => (ChromaKind::ChromaLink, "Skydimo", super::skydimo::leds(&super::skydimo::preview_layout())),
        "ledstrip" => {
            let v = (0..30)
                .map(|i| Led { w: 0.5, ..Led::at(format!("LED {}", i + 1), i as f32 * 0.7, 0.0) })
                .map(|l| Led { shape: Shape::Dot, ..l })
                .collect();
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "fanring" => (ChromaKind::ChromaLink, "Generic", ring("Fan", 12, 0.0, 0.0, 2.0)),
        "gamepad" => {
            // A light bar across the top and a ring round the home button.
            let mut v: Vec<Led> = (0..6).map(|i| Led { w: 0.5, shape: Shape::Bar, ..Led::at(format!("Light bar {}", i + 1), 1.0 + i as f32 * 0.55, 0.0) }).collect();
            v.extend(ring("Home", 6, 2.6, 2.0, 0.6));
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "speaker" => {
            // Two speakers, each with a ring and an underglow strip.
            let mut v = ring("Left", 8, 0.0, 0.0, 1.2);
            v.extend(ring("Right", 8, 6.0, 0.0, 1.2));
            v.extend((0..8).map(|i| Led { w: 0.5, shape: Shape::Dot, ..Led::at(format!("Base {}", i + 1), 0.6 + i as f32 * 0.6, 1.9) }));
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "bulb" => (ChromaKind::ChromaLink, "Generic", vec![Led { w: 1.6, ..super::logo(0.0, 0.0) }]),
        "lightpanels" => {
            // Nine panels in a honeycomb.
            let v = (0..9)
                .map(|i| {
                    let (r, c) = (i / 3, i % 3);
                    Led { w: 1.3, shape: Shape::Logo, ..Led::at(format!("Panel {}", i + 1), c as f32 * 1.5 + if r == 1 { 0.75 } else { 0.0 }, r as f32 * 1.3) }
                })
                .collect();
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "monitorbar" => {
            let v = (0..24).map(|i| Led { w: 0.4, shape: Shape::Dot, ..Led::at(format!("LED {}", i + 1), i as f32 * 0.45, 0.0) }).collect();
            (ChromaKind::ChromaLink, "Generic", v)
        }
        "huntsman" => {
            let m = razer::model_for(0x0257);
            (ChromaKind::Keyboard, "Razer", razer::leds_for(&m).into_iter().map(|l| l.0).collect())
        }
        "gravastar" => {
            let mut l = Led::at("Mouse", 0.0, 0.0);
            l.w = 2.0;
            (ChromaKind::Mouse, "Gravastar", vec![l])
        }
        _ => return None,
    };
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: if id == "motherboard" { 3 } else { 0 },
        key: format!("emu:{id}"),
        name: match entry.group {
            Group::Peripherals => format!("Virtual {}", label.to_lowercase()),
            Group::Hardware => format!("Virtual {label}"),
        },
        vendor: vendor.into(),
        backend: "Virtual",
        kind,
        leds,
        firmware: None,
        serial: None,
        notes: vec![VIRTUAL_NOTE.into()],
    };
    let driver: Box<dyn Driver> = match id {
        "motherboard" => Box::new(DemoAura),
        "ambilight" => Box::new(super::skydimo::Preview),
        _ => Box::new(Demo),
    };
    Some((desc, driver))
}

/// Catalogue devices that aren't in `VIRTUAL`: Razer models, Kraken
/// headsets, Skydimo models, the NZXT Kraken.
fn catalogue_device(id: &str) -> Option<(DeviceDesc, Box<dyn Driver>)> {
    // Devices drawn with one of the built-in layouts, under their own name.
    let rebadge = |base: &str, name: &str, vendor: &str, extra: Option<&str>| {
        let (mut d, driver) = emulated(base)?;
        d.key = format!("emu:{id}");
        d.name = format!("Virtual {name}");
        d.vendor = vendor.into();
        d.notes.extend(extra.map(String::from));
        Some((d, driver))
    };
    if let Some(name) = id.strip_prefix("orgb:") {
        let (name, cat) = openrgb_catalogue().find(|(n, _)| *n == name)?;
        let vendor = name.split_whitespace().next().unwrap_or("OpenRGB");
        return rebadge(
            openrgb_base(name, cat),
            name,
            vendor,
            Some("Driven through the bundled OpenRGB, which reads the device's real LED layout from it; this one is a generic layout of the same kind."),
        );
    }
    if let Some(k) = id.strip_prefix("wifi:").and_then(wifi_kind) {
        let name = format!("{} (Wi-Fi)", k.label());
        return rebadge(wifi_base(k), &name, k.label().split_whitespace().next().unwrap_or(""), Some("Wi-Fi lights are found on the Wi-Fi lights page and driven through the bundled OpenRGB."));
    }
    if id == "fusiongpu" {
        let (mut d, driver) = rebadge("gpu", "Gigabyte AORUS GeForce RTX 3070 Ti MASTER", "Gigabyte", None)?;
        d.leds = super::fusion_gpu::zone_leds();
        return Some((d, driver));
    }
    let (name, kind, vendor, leds): (String, ChromaKind, &str, Vec<Led>) = if let Some(p) = id.strip_prefix("razer:") {
        let pid = u16::from_str_radix(p, 16).ok()?;
        let m = razer::model_for(pid);
        if m.name == "Razer device" {
            return None;
        }
        (m.name.into(), m.kind, "Razer", razer::leds_for(&m).into_iter().map(|l| l.0).collect())
    } else if let Some(p) = id.strip_prefix("rzhs:") {
        let m = super::razer_headset::model(u16::from_str_radix(p, 16).ok()?)?;
        (m.name.into(), ChromaKind::Headset, "Razer", vec![Led { w: 2.0, ..Led::at("Ear cups", 0.0, 0.0) }])
    } else if let Some(p) = id.strip_prefix("skydimo:") {
        let name = format!("Skydimo {p}");
        let l = super::skydimo::fixed_layout(&name)?;
        (name, ChromaKind::ChromaLink, "Skydimo", super::skydimo::leds(&l))
    } else if let Some(l) = id.strip_prefix("aurora:").and_then(super::aurora::layout) {
        (l.name.into(), super::aurora::kind(l), if l.name.contains("generic") { "Generic" } else { l.name.split_whitespace().next().unwrap_or("") }, super::aurora::leds(l))
    } else if let Some(m) = super::monitors::from_key(id) {
        (m.name.into(), ChromaKind::ChromaLink, m.name.split_whitespace().next().unwrap_or(""), super::monitors::leds(&m))
    } else if id == "kraken" {
        let mut v = vec![super::logo(0.0, 0.0)];
        v.extend(ring("Ring", 8, 0.0, 0.0, 1.8));
        ("NZXT Kraken X".into(), ChromaKind::ChromaLink, "NZXT", v)
    } else {
        return None;
    };
    let desc = DeviceDesc {
        hw_modes: Vec::new(),
        argb_headers: 0,
        key: format!("emu:{id}"),
        name: format!("Virtual {name}"),
        vendor: vendor.into(),
        backend: "Virtual",
        kind,
        leds,
        firmware: None,
        serial: None,
        notes: vec![VIRTUAL_NOTE.into()],
    };
    Some((desc, Box::new(Demo)))
}

const VIRTUAL_NOTE: &str = "Virtual device (New virtual device): it shows what games and effects would send to a real one. Nothing reaches hardware.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalogue_device_builds() {
        let all: Vec<Entry> = peripherals().iter().chain(hardware()).cloned().collect();
        assert!(all.len() > 2000, "{} devices", all.len());
        let ids: std::collections::HashSet<_> = all.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), all.len(), "ids are unique");
        for e in &all {
            if let Some(s) = e.id.strip_prefix("screen:") {
                assert!(super::super::panel::virtual_screen::model(s).is_some(), "{} is not a screen", e.id);
                continue;
            }
            let (d, _) = emulated(&e.id).unwrap_or_else(|| panic!("{} did not build", e.id));
            assert!(!d.leds.is_empty(), "{} has no LEDs", e.id);
            let n = d.kind.len();
            for l in &d.leds {
                if let Some(i) = l.chroma {
                    assert!(i < n, "{}: {} maps to cell {i} of {n}", e.id, l.name);
                }
            }
        }
        for c in CATEGORIES {
            assert!(hardware().iter().any(|e| e.category == *c), "{c} is empty");
        }
        assert!(hardware().iter().all(|e| CATEGORIES.contains(&e.category)));
    }

    #[test]
    fn search_words_in_any_order() {
        let e = Entry::new("x".into(), "Razer Basilisk V3".into(), "Mice", String::new());
        assert!(matches(&e, "basilisk"));
        assert!(matches(&e, "v3 razer"));
        assert!(matches(&e, "mice basil"));
        assert!(!matches(&e, "deathadder"));
        assert!(matches(&e, "  "));
    }

    #[test]
    fn every_virtual_device_builds() {
        for id in VIRTUAL.iter().map(|d| d.id) {
            let (d, _) = emulated(id).unwrap_or_else(|| panic!("{id} did not build"));
            assert!(!d.leds.is_empty(), "{id} has no LEDs");
            let n = d.kind.len();
            for l in &d.leds {
                if let Some(i) = l.chroma {
                    assert!(i < n, "{id}: {} maps to cell {i} of {n}", l.name);
                }
            }
        }
        assert!(emulated("nope").is_none());
    }

}

/// Built-in modes the demo graphics card offers (a mix of common firmware names).
const DEMO_MODES: &[&str] = &[
    "Static", "Breathing", "Flashing", "Dual Flash", "Color Cycle", "Rainbow Wave", "Gradient", "Color Shift",
    "Tricolor", "Chase Fade", "Comet", "Starry Night", "Music", "CPU Temperature",
];

#[cfg(test)]
mod catalogue_tests {
    use super::*;

    #[test]
    fn openrgb_devices_listed_once_with_native_ones_first() {
        let hw = hardware();
        let names: std::collections::HashSet<String> = hw.iter().map(|e| e.name.to_lowercase()).collect();
        assert_eq!(names.len(), hw.len(), "names are unique");
        // Razer's own entry wins over OpenRGB's of the same name.
        assert!(hw.iter().any(|e| e.name == "Razer Huntsman Mini" && e.id.starts_with("razer:")));
        // OpenRGB-only devices are there, in a sensible category.
        let find = |n: &str| hw.iter().find(|e| e.name == n).unwrap_or_else(|| panic!("{n} missing"));
        assert_eq!(find("Logitech G502 HERO Gaming Mouse").category, "Mice");
        assert_eq!(find("Sony DualSense").category, "Gamepads");
        assert_eq!(find("Corsair Vengeance RGB DRAM").category, "RAM");
        assert!(hw.iter().filter(|e| e.category == "Graphics cards").count() > 500);
        assert!(!hw.iter().any(|e| e.id == "orgb:Philips Hue"), "Wi-Fi lights are listed once");
    }
}
