//! Physical key placement for keyboards that only report key names and a
//! matrix (OpenRGB). Standard keys go where they sit on a real ANSI / ISO
//! board, with real widths; the extras are laid out the way full device
//! layouts (Artemis and the vendors' own apps) draw them: macro keys in a
//! column left of the board, media keys above the numpad, brightness / lock
//! keys and the logo above the function row, light bars around the edge.
//!
//! Units are keys (1u); the function row is at y = 0 and the number row at
//! 1.25, like the Razer layouts.

use super::{Led, Shape};

const ROW: [f32; 6] = [0.0, 1.25, 2.25, 3.25, 4.25, 5.25];

/// Strip OpenRGB's "Key: " prefix.
fn bare(name: &str) -> &str {
    name.strip_prefix("Key: ").unwrap_or(name).trim()
}

/// (x, row, width) of a standard key on a full-size ANSI board.
fn standard(k: &str, iso: bool, compact: bool) -> Option<(f32, usize, f32)> {
    let digits = "1234567890";
    if k.len() == 1 {
        let ch = k.chars().next().unwrap();
        if let Some(i) = digits.find(ch) {
            return Some((1.0 + i as f32, 1, 1.0));
        }
        for (row, keys, x0) in [(2, "QWERTYUIOP", 1.5), (3, "ASDFGHJKL", 1.75), (4, "ZXCVBNM", 2.25)] {
            if let Some(i) = keys.find(ch.to_ascii_uppercase()) {
                return Some((x0 + i as f32, row, 1.0));
            }
        }
    }
    if let Some(n) = k.strip_prefix('F').and_then(|n| n.parse::<usize>().ok()) {
        if (1..=12).contains(&n) {
            let i = n - 1;
            return Some((2.0 + i as f32 + (i / 4) as f32 * 0.5, 0, 1.0));
        }
    }
    if let Some(n) = k.strip_prefix("Number Pad ") {
        let at = |x: f32, r: usize| Some((18.5 + x, r, 1.0));
        return match n {
            "/" => at(1.0, 1),
            "*" => at(2.0, 1),
            "-" => at(3.0, 1),
            "+" => at(3.0, 2),
            "Enter" => at(3.0, 4),
            "." => at(2.0, 5),
            "0" => Some((18.5, 5, 2.0)),
            "=" => at(3.0, 0),
            d => {
                let d: usize = d.parse().ok()?;
                if !(1..=9).contains(&d) {
                    return None;
                }
                // 7-9 on row 2, 4-6 on row 3, 1-3 on row 4.
                at(((d - 1) % 3) as f32, 4 - (d - 1) / 3)
            }
        };
    }
    // The navigation block; compact (65% / 75%) boards fold it into a column.
    let nav = |x: f32, r: usize| Some((x, r, 1.0));
    let r = match k {
        "Escape" | "Esc" => Some((0.0, 0, 1.0)),
        "Print Screen" => nav(15.25, 0),
        "Scroll Lock" => nav(16.25, 0),
        "Pause/Break" => nav(17.25, 0),
        "`" | "~" | "§ ½" | "²" | "半角/全角" => Some((0.0, 1, 1.0)),
        "-" | "- _" | "ß" => Some((11.0, 1, 1.0)),
        "=" | "+" | "+ ?" | "´ `" | "^" => Some((12.0, 1, 1.0)),
        "Backspace" => Some((13.0, 1, 2.0)),
        "Tab" => Some((0.0, 2, 1.5)),
        "[" | "Å" | "Ü" | "@" => Some((11.5, 2, 1.0)),
        "]" | "¨ ^" => Some((12.5, 2, 1.0)),
        "\\" | "\\ (ANSI)" => Some((13.5, 2, 1.5)),
        "Caps Lock" => Some((0.0, 3, 1.75)),
        ";" | "Ö" | "Ö Æ" | "Ñ" => Some((10.75, 3, 1.0)),
        "'" | "Ä" | "Ä Ø" | ":" => Some((11.75, 3, 1.0)),
        "#" | "' *" => Some((12.75, 3, 1.0)),
        "Enter" => Some((12.75, 3, 2.25)),
        "Enter (ISO)" => Some((13.75, 3, 1.25)),
        "Left Shift" => Some((0.0, 4, if iso { 1.25 } else { 2.25 })),
        "\\ (ISO)" | "< >" => Some((1.25, 4, 1.0)),
        "," => Some((9.25, 4, 1.0)),
        "." => Some((10.25, 4, 1.0)),
        "/" => Some((11.25, 4, 1.0)),
        "Right Shift" => Some((12.25, 4, if compact { 1.75 } else { 2.75 })),
        _ => None,
    };
    if r.is_some() {
        return r;
    }
    if compact {
        // 65% / 75%: arrows tucked under the right shift, a column of
        // navigation keys at the right edge.
        return match k {
            "Up Arrow" => nav(14.0, 4),
            "Left Arrow" => nav(13.0, 5),
            "Down Arrow" => nav(14.0, 5),
            "Right Arrow" => nav(15.0, 5),
            "Insert" | "Home" => nav(15.25, 1),
            "Delete" => nav(15.25, 2),
            "Page Up" => nav(15.25, 3),
            "Page Down" | "End" => nav(15.25, 4),
            _ => None,
        };
    }
    match k {
        "Insert" => nav(15.25, 1),
        "Home" => nav(16.25, 1),
        "Page Up" => nav(17.25, 1),
        "Delete" => nav(15.25, 2),
        "End" => nav(16.25, 2),
        "Page Down" => nav(17.25, 2),
        "Up Arrow" => nav(16.25, 4),
        "Left Arrow" => nav(15.25, 5),
        "Down Arrow" => nav(16.25, 5),
        "Right Arrow" => nav(17.25, 5),
        "Num Lock" => nav(18.5, 1),
        _ => None,
    }
}

