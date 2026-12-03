// Shared by the app (tray and window icon) and build.rs (the exe's icon), so
// all of them are the same picture. Included with include!, not a module.

/// Procedural app icon: a colour wheel ring, RGBA rows top to bottom.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity((size * size * 4) as usize);
    let c = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let d = (dx * dx + dy * dy).sqrt() / c;
            let a = ((dy.atan2(dx) / std::f32::consts::TAU) + 1.0) % 1.0;
            let px = chroma_types::Rgb::hue(a);
            let alpha = if d <= 1.0 && d >= 0.42 {
                let edge = ((1.0 - d) * c).min((d - 0.42) * c).clamp(0.0, 1.0);
                (edge * 255.0) as u8
            } else {
                0
            };
            v.extend_from_slice(&[px.r, px.g, px.b, alpha]);
        }
    }
    v
}
