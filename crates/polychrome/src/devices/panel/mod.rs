//! Screens that Polychrome fills frame by frame: the Logitech G19 keyboard,
//! Lian Li Galahad II LCD / Uni Fan TL LCD / Universal Screen 8.8", Turzx
//! (Turing) smart screens, Thermalright "Vision" coolers, NZXT Kraken Z and
//! Elite LCDs and Corsair's LCDs (Capellix, LCD caps, XC7, XD5/XD6, iCUE LINK,
//! Nautilus), SteelSeries Apex OLEDs, ID-Cooling / ASRock / ASUS SLC IV HID
//! LCDs, bulk-USB cooler screens (ASUS Ryujin III and Strix Glacial, Trofeo
//! Vision, ZMatrices, Lian Li HydroShift II OLED Curved), plus DeepCool's
//! "Digital" and the Mystique number displays (readouts rather than
//! pictures).
//!
//! Each driver turns an RGBA frame into whatever its screen wants (JPEG or
//! 16-bit pixels) and sends it; [`crate::panels`] decides what to show (a
//! picture, a GIF or live readings) and how often.
//!
//! Protocol sources, per driver: G19 from G19USB (Apache-2.0); Lian Li from
//! lian-li-linux (MIT); Thermalright from thermalright-lcd-control
//! (Apache-2.0); Turzx, NZXT and Corsair are written from the protocol facts
//! documented by turing-smart-screen-python, liquidctl and OpenLinkHub (GPL;
//! no code taken); the bulk-USB screens from Nexus's protocol notes (AGPL;
//! no code taken).

pub mod corsair;
pub mod deepcool;
pub mod g19;
pub mod bulk_lcd;
pub mod jpeg_hid;
pub mod kraken;
pub mod lianli;
pub mod steelseries;
pub mod render;
pub mod thermalright;
pub mod turzx;
pub mod usb;
pub mod virtual_screen;

use hidapi::{DeviceInfo, HidApi};
use image::RgbaImage;
use std::sync::Arc;

/// One connected screen, open and ready.
pub trait Panel: Send {
    /// Pixels the screen shows (after rotation by the device).
    fn size(&self) -> (u32, u32);
    /// The fastest the link keeps up with; the worker never sends faster.
    fn max_fps(&self) -> f32;
    /// Show one frame, `size()` RGBA.
    fn show(&mut self, frame: &RgbaImage) -> Result<(), String>;
    /// Backlight, 0–100 %.
    fn set_brightness(&mut self, _pct: u8) -> Result<(), String> {
        Ok(())
    }
    /// False for screens that store each picture in the device's memory
    /// (NZXT Kraken): they get pictures, never a stream of frames.
    fn streams(&self) -> bool {
        true
    }
    /// The screen's own content (Kraken: liquid temperature), if it has any.
    fn builtin(&mut self) -> Result<(), String> {
        Err("This screen has no built-in display mode.".into())
    }
    fn has_builtin(&self) -> bool {
        false
    }
    /// Give the screen back to its own firmware (when Polychrome lets go).
    fn release(&mut self) {}
    /// Screens that fall back to their own picture unless frames keep
    /// coming: how often to send the last one again.
    fn resend_every(&self) -> Option<std::time::Duration> {
        None
    }
    /// Send the last frame again (see `resend_every`).
    fn resend(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Round screens: the readings stay inside the circle.
    fn round(&self) -> bool {
        false
    }
    /// Screens that keep pictures (Kraken) can store a whole animation.
    fn store_gif(&mut self, _frames: &[RgbaImage], _delay_ms: u16) -> Result<(), String> {
        Err("This screen can't store animations.".into())
    }
    /// Number displays (DeepCool digital coolers and cases): what they can
    /// show. Empty for picture screens.
    fn readouts(&self) -> &'static [Readout] {
        &[]
    }
    /// Show `what` on a number display.
    fn show_readout(&mut self, _what: Readout, _stats: &crate::sensors::PcStats, _opts: ReadoutOpts) -> Result<(), String> {
        Err("This screen shows pictures, not numbers.".into())
    }
}

/// What a number display shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Readout {
    CpuTemp,
    CpuUsage,
    CpuPower,
    /// CPU and GPU temperatures side by side.
    Temps,
    /// CPU and GPU usage side by side.
    Usages,
    /// Everything the display shows about the CPU (temperature, usage,
    /// power, clock…).
    Cpu,
    /// As Cpu, with the CPU fan speed in place of the clock.
    CpuFan,
    /// Everything the display shows about the graphics card.
    Gpu,
}

impl Readout {
    pub fn label(self) -> &'static str {
        match self {
            Readout::CpuTemp => "CPU temperature",
            Readout::CpuUsage => "CPU usage",
            Readout::CpuPower => "CPU power",
            Readout::Temps => "CPU and GPU temperatures",
            Readout::Usages => "CPU and GPU usage",
            Readout::Cpu => "CPU",
            Readout::CpuFan => "CPU with fan speed",
            Readout::Gpu => "Graphics card",
        }
    }
}

/// How a number display shows its readings.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadoutOpts {
    pub fahrenheit: bool,
    /// Flash the display's warning when the CPU reaches 90 °C.
    pub alarm: bool,
}

pub type Opener = Arc<dyn Fn() -> Result<Box<dyn Panel>, String> + Send + Sync>;