const LEFT_MODS: [&str; 4] = ["Left Control", "Left Windows", "Left Fn", "Left Alt"];
const RIGHT_MODS: [&str; 5] = ["Right Alt", "Right Fn", "Right Windows", "Menu", "Right Control"];

#[derive(Clone, Copy, PartialEq)]
enum Extra {
    Macro(u32),
    Media,
    Function,
    Logo,
}

fn extra(k: &str) -> Option<Extra> {
    let l = k.to_ascii_lowercase();
    // Macro keys: G1, M3, P2, "Macro 4", "Programmable 5".
    let num = |p: &str| l.strip_prefix(p).map(|n| n.trim()).and_then(|n| n.parse::<u32>().ok());
    for p in ["programmable", "macro key", "macro", "g", "m", "p"] {
        if let Some(n) = num(p) {
            return Some(Extra::Macro(n));
        }
    }
    if ["media", "mute", "volume", "play", "next", "previous", "stop", "dial", "wheel"]
        .iter()
        .any(|w| l.contains(w))
    {
        return Some(Extra::Media);
    }
    if l.contains("logo") {
        return Some(Extra::Logo);
    }
    if ["brightness", "lock", "game mode", "profile", "record", "light"].iter().any(|w| l.contains(w))
        && !l.contains("bar")
        && !l.contains("strip")
    {
        return Some(Extra::Function);
    }
    None
}

