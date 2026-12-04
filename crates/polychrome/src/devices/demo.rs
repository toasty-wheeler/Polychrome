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

/// A device Virtual device testing can add.
pub struct Virtual {
    pub id: &'static str,
    pub label: &'static str,
    pub group: Group,
    /// Category in the Hardware list ("" for peripherals).
    pub category: &'static str,
}

const fn v(id: &'static str, label: &'static str, group: Group, category: &'static str) -> Virtual {
    Virtual { id, label, group, category }
}

/// Every virtual device, in list order. Hardware categories appear in the
/// order of their first entry.
pub const VIRTUAL: &[Virtual] = &[
    v("keyboard", "Keyboard", Group::Peripherals, ""),
    v("blade", "Blade laptop", Group::Peripherals, ""),
    v("mouse", "Mouse", Group::Peripherals, ""),
    v("mousemat", "Mousemat", Group::Peripherals, ""),
    v("headset", "Headset", Group::Peripherals, ""),
    v("keypad", "Keypad", Group::Peripherals, ""),
    v("chromalink", "Chroma Link", Group::Peripherals, ""),
    v("ambilight", "Ambilight strip", Group::Hardware, "LED"),
    v("ledstrip", "ARGB LED strip", Group::Hardware, "LED"),
    v("fanring", "RGB fan", Group::Hardware, "LED"),
    v("huntsman", "Razer Huntsman Mini", Group::Hardware, "Keyboard"),
    v("gravastar", "Gravastar mouse", Group::Hardware, "Mouse"),
    v("motherboard", "Motherboard", Group::Hardware, "Motherboard"),
    v("ram", "RAM", Group::Hardware, "RAM"),
    v("gpu", "Graphics card", Group::Hardware, "Graphics card"),
    v("pump", "AIO pump", Group::Hardware, "Cooler"),
];

/// Hardware categories, in list order.
pub fn categories() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for d in VIRTUAL.iter().filter(|d| d.group == Group::Hardware) {
        if !out.contains(&d.category) {
            out.push(d.category);
        }
    }
    out
}

fn chroma_led(name: impl Into<String>, idx: usize, x: f32, y: f32, shape: super::Shape) -> Led {
    Led { chroma: Some(idx), shape, ..Led::at(name, x, y) }
}

/// One virtual device. Its key is `emu:<id>`; nothing reaches hardware, the
/// device only shows what games and effects send to it.
pub fn emulated(id: &str) -> Option<(DeviceDesc, Box<dyn Driver>)> {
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
        notes: vec!["Virtual device from Virtual device testing: it shows what games and effects would send to a real one. Nothing reaches hardware.".into()],
    };
    let driver: Box<dyn Driver> = match id {
        "motherboard" => Box::new(DemoAura),
        "ambilight" => Box::new(super::skydimo::Preview),
        _ => Box::new(Demo),
    };
    Some((desc, driver))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn hardware_categories_in_order() {
        assert_eq!(
            categories(),
            ["LED", "Keyboard", "Mouse", "Motherboard", "RAM", "Graphics card", "Cooler"]
        );
        let ids: std::collections::HashSet<_> = VIRTUAL.iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), VIRTUAL.len(), "ids are unique");
    }
}

/// Built-in modes the demo graphics card offers (a mix of common firmware names).
const DEMO_MODES: &[&str] = &[
    "Static", "Breathing", "Flashing", "Dual Flash", "Color Cycle", "Rainbow Wave", "Gradient", "Color Shift",
    "Tricolor", "Chase Fade", "Comet", "Starry Night", "Music", "CPU Temperature",
];
