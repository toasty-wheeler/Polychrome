//! Device backends. Each backend finds devices and hands the engine a
//! [`DeviceDesc`] (what to show) plus a [`Driver`] (how to light it).

pub mod aorus_lcd;
pub mod argb_products;
pub mod fusion_gpu;
pub mod aura;
pub mod aurora;
pub mod comport;
pub mod demo;
pub mod galleon;
pub mod gravastar;
pub mod hmhub;
pub mod hyte_hub;
pub mod ibp;
pub mod lianli_edge;
pub mod lianli_flex;
pub mod lianli_tl;
pub mod umbra;
pub mod wallpaper;
pub mod kraken;
pub mod keyboard_geom;
pub mod monitors;
pub mod openrgb;
pub mod panel;
pub mod razer;
pub mod razer_db;
pub mod razer_headset;
pub mod razer_zones;
pub mod saved;
pub mod skydimo;

use chroma_types::{ChromaKind, Rgb};
use std::time::Duration;

/// One controllable LED.
#[derive(Clone, Debug)]
pub struct Led {
    pub name: String,
    /// Explicit cell in the Chroma SDK grid of the device's category. LEDs
    /// without one sample the grid by their position.
    pub chroma: Option<usize>,
    /// Layout position for the preview and position-based effects, in key units.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// How the LED is drawn (and how big it is on the canvas).
    pub shape: Shape,
    /// Which fan ring the LED sits on (0 = none), for per-fan effects.
    pub ring: u16,
}

/// Drawing hint for an LED.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Square,
    /// Keyboard key (keycap).
    Key,
    /// Small round LED (board LEDs, ARGB strips).
    Dot,
    /// Segment of a ring around the device's centre (pump heads).
    Ring,
    /// Round logo in the middle of a ring.
    Logo,
    /// Lit ring around a graphics card fan.
    Fan,
    /// Light bar (graphics card side strips).
    Bar,
}

