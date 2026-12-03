//! Gives Polychrome.exe its icon (the colour wheel from src/icon_art.rs) so
//! Explorer, the taskbar and shortcuts show it. The icon goes into a compiled
//! resource (.res) written here and handed straight to the MSVC linker, so no
//! resource compiler is needed.

include!("src/icon_art.rs");

const SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

/// One icon image as a 32-bit DIB: header, BGRA rows bottom-up, empty AND mask.
fn dib(size: u32) -> Vec<u8> {
    let rgba = icon_rgba(size);
    let mask_row = size.div_ceil(32) * 4;
    let mut d = Vec::new();
    for v in [40u32, size, size * 2] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    d.extend_from_slice(&1u16.to_le_bytes()); // planes
    d.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    for v in [0u32, size * size * 4 + mask_row * size, 0, 0, 0, 0] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            d.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    d.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
    d
}

/// One entry of a .res file (numeric type and name, neutral English).
fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let mut h = Vec::new();
    h.extend_from_slice(&(data.len() as u32).to_le_bytes());
    h.extend_from_slice(&32u32.to_le_bytes()); // header size
    for v in [0xFFFFu16, kind, 0xFFFF, id] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    h.extend_from_slice(&0u32.to_le_bytes()); // data version
    h.extend_from_slice(&0x1030u16.to_le_bytes()); // moveable, pure, discardable
    h.extend_from_slice(&0x0409u16.to_le_bytes()); // language
    h.extend_from_slice(&[0u8; 8]); // version, characteristics
    out.extend_from_slice(&h);
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut res = Vec::new();
    entry(&mut res, 0, 0, &[]); // the empty first entry every .res starts with
    let mut group = Vec::new();
    for v in [0u16, 1, SIZES.len() as u16] {
        group.extend_from_slice(&v.to_le_bytes());
    }
    for (i, &s) in SIZES.iter().enumerate() {
        let d = dib(s);
        let id = i as u16 + 1;
        entry(&mut res, RT_ICON, id, &d);
        let b = if s >= 256 { 0 } else { s as u8 };
        group.extend_from_slice(&[b, b, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(d.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    // Named 1, the lowest id, so Windows uses it as the exe's icon.
    entry(&mut res, RT_GROUP_ICON, 1, &group);
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("polychrome-icon.res");
    std::fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
