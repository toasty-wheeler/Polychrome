//! Layouts from Project Aurora (MIT, github.com/Aurora-RGB): mice,
//! mousepads and headsets with their LEDs where they sit on the device
//! (tools/aurora-layouts/gen.pl), and Aurora's 62 keyboard models
//! (gen_keyboards.pl), plus Aurora's generic ones. Positions and key ids
//! only, none of Aurora's images.

use super::{Led, Shape};
use chroma_types::ChromaKind;

pub struct Layout {
    pub id: &'static str,
    pub category: &'static str,
    pub name: &'static str,
    /// (name, x, y, w, h) in key units.
    pub leds: Vec<(&'static str, f32, f32, f32, f32)>,
    /// Keyboards: Aurora's key id for each LED (parallel to `leds`).
    pub tags: Vec<u16>,
}

pub fn layouts() -> &'static [Layout] {
    static ALL: std::sync::OnceLock<Vec<Layout>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut out: Vec<Layout> = Vec::new();
        for line in include_str!("aurora_layouts.tsv").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 8 {
                continue;
            }
            let n = |i: usize| f[i].parse::<f32>().unwrap_or(0.0);
            let led = (f[3], n(4), n(5), n(6), n(7));
            match out.last_mut() {
                Some(l) if l.id == f[0] => l.leds.push(led),
                _ => out.push(Layout { id: f[0], category: f[1], name: f[2], leds: vec![led], tags: Vec::new() }),
            }
        }
        // Keyboards (tools/aurora-layouts/gen_keyboards.pl):
        // id, name, Aurora key id, label, x, y, w, h.
        for line in include_str!("aurora_keyboards.tsv").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 8 {
                continue;
            }
            let n = |i: usize| f[i].parse::<f32>().unwrap_or(0.0);
            let tag: u16 = f[2].parse().unwrap_or(0);
            let name = match key_info(tag) {
                Some((_, orgb)) => orgb,
                None if f[3].is_empty() => "Light",
                None => f[3],
            };
            let led = (name, n(4), n(5), n(6), n(7));
            match out.last_mut() {
                Some(l) if l.id == f[0] => {
                    l.leds.push(led);
                    l.tags.push(tag);
                }
                _ => out.push(Layout { id: f[0], category: "Keyboards", name: f[1], leds: vec![led], tags: vec![tag] }),
            }
        }
        out
    })
}

/// Aurora key id -> (USB HID usage or 0, OpenRGB key name).
pub fn key_info(tag: u16) -> Option<(u32, &'static str)> {
    const LETTERS: [(u16, u32, &str); 26] = [
        (39, 0x14, "Q"), (40, 0x1A, "W"), (41, 0x08, "E"), (42, 0x15, "R"), (43, 0x17, "T"),
        (44, 0x1C, "Y"), (45, 0x18, "U"), (46, 0x0C, "I"), (47, 0x12, "O"), (48, 0x13, "P"),
        (60, 0x04, "A"), (61, 0x16, "S"), (62, 0x07, "D"), (63, 0x09, "F"), (64, 0x0A, "G"),
        (65, 0x0B, "H"), (66, 0x0D, "J"), (67, 0x0E, "K"), (68, 0x0F, "L"),
        (78, 0x1D, "Z"), (79, 0x1B, "X"), (80, 0x06, "C"), (81, 0x19, "V"), (82, 0x05, "B"),
        (83, 0x11, "N"), (84, 0x10, "M"),
    ];
    if let Some(&(_, h, n)) = LETTERS.iter().find(|l| l.0 == tag) {
        return Some((h, n));
    }
    const F: [&str; 12] = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];
    const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    const G: [&str; 19] = ["G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8", "G9", "G10", "G11", "G12", "G13", "G14", "G15", "G16", "G17", "G18", "G19"];
    Some(match tag {
        1 => (0x29, "Escape"),
        2..=13 => (0x3A + (tag - 2) as u32, F[(tag - 2) as usize]),
        14 => (0x46, "Print Screen"),
        15 => (0x47, "Scroll Lock"),
        16 => (0x48, "Pause/Break"),
        17 => (0x35, "`"),
        18..=26 => (0x1E + (tag - 18) as u32, DIGITS[(tag - 18) as usize]),
        27 => (0x27, "0"),
        28 => (0x2D, "-"),
        29 => (0x2E, "="),
        30 => (0x2A, "Backspace"),
        31 => (0x49, "Insert"),
        32 => (0x4A, "Home"),
        33 => (0x4B, "Page Up"),
        34 => (0x53, "Num Lock"),
        35 => (0x54, "Number Pad /"),
        36 => (0x55, "Number Pad *"),
        37 => (0x56, "Number Pad -"),
        38 => (0x2B, "Tab"),
        49 => (0x2F, "["),
        50 => (0x30, "]"),
        51 => (0x31, "\\ (ANSI)"),
        52 => (0x4C, "Delete"),
        53 => (0x4D, "End"),
        54 => (0x4E, "Page Down"),
        55 => (0x5F, "Number Pad 7"),
        56 => (0x60, "Number Pad 8"),
        57 => (0x61, "Number Pad 9"),
        58 => (0x57, "Number Pad +"),
        59 => (0x39, "Caps Lock"),
        69 => (0x33, ";"),
        70 => (0x34, "'"),
        71 => (0x32, "#"),
        72 => (0x28, "Enter"),
        73 => (0x5C, "Number Pad 4"),
        74 => (0x5D, "Number Pad 5"),
        75 => (0x5E, "Number Pad 6"),
        76 => (0xE1, "Left Shift"),
        77 => (0x64, "\\ (ISO)"),
        85 => (0x36, ","),
        86 => (0x37, "."),
        87 => (0x38, "/"),
        88 => (0xE5, "Right Shift"),
        89 => (0x52, "Up Arrow"),
        90 => (0x59, "Number Pad 1"),
        91 => (0x5A, "Number Pad 2"),
        92 => (0x5B, "Number Pad 3"),
        93 => (0x58, "Number Pad Enter"),
        94 => (0xE0, "Left Control"),
        95 => (0xE3, "Left Windows"),
        96 => (0xE2, "Left Alt"),
        97 => (0x2C, "Space"),
        98 => (0xE6, "Right Alt"),
        99 => (0xE7, "Right Windows"),
        100 => (0x65, "Menu"),
        101 => (0xE4, "Right Control"),
        102 => (0x50, "Left Arrow"),
        103 => (0x51, "Down Arrow"),
        104 => (0x4F, "Right Arrow"),
        105 => (0x62, "Number Pad 0"),
        106 => (0x63, "Number Pad ."),
        107 => (0, "Right Fn"),
        108..=126 => (0, G[(tag - 108) as usize]),
        128 => (0, "Logo"),
        131 => (0, "Brightness"),
        132 => (0, "Lock"),
        133 => (0, "Media Play/Pause"),
        136 => (0, "Media Stop"),
        137 => (0, "Media Previous"),
        138 => (0, "Media Next"),
        139 => (0, "Media Mute"),
        140 => (0, "Media Volume -"),
        141 => (0, "Media Volume +"),
        171 => (0, "Left Fn"),
        _ => return None,
    })
}

