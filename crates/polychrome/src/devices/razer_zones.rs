// Generated from OpenRazer's driver and daemon (github.com/openrazer/openrazer)
// by tools/razer-db/regen.sh: Razer devices lit as whole zones, with the
// zones OpenRazer exposes and the static-colour command it sends. Facts
// only; no OpenRazer code.

use super::razer::{StaticCmd, Zone, ZoneEntry};
use chroma_types::ChromaKind;

pub static ZONES: &[ZoneEntry] = &[
    ZoneEntry { pid: 0x001F, name: "Razer Naga Epic", kind: ChromaKind::Mouse, zones: &[Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x0024, name: "Razer Mamba 2012 (Wired)", kind: ChromaKind::Mouse, zones: &[Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x0025, name: "Razer Mamba 2012 (Wireless)", kind: ChromaKind::Mouse, zones: &[Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x0037, name: "Razer DeathAdder 2013", kind: ChromaKind::Mouse, zones: &[Zone::Logo, Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x003E, name: "Razer Naga Epic Chroma (Wired)", kind: ChromaKind::Mouse, zones: &[Zone::Backlight, Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x003F, name: "Razer Naga Epic Chroma (Wireless)", kind: ChromaKind::Mouse, zones: &[Zone::Backlight, Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x0043, name: "Razer DeathAdder Chroma", kind: ChromaKind::Mouse, zones: &[Zone::Logo, Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x0048, name: "Razer Orochi (Wired)", kind: ChromaKind::Mouse, zones: &[Zone::Backlight], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0054, name: "Razer DeathAdder 3500", kind: ChromaKind::Mouse, zones: &[Zone::Logo, Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x005B, name: "Razer Abyssus V2", kind: ChromaKind::Mouse, zones: &[Zone::Logo, Zone::Scroll], cmd: StaticCmd::StandardLed, tid: 0x3F },
    ZoneEntry { pid: 0x006A, name: "Razer Abyssus Elite (D.Va Edition)", kind: ChromaKind::Mouse, zones: &[Zone::Logo], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x006B, name: "Razer Abyssus Essential", kind: ChromaKind::Mouse, zones: &[Zone::Logo], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x006E, name: "Razer DeathAdder Essential", kind: ChromaKind::Mouse, zones: &[Zone::Logo, Zone::Scroll], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x0071, name: "Razer DeathAdder Essential (White Edition)", kind: ChromaKind::Mouse, zones: &[Zone::Logo, Zone::Scroll], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x0091, name: "Razer Viper 8KHz", kind: ChromaKind::Mouse, zones: &[Zone::Logo], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x0098, name: "Razer DeathAdder Essential (2021)", kind: ChromaKind::Mouse, zones: &[Zone::Logo], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x00A3, name: "Razer Cobra", kind: ChromaKind::Mouse, zones: &[Zone::Logo], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00AF, name: "Razer Cobra Pro (Wired)", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00B0, name: "Razer Cobra Pro (Wireless)", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00B9, name: "Razer Basilisk V3 X HyperSpeed", kind: ChromaKind::Mouse, zones: &[Zone::Scroll], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00C7, name: "Razer Pro Click V2 Vertical Edition (Wired)", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00C8, name: "Razer Pro Click V2 Vertical Edition (Wireless)", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00D0, name: "Razer Pro Click V2 (Wired)", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00D1, name: "Razer Pro Click V2 (Wireless)", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00DA, name: "Razer Cobra HyperSpeed", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x00DB, name: "Razer Cobra HyperSpeed Receiver", kind: ChromaKind::Mouse, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
    ZoneEntry { pid: 0x010F, name: "Razer Anansi", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardLed, tid: 0xFF },
    ZoneEntry { pid: 0x0201, name: "Razer Tartarus", kind: ChromaKind::Keypad, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0208, name: "Razer Tartarus Chroma", kind: ChromaKind::Keypad, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0235, name: "Razer BlackWidow Lite", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x0239, name: "Razer Blade Stealth (2019)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x023B, name: "Razer Blade 15 (2018) Base Model", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x023F, name: "Razer Cynosa Lite", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x3F },
    ZoneEntry { pid: 0x0246, name: "Razer Blade 15 (Mid 2019) Base Model", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x024A, name: "Razer Blade Stealth (Late 2019)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0252, name: "Razer Blade Stealth (Early 2020)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0255, name: "Razer Blade Base (Early 2020)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0259, name: "Razer Blade Stealth (Late 2020)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x0268, name: "Razer Blade Late 2020 Base", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x026A, name: "Razer Book (2020)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x026F, name: "Razer Blade Base (Early 2021)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::StandardMatrix, tid: 0xFF },
    ZoneEntry { pid: 0x027A, name: "Razer Blade Base (Early 2022)", kind: ChromaKind::Keyboard, zones: &[Zone::Whole], cmd: StaticCmd::Extended, tid: 0x1F },
];
