//! DeepCool "Digital" number displays on coolers and cases: AK, AK Pro,
//! AK G2 / AK700 NYX, AG, LS, LD, LQ and Assassin IV coolers, the Morpheus,
//! and CH170 / CH270 / CH360 / CH560 / CH690 / CH510 Mesh Digital cases.
//!
//! Written from the byte layouts documented by deepcool-digital-linux
//! (github.com/Nortank12/deepcool-digital-linux, device-list/tables; GPL, no
//! code taken). All are HID output reports, sent about once a second:
//!
//! - AK / AG / LS / CH (first generation): report 0x10, a mode byte (19 °C,
//!   35 °F, 76 usage or power), a 1–10 bar, the number as digits, an alarm
//!   flag. AK, LS and CH start with a 170 ("animation") packet. "SE" AK
//!   coolers take the same bytes without the report id.
//! - AK Pro, LD, LQ / Assassin IV / AK G2 / AK700, CH second generation:
//!   0x10, 104, a model header, power (16-bit), unit, temperature (32-bit
//!   float), usage, clock (16-bit), all big-endian, then a checksum (sum of
//!   the bytes after the report id, mod 256) and 22.
//! - CH510 Mesh Digital: the text "HLXDATA(usage,temp,0,0,C)\r\n".
//!
//! Not supported: the LP coolers (a 14×14 dot display) and the Mystique
//! coolers (protocol unknown).

use super::{Candidate, Panel, Readout, ReadoutOpts, ScanCtx};
use crate::sensors::PcStats;
use image::RgbaImage;
use std::sync::Arc;

const VID: u16 = 0x3633;
const CH510_VID: u16 = 0x34D3;
const CH510_PID: u16 = 0x1100;
const ALARM_C: f32 = 90.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Ak,
    Ag,
    Ls,
    Ch,
    ChGen2,
    Ld,
    Lq,
    Ak400Pro,
    Ak620Pro,
    Ch510,
}

/// Family and name of a DeepCool display.
pub fn model(vid: u16, pid: u16) -> Option<(Family, &'static str)> {
    use Family::*;
    if vid == CH510_VID && pid == CH510_PID {
        return Some((Ch510, "DeepCool CH510 Mesh Digital"));
    }
    if vid != VID {
        return None;
    }
    Some(match pid {
        1 => (Ak, "DeepCool AK400 Digital"),
        2 => (Ak, "DeepCool AK620 Digital"),
        3 => (Ak, "DeepCool AK500 Digital"),
        4 => (Ak, "DeepCool AK500S Digital"),
        5 => (Ch, "DeepCool CH560 Digital"),
        6 => (Ls, "DeepCool LS520 / LS720 SE Digital"),
        7 => (Ch, "DeepCool Morpheus"),
        8 => (Ag, "DeepCool AG400 / AG620 Digital"),
        10 => (Ld, "DeepCool LD240 / LD360"),
        13 => (Lq, "DeepCool LQ240 / LQ360"),
        15 | 31 => (Lq, "DeepCool Assassin IV VC Vision"),
        16 => (Ak400Pro, "DeepCool AK400 Digital Pro"),
        17 => (Ak620Pro, "DeepCool AK500 Digital Pro"),
        18 => (Ak620Pro, "DeepCool AK620 Digital Pro"),
        19 => (ChGen2, "DeepCool CH170 Digital"),
        21 => (Ch, "DeepCool CH360 Digital"),
        22 => (ChGen2, "DeepCool CH270 Digital"),
        27 => (ChGen2, "DeepCool CH690 Digital"),
        41 => (Lq, "DeepCool AK620 G2 Digital NYX"),
        42 => (Lq, "DeepCool AK700 Digital NYX"),
        43 => (Lq, "DeepCool AK400 G2 Digital NYX"),
        44 => (Lq, "DeepCool AK500 G2 Digital NYX"),
        _ => return None,
    })
}