/// A screen that is plugged in (not opened yet).
#[derive(Clone)]
pub struct Candidate {
    /// Stable id (settings are kept per key).
    pub key: String,
    pub name: String,
    /// What the user may need to do first (driver set-up), if anything.
    pub note: &'static str,
    /// Take the screen over as soon as it's found (false: only when the
    /// user turns it on, for screens that change mode when opened).
    pub default_on: bool,
    pub open: Opener,
}

/// What the drivers look at when scanning.
pub struct ScanCtx {
    pub hid: Vec<DeviceInfo>,
    pub usb: Vec<nusb::DeviceInfo>,
    pub com: Vec<(String, u16, u16)>,
}

impl ScanCtx {
    pub fn collect(api: &mut HidApi) -> ScanCtx {
        let _ = api.refresh_devices();
        ScanCtx {
            hid: api.device_list().cloned().collect(),
            usb: usb::list(),
            com: usb::com_ports(),
        }
    }

    pub fn hid(&self, vid: u16, pids: &[u16]) -> impl Iterator<Item = &DeviceInfo> {
        let pids = pids.to_vec();
        self.hid
            .iter()
            .filter(move |d| d.vendor_id() == vid && pids.contains(&d.product_id()))
    }

    pub fn usb(&self, vid: u16, pids: &[u16]) -> impl Iterator<Item = &nusb::DeviceInfo> {
        let pids = pids.to_vec();
        self.usb
            .iter()
            .filter(move |d| d.vendor_id() == vid && pids.contains(&d.product_id()))
    }
}

/// Every supported screen that is plugged in.
pub fn scan(api: &mut HidApi) -> Vec<Candidate> {
    let ctx = ScanCtx::collect(api);
    let mut out = Vec::new();
    out.extend(g19::scan(&ctx));
    out.extend(lianli::scan(&ctx));
    out.extend(thermalright::scan(&ctx));
    out.extend(turzx::scan(&ctx));
    out.extend(kraken::scan(&ctx));
    out.extend(corsair::scan(&ctx));
    out.extend(deepcool::scan(&ctx));
    out.extend(steelseries::scan(&ctx));
    out.extend(jpeg_hid::scan(&ctx));
    out.extend(bulk_lcd::scan(&ctx));
    out.extend(virtual_screen::candidates());
    out
}

// ---------------------------------------------------------------------------
// Pixel formats

/// Baseline JPEG of an RGBA frame (alpha dropped).
pub fn jpeg(frame: &RgbaImage, quality: u8) -> Result<Vec<u8>, String> {
    let rgb = image::DynamicImage::ImageRgba8(frame.clone()).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .map_err(|e| format!("JPEG: {e}"))?;
    Ok(out)
}

/// JPEG at `quality`, lowered until it fits in `max` bytes.
pub fn jpeg_max(frame: &RgbaImage, quality: u8, max: usize) -> Result<Vec<u8>, String> {
    let mut q = quality;
    loop {
        let j = jpeg(frame, q)?;
        if j.len() <= max || q <= 30 {
            return Ok(j);
        }
        q -= 10;
    }
}

pub fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 & 0xF8) << 8) | ((g as u16 & 0xFC) << 3) | (b as u16 >> 3)
}

/// 16-bit pixels, row by row. `big_endian` picks the byte order.
pub fn rgb565_rows(frame: &RgbaImage, big_endian: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity((frame.width() * frame.height() * 2) as usize);
    for p in frame.pixels() {
        let v = rgb565(p[0], p[1], p[2]);
        out.extend_from_slice(&if big_endian { v.to_be_bytes() } else { v.to_le_bytes() });
    }
    out
}

/// 16-bit little-endian pixels, column by column (G19).
pub fn rgb565_columns_le(frame: &RgbaImage) -> Vec<u8> {
    let (w, h) = frame.dimensions();
    let mut out = Vec::with_capacity((w * h * 2) as usize);
    for x in 0..w {
        for y in 0..h {
            let p = frame.get_pixel(x, y);
            out.extend_from_slice(&rgb565(p[0], p[1], p[2]).to_le_bytes());
        }
    }
    out
}

/// Open the first HID interface of a device that accepts `probe` as an
/// output report. Devices with several collections take big reports on
/// only one of them, and Windows rejects a write of the wrong length.
pub fn open_hid_accepting(
    paths: &[std::ffi::CString],
    probe: impl Fn(&hidapi::HidDevice) -> bool,
) -> Result<hidapi::HidDevice, String> {
    let api = HidApi::new().map_err(|e| e.to_string())?;
    let mut last = "no HID interface".to_string();
    for p in paths {
        match api.open_path(p) {
            Ok(d) if probe(&d) => return Ok(d),
            Ok(_) => last = "the screen did not accept a frame on this interface".into(),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb565_packs() {
        assert_eq!(rgb565(255, 255, 255), 0xFFFF);
        assert_eq!(rgb565(255, 0, 0), 0xF800);
        assert_eq!(rgb565(0, 255, 0), 0x07E0);
        assert_eq!(rgb565(0, 0, 255), 0x001F);
    }

    #[test]
    fn column_order() {
        let mut img = RgbaImage::new(2, 2);
        img.put_pixel(1, 0, image::Rgba([255, 0, 0, 255])); // x=1, y=0
        let v = rgb565_columns_le(&img);
        // Column 0 (two pixels) first, then column 1 starting with y=0.
        assert_eq!(&v[4..6], &0xF800u16.to_le_bytes());
    }
}