impl Led {
    pub fn at(name: impl Into<String>, x: f32, y: f32) -> Self {
        Led {
            name: name.into(),
            chroma: None,
            x,
            y,
            w: 1.0,
            shape: Shape::Square,
            ring: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DeviceDesc {
    /// Stable id used for settings.
    pub key: String,
    pub name: String,
    pub vendor: String,
    /// "Razer HID", "ASUS Aura USB", "OpenRGB", ...
    pub backend: &'static str,
    pub kind: ChromaKind,
    pub leds: Vec<Led>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    /// Shown under the device header (limitations, untested models...).
    pub notes: Vec<String>,
    /// Effects the device can run by itself (OpenRGB modes), if any.
    pub hw_modes: Vec<HwMode>,
    /// Addressable RGB headers on the device (Aura boards), plugged in or not.
    pub argb_headers: usize,
}

/// A built-in (hardware) effect a device offers.
#[derive(Clone, Debug, PartialEq)]
pub struct HwMode {
    pub name: String,
    pub has_speed: bool,
    /// How many colours the user can pick (0 = none, the effect picks its own).
    pub colors_min: u32,
    pub colors_max: u32,
    /// Takes one colour per LED rather than a mode colour list.
    pub per_led: bool,
    /// Each LED (zone) can run the effect in either direction.
    pub has_direction: bool,
}

/// What the engine wants on the device: per-LED colours plus a description
/// of the effect, for devices that only take hardware effects.
#[derive(Clone, Debug, PartialEq)]
pub enum Hint {
    Static(Rgb),
    Breathing(Rgb, f32),
    Spectrum(f32),
    Off,
    /// A built-in device effect by name: speed 0..1, colours.
    /// `reverse`: per LED, run the effect the other way (devices with direction).
    Hardware { mode: String, speed: f32, colors: Vec<Rgb>, reverse: Vec<bool> },
    /// Anything else (games, wave, custom...): use the colours.
    Frame,
}

pub struct Output<'a> {
    pub colors: &'a [Rgb],
    pub hint: Hint,
    /// Overall brightness 0..1 (already applied to `colors`).
    pub brightness: f32,
}

pub trait Driver: Send {
    fn write(&mut self, out: &Output) -> Result<(), String>;
    /// Minimum time between writes.
    fn min_interval(&self) -> Duration {
        Duration::from_millis(33)
    }
    /// True if the device only takes hardware effects: the engine then writes
    /// when the hint changes rather than on every colour change.
    fn hint_driven(&self) -> bool {
        false
    }
    /// A hint-driven device shows live colours (or held one back, see
    /// `saved::WriteBudget`): call it again even if the hint is unchanged.
    fn pending(&self) -> bool {
        false
    }
    /// Re-send even unchanged frames this often, to win against other
    /// software writing to the same device. `None` = never.
    fn keepalive(&self) -> Option<Duration> {
        Some(Duration::from_secs(2))
    }
    /// Change the number of LEDs on resizable zones; returns the new LED list.
    fn resize(&mut self, _headers: &[aura::HeaderCfg]) -> Option<Vec<Led>> {
        None
    }
    /// The PC is about to sleep: leave the lights off in a way that lasts
    /// through sleep. `out` is all black.
    fn sleep(&mut self, out: &Output) -> Result<(), String> {
        self.write(out)
    }
    /// After `sleep`, before Windows suspends: wait until the device has
    /// really taken the write, where the driver can tell.
    fn sleep_confirm(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// The PC woke from sleep: the device may have reset to its own effect.
    fn resumed(&mut self) {}
}

/// Lay LEDs out on a circle (fans, pump rings).
/// The round logo in the middle of a pump head.
pub fn logo(x: f32, y: f32) -> Led {
    Led {
        shape: Shape::Logo,
        ..Led::at("Logo", x, y)
    }
}

/// The bundled OpenRGB's USB HID detectors for vendors Polychrome also
/// drives itself: (detector name, vid, pid). Generated from OpenRGB's source
/// by tools/openrgb-detectors/gen.pl.
pub fn openrgb_detectors() -> impl Iterator<Item = (&'static str, u16, u16)> {
    include_str!("openrgb_detectors.tsv").lines().filter_map(|l| {
        let mut f = l.split('\t');
        let name = f.next()?;
        let vid = u16::from_str_radix(f.next()?.trim(), 16).ok()?;
        let pid = u16::from_str_radix(f.next()?.trim(), 16).ok()?;
        Some((name, vid, pid))
    })
}

/// Whether the bundled OpenRGB supports this USB device.
pub fn openrgb_knows(vid: u16, pid: u16) -> bool {
    openrgb_detectors().any(|(_, v, p)| v == vid && p == pid)
}

/// Whether Polychrome drives this USB device itself (and so keeps it from
/// OpenRGB). Razer devices count only when Polychrome knows the model;
/// unknown ones are left to OpenRGB when it supports them.
pub fn drives_natively(vid: u16, pid: u16) -> bool {
    match vid {
        razer::RAZER_VID => razer::supported(pid),
        _ if monitors::drives(vid, pid) => true,
        aura::VID => aura::PIDS.contains(&pid),
        kraken::VID => pid == kraken::PID,
        gravastar::VID => true,
        ibp::VID => ibp::supported(pid),
        lianli_tl::VID if pid == lianli_tl::PID => true,
        lianli_edge::VID if pid == lianli_edge::PID => true,
        galleon::VID if pid == galleon::PID => true,
        umbra::VID if pid == umbra::PID => true,
        lianli_flex::VID => lianli_flex::supported(pid),
        _ => false,
    }
}

pub fn ring(prefix: &str, n: usize, cx: f32, cy: f32, r: f32) -> Vec<Led> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            Led {
                shape: Shape::Ring,
                ..Led::at(
                    format!("{prefix} {}", i + 1),
                    cx + a.cos() * r,
                    cy + a.sin() * r,
                )
            }
        })
        .collect()
}

#[cfg(test)]
mod native_tests {
    use super::*;

    #[test]
    fn razer_split_by_model() {
        // Known (OpenRazer data): Polychrome drives it.
        assert!(drives_natively(0x1532, 0x0257)); // Huntsman Mini
        // Unknown to Polychrome, supported by OpenRGB: left to OpenRGB.
        assert!(!drives_natively(0x1532, 0x0549)); // Kraken V3
        assert!(openrgb_knows(0x1532, 0x0549));
        assert!(drives_natively(0x0B05, 0x1BED));
        assert!(!drives_natively(0x046D, 0xC229));
    }

    #[test]
    fn openrgb_location_ids() {
        let loc = r"HID: \\?\HID#VID_1532&PID_0099&MI_00#7&2a5c9e1&0&0000#{4d1e55b2}";
        assert_eq!(openrgb::usb_id(loc), Some((0x1532, 0x0099)));
        assert_eq!(openrgb::usb_id("I2C: PawnIO SMBus, address 0x70"), None);
    }
}