pub fn readouts(f: Family) -> &'static [Readout] {
    use Family::*;
    match f {
        Ak | Ag => &[Readout::CpuTemp, Readout::CpuUsage],
        Ls => &[Readout::CpuTemp, Readout::CpuPower],
        Ch => &[Readout::Temps, Readout::Usages],
        ChGen2 => &[Readout::Cpu, Readout::CpuFan, Readout::Gpu],
        Ld | Lq | Ak400Pro | Ak620Pro => &[Readout::Cpu],
        Ch510 => &[Readout::Cpu, Readout::Gpu],
    }
}

pub fn scan(ctx: &ScanCtx) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in ctx.hid.iter() {
        let Some((family, name)) = model(d.vendor_id(), d.product_id()) else { continue };
        let id = format!("{:04x}{:04x}{}", d.vendor_id(), d.product_id(), d.serial_number().unwrap_or(""));
        if !seen.insert(id.clone()) {
            continue;
        }
        let path = d.path().to_owned();
        out.push(Candidate {
            key: format!("panel:deepcool:{id}"),
            name: name.into(),
            note: "Close DeepCool's own app first; only one program can drive the display.",
            default_on: true,
            open: Arc::new(move || Ok(Box::new(Display::open(&path, family)?) as Box<dyn Panel>)),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Packets

fn temp(v: Option<f32>, o: ReadoutOpts) -> f32 {
    let c = v.unwrap_or(0.0);
    if o.fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c }
}

fn unit_mode(o: ReadoutOpts) -> u8 {
    if o.fahrenheit { 35 } else { 19 }
}

/// Three digits, hundreds first (0–999).
fn digits(v: f32) -> [u8; 3] {
    let n = v.round().clamp(0.0, 999.0) as u16;
    [(n / 100) as u8, (n % 100 / 10) as u8, (n % 10) as u8]
}

/// The 1–10 bar for a usage percentage.
fn bar(usage: Option<f32>) -> u8 {
    let u = usage.unwrap_or(0.0);
    if u < 15.0 { 1 } else { (u / 10.0).round().clamp(1.0, 10.0) as u8 }
}

fn pct(v: Option<f32>) -> u8 {
    v.unwrap_or(0.0).round().clamp(0.0, 100.0) as u8
}

fn u16be(v: Option<f32>) -> [u8; 2] {
    (v.unwrap_or(0.0).round().clamp(0.0, 65535.0) as u16).to_be_bytes()
}

fn alarm(s: &PcStats, o: ReadoutOpts) -> u8 {
    (o.alarm && s.cpu_temp.unwrap_or(0.0) >= ALARM_C) as u8
}

/// Sum of bytes 1..=last, mod 256, at last+1; then 22.
fn seal(d: &mut [u8], last: usize) {
    let sum: u32 = d[1..=last].iter().map(|&x| x as u32).sum();
    d[last + 1] = (sum % 256) as u8;
    d[last + 2] = 22;
}

/// The packet that "plays the animation" (the first-generation displays'
/// start-up).
pub fn init_packet() -> [u8; 64] {
    let mut d = [0u8; 64];
    d[0] = 16;
    d[1] = 170;
    d
}

/// LD coolers' two set-up packets (display on; leading zeros off).
pub fn ld_init() -> [[u8; 64]; 2] {
    let mut a = [0u8; 64];
    a[..9].copy_from_slice(&[16, 104, 1, 1, 2, 3, 1, 112, 22]);
    let mut b = [0u8; 64];
    b[..9].copy_from_slice(&[16, 104, 1, 1, 2, 2, 0, 110, 22]);
    [a, b]
}

/// Power, unit, temperature (float), usage at `at` in a "Pro" packet.
fn pro_core(d: &mut [u8], at: usize, power: Option<f32>, t: f32, usage: Option<f32>, o: ReadoutOpts) {
    d[at..at + 2].copy_from_slice(&u16be(power));
    d[at + 2] = o.fahrenheit as u8;
    d[at + 3..at + 7].copy_from_slice(&t.to_be_bytes());
    d[at + 7] = pct(usage);
}

/// The bytes to write for `what`.
pub fn packet(f: Family, what: Readout, s: &PcStats, o: ReadoutOpts) -> Vec<u8> {
    let mut d = vec![0u8; 64];
    d[0] = 16;
    let ct = temp(s.cpu_temp, o);
    match f {
        Family::Ak | Family::Ls => {
            let (mode, value) = match what {
                Readout::CpuUsage if f == Family::Ak => (76, s.cpu_usage.unwrap_or(0.0)),
                Readout::CpuPower if f == Family::Ls => (76, s.cpu_power.unwrap_or(0.0)),
                _ => (unit_mode(o), ct),
            };
            d[1] = mode;
            d[2] = bar(s.cpu_usage);
            d[3..6].copy_from_slice(&digits(value));
            d[6] = alarm(s, o);
        }
        Family::Ag => {
            // Two digits, always °C.
            let (mode, v) = if what == Readout::CpuUsage { (76, s.cpu_usage) } else { (19, s.cpu_temp) };
            let n = v.unwrap_or(0.0).round().max(0.0) as u16;
            d[1] = mode;
            d[3] = if n < 100 { (n / 10) as u8 } else { 9 };
            d[4] = if n < 100 { (n % 10) as u8 } else { 9 };
            d[5] = (o.alarm && s.cpu_temp.unwrap_or(0.0) >= ALARM_C) as u8;
        }
        Family::Ch => {
            if what == Readout::Usages {
                d[1] = 76;
                d[3..6].copy_from_slice(&digits(s.cpu_usage.unwrap_or(0.0)));
                d[6] = 76;
                d[8..11].copy_from_slice(&digits(s.gpu_usage.unwrap_or(0.0)));
            } else {
                d[1] = unit_mode(o);
                d[3..6].copy_from_slice(&digits(ct));
                d[6] = unit_mode(o);
                d[8..11].copy_from_slice(&digits(temp(s.gpu_temp, o)));
            }
            d[2] = bar(s.cpu_usage);
            d[7] = bar(s.gpu_usage);
        }
        Family::Lq => {
            d[1..7].copy_from_slice(&[104, 1, 8, 12, 1, 2]);
            pro_core(&mut d, 7, s.cpu_power, ct, s.cpu_usage, o);
            d[15..17].copy_from_slice(&u16be(s.cpu_clock));
            seal(&mut d, 16);
        }
        Family::Ak400Pro | Family::Ld => {
            let model = if f == Family::Ld { [104, 1, 1, 11, 1, 2, 5] } else { [104, 1, 2, 11, 1, 2, 5] };
            d[1..8].copy_from_slice(&model);
            pro_core(&mut d, 8, s.cpu_power, ct, s.cpu_usage, o);
            seal(&mut d, 15);
        }
        Family::Ak620Pro => {
            d[1..8].copy_from_slice(&[104, 1, 4, 13, 1, 2, 8]);
            pro_core(&mut d, 8, s.cpu_power, ct, s.cpu_usage, o);
            d[16..18].copy_from_slice(&u16be(s.cpu_clock));
            seal(&mut d, 17);
        }
        Family::ChGen2 => {
            d[1..6].copy_from_slice(&[104, 1, 6, 35, 1]);
            d[9] = o.fahrenheit as u8;
            match what {
                Readout::Gpu => {
                    d[6] = 4;
                    d[19..21].copy_from_slice(&u16be(s.gpu_power));
                    d[21..25].copy_from_slice(&temp(s.gpu_temp, o).to_be_bytes());
                    d[25] = pct(s.gpu_usage);
                    d[26..28].copy_from_slice(&u16be(s.gpu_clock));
                }
                _ => {
                    let fan = what == Readout::CpuFan;
                    d[6] = if fan { 3 } else { 2 };
                    d[7..9].copy_from_slice(&u16be(s.cpu_power));
                    d[10..14].copy_from_slice(&ct.to_be_bytes());
                    d[14] = pct(s.cpu_usage);
                    if fan {
                        d[17..19].copy_from_slice(&u16be(s.cpu_fan));
                    } else {
                        d[15..17].copy_from_slice(&u16be(s.cpu_clock));
                    }
                }
            }
            seal(&mut d, 39);
        }
        Family::Ch510 => {
            let (u, t) = if what == Readout::Gpu { (s.gpu_usage, temp(s.gpu_temp, o)) } else { (s.cpu_usage, ct) };
            let t = t.round().clamp(0.0, 999.0) as u16;
            return format!("HLXDATA({},{},0,0,{})\r\n", pct(u), t, if o.fahrenheit { 'F' } else { 'C' }).into_bytes();
        }
    }
    d
}

// ---------------------------------------------------------------------------

struct Display {
    dev: hidapi::HidDevice,
    family: Family,
    /// "SE" AK coolers take the packet without its report id.
    se: bool,
}

impl Display {
    fn open(path: &std::ffi::CStr, family: Family) -> Result<Display, String> {
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        let dev = api.open_path(path).map_err(|e| e.to_string())?;
        // "AK400" is the Digital, "A400" the Digital SE.
        let se = family == Family::Ak
            && !dev.get_product_string().ok().flatten().unwrap_or_default().starts_with("AK");
        let d = Display { dev, family, se };
        match family {
            Family::Ak | Family::Ls | Family::Ch => d.send(&init_packet())?,
            Family::Ld => {
                for p in ld_init() {
                    d.send(&p)?;
                }
            }
            _ => {}
        }
        Ok(d)
    }

    fn send(&self, p: &[u8]) -> Result<(), String> {
        let mut p = p.to_vec();
        if self.se {
            p.copy_within(1.., 0);
        }
        self.dev.write(&p).map(|_| ()).map_err(|e| format!("write: {e}"))
    }
}

impl Panel for Display {
    fn size(&self) -> (u32, u32) {
        (0, 0)
    }
    fn max_fps(&self) -> f32 {
        1.0
    }
    fn streams(&self) -> bool {
        false
    }
    fn show(&mut self, _frame: &RgbaImage) -> Result<(), String> {
        Err("This display shows numbers, not pictures.".into())
    }
    fn readouts(&self) -> &'static [Readout] {
        readouts(self.family)
    }
    fn show_readout(&mut self, what: Readout, stats: &PcStats, opts: ReadoutOpts) -> Result<(), String> {
        self.send(&packet(self.family, what, stats, opts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats() -> PcStats {
        PcStats {
            cpu_temp: Some(54.4),
            cpu_usage: Some(37.0),
            cpu_power: Some(65.2),
            cpu_clock: Some(4500.0),
            cpu_fan: Some(1180.0),
            gpu_temp: Some(61.0),
            gpu_usage: Some(88.0),
            gpu_power: Some(220.0),
            gpu_clock: Some(2610.0),
        }
    }
    const C: ReadoutOpts = ReadoutOpts { fahrenheit: false, alarm: false };

    #[test]
    fn models() {
        assert_eq!(model(0x3633, 2), Some((Family::Ak, "DeepCool AK620 Digital")));
        assert_eq!(model(0x3633, 27).map(|m| m.0), Some(Family::ChGen2));
        assert_eq!(model(0x3633, 21).map(|m| m.0), Some(Family::Ch));
        assert_eq!(model(0x3633, 42).map(|m| m.0), Some(Family::Lq));
        assert_eq!(model(0x34D3, 0x1100).map(|m| m.0), Some(Family::Ch510));
        assert_eq!(model(0x3633, 12), None); // LP: dot display, not supported
        assert_eq!(model(0x3633, 9), None); // Mystique: unknown
    }

    #[test]
    fn ak_packets() {
        let p = packet(Family::Ak, Readout::CpuTemp, &stats(), C);
        assert_eq!(&p[..7], &[16, 19, 4, 0, 5, 4, 0]); // 54 °C, bar 4 (37 %)
        let p = packet(Family::Ak, Readout::CpuUsage, &stats(), ReadoutOpts { fahrenheit: true, alarm: true });
        assert_eq!(&p[..7], &[16, 76, 4, 0, 3, 7, 0]);
        let f = packet(Family::Ak, Readout::CpuTemp, &stats(), ReadoutOpts { fahrenheit: true, alarm: false });
        assert_eq!(&f[1..6], &[35, 4, 1, 3, 0]); // 130 °F
        assert_eq!(p.len(), 64);
    }

    #[test]
    fn ag_ls_ch_packets() {
        assert_eq!(&packet(Family::Ag, Readout::CpuTemp, &stats(), C)[..6], &[16, 19, 0, 5, 4, 0]);
        assert_eq!(&packet(Family::Ls, Readout::CpuPower, &stats(), C)[..7], &[16, 76, 4, 0, 6, 5, 0]);
        let ch = packet(Family::Ch, Readout::Temps, &stats(), C);
        assert_eq!(&ch[..11], &[16, 19, 4, 0, 5, 4, 19, 9, 0, 6, 1]);
    }

    #[test]
    fn pro_packets() {
        let p = packet(Family::Lq, Readout::Cpu, &stats(), C);
        assert_eq!(&p[..7], &[16, 104, 1, 8, 12, 1, 2]);
        assert_eq!(&p[7..9], &65u16.to_be_bytes());
        assert_eq!(p[9], 0);
        assert_eq!(&p[10..14], &54.4f32.to_be_bytes());
        assert_eq!(p[14], 37);
        assert_eq!(&p[15..17], &4500u16.to_be_bytes());
        let sum: u32 = p[1..=16].iter().map(|&x| x as u32).sum();
        assert_eq!((p[17], p[18]), ((sum % 256) as u8, 22));

        let a = packet(Family::Ak620Pro, Readout::Cpu, &stats(), C);
        assert_eq!(&a[..8], &[16, 104, 1, 4, 13, 1, 2, 8]);
        assert_eq!(a[19], 22);
        let l = packet(Family::Ld, Readout::Cpu, &stats(), C);
        assert_eq!(&l[..8], &[16, 104, 1, 1, 11, 1, 2, 5]);
        assert_eq!(l[17], 22);
    }

    #[test]
    fn ch_gen2_and_ch510() {
        let g = packet(Family::ChGen2, Readout::Gpu, &stats(), C);
        assert_eq!(&g[..7], &[16, 104, 1, 6, 35, 1, 4]);
        assert_eq!(&g[19..21], &220u16.to_be_bytes());
        assert_eq!(g[25], 88);
        assert_eq!(g[41], 22);
        let f = packet(Family::ChGen2, Readout::CpuFan, &stats(), C);
        assert_eq!((f[6], &f[17..19]), (3, &1180u16.to_be_bytes()[..]));
        let t = packet(Family::Ch510, Readout::Cpu, &stats(), C);
        assert_eq!(t, b"HLXDATA(37,54,0,0,C)\r\n".to_vec());
    }

    #[test]
    fn ld_set_up() {
        let [a, b] = ld_init();
        assert_eq!(&a[..9], &[16, 104, 1, 1, 2, 3, 1, 112, 22]);
        assert_eq!(&b[..9], &[16, 104, 1, 1, 2, 2, 0, 110, 22]);
    }
}

/// Every DeepCool display model: name and what it shows (virtual screens).
pub fn models() -> Vec<(&'static str, &'static [Readout])> {
    let mut v: Vec<(&'static str, &'static [Readout])> = Vec::new();
    let ids = (0..=255u16).map(|p| (VID, p)).chain(std::iter::once((CH510_VID, CH510_PID)));
    for (vid, pid) in ids {
        if let Some((f, name)) = model(vid, pid) {
            if !v.iter().any(|m| m.0 == name) {
                v.push((name, readouts(f)));
            }
        }
    }
    v
}