/// Cell on the Chroma 6x22 keyboard grid for an Aurora key id.
pub fn chroma_cell(tag: u16) -> Option<usize> {
    match key_info(tag)? {
        (0, _) => match tag {
            108..=112 => Some((tag - 107) as usize * 22), // G1-G5: the macro column
            128 => Some(20),                              // logo
            _ => None,
        },
        (hid, _) => chroma_types::keys::by_hid(hid).map(|k| k.row * 22 + k.col),
    }
}

/// The keyboard layout for an OpenRGB controller name: the layout whose
/// name's words all appear in it, the most specific one if several do.
pub fn keyboard_for(controller: &str) -> Option<&'static Layout> {
    let words = |s: &str| -> Vec<String> {
        s.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect()
    };
    let have = words(controller);
    layouts()
        .iter()
        .filter(|l| l.category == "Keyboards" && !l.name.contains("generic") && !l.name.contains("laptop") && !l.name.contains(" + "))
        .filter(|l| words(l.name).iter().all(|w| have.contains(w)))
        .max_by_key(|l| words(l.name).len())
}

/// Move an OpenRGB keyboard's keys to where `layout` has them (keys it
/// doesn't list keep their place) and pin every named key to its Chroma cell.
pub fn apply_keyboard(layout: &Layout, leds: &mut [Led]) -> usize {
    let mut moved = 0;
    for l in leds.iter_mut() {
        let bare = l.name.strip_prefix("Key: ").unwrap_or(&l.name).trim();
        let Some(i) = layout.leds.iter().position(|k| k.0 == bare) else { continue };
        let (_, x, y, w, _) = layout.leds[i];
        l.x = x;
        l.y = y;
        l.w = w;
        l.shape = Shape::Key;
        if l.chroma.is_none() {
            l.chroma = chroma_cell(layout.tags[i]);
        }
        moved += 1;
    }
    moved
}

pub fn layout(id: &str) -> Option<&'static Layout> {
    layouts().iter().find(|l| l.id == id)
}

pub fn kind(l: &Layout) -> ChromaKind {
    match l.category {
        "Mousemats" => ChromaKind::Mousepad,
        "Headsets" => ChromaKind::Headset,
        "Keyboards" => ChromaKind::Keyboard,
        _ => ChromaKind::Mouse,
    }
}