/// Lay out a keyboard's LEDs by key name. `leds` come with their matrix
/// position in `x` / `y` (column, row). Returns false (and leaves them
/// alone) if too few names are standard keys to tell it is a keyboard.
pub fn refine(leds: &mut [Led]) -> bool {
    let names: Vec<&str> = leds.iter().map(|l| bare(&l.name)).collect();
    let has = |k: &str| names.contains(&k);
    let iso = has("\\ (ISO)") || has("Enter (ISO)") || has("< >");
    let numpad = names.iter().any(|n| n.starts_with("Number Pad"));
    let compact = !numpad && !has("Home") && !has("Print Screen") && has("Up Arrow");
    let mut pos: Vec<Option<(f32, f32, f32)>> = names
        .iter()
        .map(|k| standard(k, iso, compact).map(|(x, r, w)| (x, ROW[r], w)))
        .collect();
    // Bottom row: modifiers share the space either side of the space bar.
    let right_end = if compact { 13.0 } else { 15.0 };
    let space_w = if compact { 6.0 } else { 6.25 };
    let lefts: Vec<usize> = LEFT_MODS.iter().filter_map(|m| names.iter().position(|n| n == m)).collect();
    let rights: Vec<usize> = RIGHT_MODS.iter().filter_map(|m| names.iter().position(|n| n == m)).collect();
    let left_w = 3.75;
    for (i, &li) in lefts.iter().enumerate() {
        let w = left_w / lefts.len() as f32;
        pos[li] = Some((i as f32 * w, ROW[5], w));
    }
    if let Some(si) = names.iter().position(|n| *n == "Space") {
        pos[si] = Some((left_w, ROW[5], space_w));
    }
    let rx = left_w + space_w;
    for (i, &ri) in rights.iter().enumerate() {
        let w = (right_end - rx) / rights.len() as f32;
        pos[ri] = Some((rx + i as f32 * w, ROW[5], w));
    }
    if pos.iter().filter(|p| p.is_some()).count() < 30 {
        return false;
    }
    let matrix: Vec<(f32, f32)> = leds.iter().map(|l| (l.x, l.y)).collect();

    // Extras.
    let mut macros: Vec<(u32, usize)> = Vec::new();
    let (mut media, mut func, mut logos) = (Vec::new(), Vec::new(), Vec::new());
    for (i, k) in names.iter().enumerate() {
        if pos[i].is_some() {
            continue;
        }
        match extra(k) {
            Some(Extra::Macro(n)) => macros.push((n, i)),
            Some(Extra::Media) => media.push(i),
            Some(Extra::Function) => func.push(i),
            Some(Extra::Logo) => logos.push(i),
            None => {}
        }
    }
    macros.sort();
    for (j, (_, i)) in macros.iter().enumerate() {
        // Columns of five from the board's edge outwards, top to bottom.
        let (col, row) = (j / 5, j % 5);
        pos[*i] = Some((-1.5 - col as f32 * 1.25, ROW[1 + row], 1.0));
    }
    let right = if numpad { 21.5 } else if compact { 15.25 } else { 17.25 };
    for (j, &i) in media.iter().enumerate() {
        pos[i] = Some(if numpad && j < 4 {
            (18.5 + j as f32, ROW[0], 1.0)
        } else {
            (right - (media.len() - 1 - j) as f32, -1.25, 1.0)
        });
    }
    for (j, &i) in func.iter().enumerate() {
        pos[i] = Some((j as f32, -1.25, 1.0));
    }
    for (j, &i) in logos.iter().enumerate() {
        pos[i] = Some((8.0 + j as f32 * 1.2, -1.25, 1.2));
    }

    // Keys nobody named (regional keys...): next to their matrix neighbour.
    let mut order: Vec<usize> = (0..leds.len()).filter(|&i| pos[i].is_none() && names[i] != "" && leds[i].name.starts_with("Key:")).collect();
    order.sort_by(|a, b| matrix[*a].partial_cmp(&matrix[*b]).unwrap());
    let mut leftover = Vec::new();
    for i in order {
        let (mx, my) = matrix[i];
        let left = (0..leds.len())
            .filter(|&j| pos[j].is_some() && matrix[j].1 == my && matrix[j].0 < mx)
            .max_by(|a, b| matrix[*a].0.partial_cmp(&matrix[*b].0).unwrap());
        let right = (0..leds.len())
            .filter(|&j| pos[j].is_some() && matrix[j].1 == my && matrix[j].0 > mx)
            .min_by(|a, b| matrix[*a].0.partial_cmp(&matrix[*b].0).unwrap());
        pos[i] = match (left, right) {
            (Some(j), _) => pos[j].map(|(x, y, w)| (x + w, y, 1.0)),
            (None, Some(j)) => pos[j].map(|(x, y, _)| (x - 1.0, y, 1.0)),
            _ => {
                leftover.push(i);
                None
            }
        };
    }

    // Everything else is a light (bars, underglow, side strips): around the edge.
    let (mut x0, mut x1) = (f32::MAX, f32::MIN);
    for p in pos.iter().flatten() {
        x0 = x0.min(p.0);
        x1 = x1.max(p.0 + p.2);
    }
    let rest: Vec<usize> = (0..leds.len()).filter(|&i| pos[i].is_none() && !leftover.contains(&i)).collect();
    let side = |i: usize| {
        let l = leds[i].name.to_ascii_lowercase();
        if l.contains("left") {
            0
        } else if l.contains("right") {
            1
        } else if l.contains("top") || l.contains("bar") || l.contains("stripe") {
            2
        } else {
            3
        }
    };
    let mut dots = Vec::new();
    for s in 0..4 {
        let group: Vec<usize> = rest.iter().copied().filter(|&i| side(i) == s).collect();
        let n = group.len();
        for (j, &i) in group.iter().enumerate() {
            let t = if n > 1 { j as f32 / (n - 1) as f32 } else { 0.5 };
            let p = match s {
                0 => (x0 - 0.8, -0.6 + t * 6.6),
                1 => (x1 + 0.35, -0.6 + t * 6.6),
                2 => (x0 + t * (x1 - x0 - 0.45), -2.2),
                _ => (x0 + t * (x1 - x0 - 0.45), 6.65),
            };
            pos[i] = Some((p.0, p.1, 0.45));
            dots.push(i);
        }
    }
    for (j, &i) in leftover.iter().enumerate() {
        pos[i] = Some((j as f32, 7.5, 1.0));
    }

    for (i, l) in leds.iter_mut().enumerate() {
        if let Some((x, y, w)) = pos[i] {
            l.x = x;
            l.y = y;
            l.w = w;
            l.shape = if dots.contains(&i) {
                Shape::Dot
            } else if logos.contains(&i) {
                Shape::Logo
            } else {
                Shape::Key
            };
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(names: &[&str]) -> Vec<Led> {
        names.iter().enumerate().map(|(i, n)| Led::at(*n, i as f32, 0.0)).collect()
    }

    #[test]
    fn full_size_with_extras() {
        let mut names: Vec<String> = ["Escape", "F1", "F5", "F12", "`", "1", "0", "Backspace", "Tab", "Q", "P", "\\ (ANSI)", "Caps Lock", "A", "L", "Enter", "Left Shift", "Z", "/", "Right Shift", "Left Control", "Left Windows", "Left Alt", "Space", "Right Alt", "Right Windows", "Menu", "Right Control", "Up Arrow", "Left Arrow", "Insert", "Number Pad 7", "Number Pad 0", "Number Pad Enter", "Media Mute", "Media Play/Pause", "G1", "G2", "Brightness"]
            .iter()
            .map(|k| format!("Key: {k}"))
            .collect();
        names.push("Logo".into());
        names.push("Light Bar 1".into());
        names.push("Light Bar 2".into());
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut leds = board(&refs);
        assert!(refine(&mut leds));
        let at = |n: &str| leds.iter().find(|l| l.name == n).unwrap();
        assert_eq!((at("Key: Escape").x, at("Key: Escape").y), (0.0, 0.0));
        assert_eq!((at("Key: F5").x, at("Key: Backspace").w), (6.5, 2.0));
        assert_eq!(at("Key: Number Pad 7").x, 18.5);
        assert_eq!(at("Key: Number Pad 0").w, 2.0);
        assert_eq!((at("Key: G1").x, at("Key: G2").y), (-1.5, 2.25));
        assert_eq!((at("Key: Media Mute").x, at("Key: Media Mute").y), (18.5, 0.0));
        assert_eq!(at("Key: Brightness").y, -1.25);
        assert_eq!(at("Logo").shape, Shape::Logo);
        assert_eq!(at("Light Bar 1").shape, Shape::Dot);
        assert_eq!(at("Key: Space").x, 3.75);
    }

    #[test]
    fn not_a_keyboard() {
        let mut leds = board(&["LED 1", "LED 2", "LED 3"]);
        assert!(!refine(&mut leds));
        assert_eq!(leds[2].x, 2.0);
    }
}