/// A keyboard layout's LEDs: keycaps where Aurora draws them, each pinned
/// to its Chroma grid cell so games light the right key.
fn keyboard_leds(l: &Layout) -> Vec<Led> {
    l.leds
        .iter()
        .zip(&l.tags)
        .map(|(&(name, x, y, w, h), &tag)| {
            let lower = name.to_ascii_lowercase();
            let (shape, size) = if lower.contains("logo") {
                (Shape::Logo, w.max(h).clamp(0.6, 1.6))
            } else if w.min(h) < 0.6 {
                (Shape::Dot, (w.min(h) * 1.6).clamp(0.3, 0.6))
            } else {
                (Shape::Key, w.min(12.0))
            };
            Led { w: size, shape, chroma: chroma_cell(tag), ..Led::at(name, x, y) }
        })
        .collect()
}

/// The layout's LEDs. Aurora's LEDs are rectangles; thin ones (side strips,
/// edge lights) become dots, logos keep a logo shape.
pub fn leds(l: &Layout) -> Vec<Led> {
    if !l.tags.is_empty() {
        return keyboard_leds(l);
    }
    l.leds
        .iter()
        .map(|&(name, x, y, w, h)| {
            let lower = name.to_ascii_lowercase();
            let big = w.max(h);
            let (shape, size) = if lower.contains("logo") {
                (Shape::Logo, big.clamp(0.6, 1.6))
            } else if w.min(h) < 0.45 {
                (Shape::Dot, (w.min(h) * 1.6).clamp(0.3, 0.6))
            } else {
                (Shape::Square, big.clamp(0.4, 1.6))
            };
            // Keep the LED centred where Aurora has it.
            Led {
                w: size,
                shape,
                ..Led::at(name, x + w / 2.0 - size / 2.0, y + h / 2.0 - size / 2.0)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_parse() {
        assert!(layouts().len() >= 30);
        for c in ["Mice", "Mousemats", "Headsets"] {
            assert!(layouts().iter().any(|l| l.category == c), "{c}");
        }
        let m = layout("razer_mamba_te_features").unwrap();
        assert_eq!(m.leds.len(), 16);
        assert!(leds(m).iter().any(|l| l.shape == Shape::Logo));
    }

    #[test]
    fn keyboards_parse_and_map_to_chroma() {
        let kb: Vec<_> = layouts().iter().filter(|l| l.category == "Keyboards").collect();
        assert!(kb.len() >= 60);
        let w = layout("wooting_two").unwrap();
        assert_eq!(kind(w), ChromaKind::Keyboard);
        let leds = leds(w);
        let esc = leds.iter().find(|l| l.name == "Escape").unwrap();
        assert_eq!((esc.x, esc.y, esc.chroma), (0.0, 0.0, Some(1)));
        let wkey = leds.iter().find(|l| l.name == "W").unwrap();
        assert_eq!(wkey.chroma, Some(2 * 22 + 3));
        // Every standard key of a full board lands on a Chroma cell.
        // (Its Fn key took the Menu key's place and has no cell.)
        let mapped = w.tags.iter().filter(|&&t| chroma_cell(t).is_some()).count();
        assert!(mapped >= 103, "{mapped}");
        for l in layouts().iter().filter(|l| l.category == "Keyboards") {
            for &t in &l.tags {
                if let Some((hid, name)) = key_info(t) {
                    assert!(hid == 0 || chroma_cell(t).is_some(), "{name} has no Chroma cell");
                }
            }
        }
        // Wooting's extra keys come along.
        assert!(w.leds.iter().any(|k| k.0 == "MODE"));
        let d = layout("ducky_shine_7").unwrap();
        assert!(d.leds.iter().any(|k| k.0 == "Media Mute"));
    }

    #[test]
    fn openrgb_names_find_their_layout() {
        let id = |n: &str| keyboard_for(n).map(|l| l.id);
        assert_eq!(id("Wooting Two"), Some("wooting_two"));
        assert_eq!(id("Wooting One (Legacy)"), Some("wooting_one"));
        assert_eq!(id("Ducky Shine 7/Ducky One 2 RGB"), Some("ducky_shine_7"));
        assert_eq!(id("Ducky One 2 RGB TKL"), Some("ducky_one_2_rgb_tkl"));
        assert_eq!(id("Corsair K70 RGB MK.2"), Some("corsair_k70_mk2"));
        assert_eq!(id("Logitech G915 Wireless RGB Mechanical Gaming Keyboard"), Some("logitech_g915"));
        assert_eq!(id("Wooting 60HE"), None);
        let mut leds = vec![Led::at("Key: Escape", 3.0, 3.0), Led::at("Key: W", 0.0, 0.0), Led::at("Light Bar 1", 0.0, 0.0)];
        assert_eq!(apply_keyboard(layout("wooting_two").unwrap(), &mut leds), 2);
        assert_eq!((leds[0].x, leds[0].chroma), (0.0, Some(1)));
        assert_eq!(leds[2].chroma, None);
    }
}
