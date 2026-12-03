//! Live inputs for reactive effects: key presses (Ripple, Reactive), what the
//! speakers play (Audio meter) and the main screen (Ambient).
//!
//! Each source only runs while an effect asks for it: `touch()` starts it and
//! it stops by itself a few seconds after the last touch. Nothing is logged
//! or stored; key presses are kept in memory for a few seconds as keyboard
//! grid cells only, to light the matching key.

use chroma_types::Rgb;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const IDLE_STOP: Duration = Duration::from_secs(4);

// ----------------------------------------------------------------------
// Keys
// ----------------------------------------------------------------------

pub mod keys {
    use super::*;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, KillTimer, PostThreadMessageW,
        SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
        MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
    };

    /// A press: keyboard grid cell (row, col) and when.
    #[derive(Clone, Copy)]
    pub struct Press {
        pub cell: (u8, u8),
        pub at: Instant,
        /// Running count, to pick colours per press.
        pub n: u32,
    }

    struct State {
        running: bool,
        touched: Instant,
        presses: VecDeque<Press>,
        down: [bool; 256],
        count: u32,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);
    static INJECT: AtomicBool = AtomicBool::new(false);

    /// Keep the hook alive and return presses from the last `max_age`.
    pub fn touch(max_age: Duration) -> Vec<Press> {
        let mut g = STATE.lock().unwrap();
        let st = g.get_or_insert_with(|| State {
            running: false,
            touched: Instant::now(),
            presses: VecDeque::new(),
            down: [false; 256],
            count: 0,
        });
        st.touched = Instant::now();
        if !st.running && !INJECT.load(Ordering::Relaxed) {
            st.running = true;
            std::thread::Builder::new()
                .name("keys".into())
                .spawn(hook_thread)
                .ok();
        }
        while st
            .presses
            .front()
            .map(|p| p.at.elapsed() > Duration::from_secs(8))
            .unwrap_or(false)
        {
            st.presses.pop_front();
        }
        st.presses
            .iter()
            .filter(|p| p.at.elapsed() <= max_age)
            .copied()
            .collect()
    }

    /// Self-test: record a press without the hook.
    pub fn inject(cell: (u8, u8)) {
        INJECT.store(true, Ordering::Relaxed);
        let _ = touch(Duration::ZERO);
        let mut g = STATE.lock().unwrap();
        let st = g.as_mut().unwrap();
        st.count += 1;
        let n = st.count;
        st.presses.push_back(Press { cell, at: Instant::now(), n });
    }

    fn record(vk: u32, extended: bool, down: bool) {
        let mut g = STATE.lock().unwrap();
        let Some(st) = g.as_mut() else { return };
        let i = (vk & 0xFF) as usize;
        let was = st.down[i];
        st.down[i] = down;
        if !down || was {
            return; // release or auto-repeat
        }
        if let Some(cell) = vk_cell(vk, extended) {
            st.count += 1;
            let n = st.count;
            st.presses.push_back(Press { cell, at: Instant::now(), n });
            if st.presses.len() > 128 {
                st.presses.pop_front();
            }
        }
    }

    unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code >= 0 {
            let k = &*(lp as *const KBDLLHOOKSTRUCT);
            let msg = wp as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if down || up {
                record(k.vkCode, k.flags & 1 != 0, down);
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wp, lp)
    }

    fn hook_thread() {
        unsafe {
            let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), std::ptr::null_mut(), 0);
            if h.is_null() {
                log::warn!("keyboard hook failed; Ripple/Reactive won't see key presses");
                if let Some(st) = STATE.lock().unwrap().as_mut() {
                    st.running = false;
                }
                return;
            }
            let tid = GetCurrentThreadId();
            let timer = SetTimer(std::ptr::null_mut(), 0, 1000, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_TIMER {
                    let idle = STATE
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|s| s.touched.elapsed() > IDLE_STOP)
                        .unwrap_or(true);
                    if idle {
                        PostThreadMessageW(tid, WM_QUIT, 0, 0);
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            KillTimer(std::ptr::null_mut(), timer);
            UnhookWindowsHookEx(h);
            if let Some(st) = STATE.lock().unwrap().as_mut() {
                st.running = false;
                st.down = [false; 256];
            }
        }
    }

    /// Virtual-key code to the Chroma keyboard grid cell (6x22).
    pub fn vk_cell(vk: u32, extended: bool) -> Option<(u8, u8)> {
        let rc = |r: u8, c: u8| Some((r, c));
        match vk {
            0x1B => rc(0, 1),
            0x70..=0x7B => rc(0, 3 + (vk - 0x70) as u8),
            0x2C => rc(0, 15),
            0x91 => rc(0, 16),
            0x13 => rc(0, 17),
            0xC0 => rc(1, 1),
            0x31..=0x39 => rc(1, 2 + (vk - 0x31) as u8),
            0x30 => rc(1, 11),
            0xBD => rc(1, 12),
            0xBB => rc(1, 13),
            0x08 => rc(1, 14),
            0x2D => rc(1, 15),
            0x24 => rc(1, 16),
            0x21 => rc(1, 17),
            0x90 => rc(1, 18),
            0x6F => rc(1, 19),
            0x6A => rc(1, 20),
            0x6D => rc(1, 21),
            0x09 => rc(2, 1),
            0xDB => rc(2, 12),
            0xDD => rc(2, 13),
            0xDC => rc(2, 14),
            0x2E => rc(2, 15),
            0x23 => rc(2, 16),
            0x22 => rc(2, 17),
            0x67 => rc(2, 18),
            0x68 => rc(2, 19),
            0x69 => rc(2, 20),
            0x6B => rc(2, 21),
            0x14 => rc(3, 1),
            0xBA => rc(3, 11),
            0xDE => rc(3, 12),
            0x0D if extended => rc(4, 21),
            0x0D => rc(3, 14),
            0x64 => rc(3, 18),
            0x65 => rc(3, 19),
            0x66 => rc(3, 20),
            0xA0 | 0x10 => rc(4, 1),
            0xE2 => rc(4, 2),
            0xBC => rc(4, 10),
            0xBE => rc(4, 11),
            0xBF => rc(4, 12),
            0xA1 => rc(4, 14),
            0x26 => rc(4, 16),
            0x61 => rc(4, 18),
            0x62 => rc(4, 19),
            0x63 => rc(4, 20),
            0xA2 | 0x11 => rc(5, 1),
            0x5B => rc(5, 2),
            0xA4 | 0x12 => rc(5, 3),
            0x20 => rc(5, 7),
            0xA5 => rc(5, 11),
            0x5C => rc(5, 12),
            0x5D => rc(5, 13),
            0xA3 => rc(5, 14),
            0x25 => rc(5, 15),
            0x28 => rc(5, 16),
            0x27 => rc(5, 17),
            0x60 => rc(5, 19),
            0x6E => rc(5, 20),
            0x41..=0x5A => {
                let ch = vk as u8;
                let rows: [(&[u8], u8, u8); 3] =
                    [(b"QWERTYUIOP", 2, 2), (b"ASDFGHJKL", 3, 2), (b"ZXCVBNM", 4, 3)];
                rows.iter().find_map(|(keys, r, c0)| {
                    keys.iter().position(|k| *k == ch).map(|i| (*r, c0 + i as u8))
                })
            }
            _ => None,
        }
    }
}

// ----------------------------------------------------------------------
// Audio (WASAPI loopback through cpal)
// ----------------------------------------------------------------------

pub mod audio {
    use super::*;

    pub const BANDS: usize = 16;

    #[derive(Clone, Copy, Default)]
    pub struct Level {
        /// Overall loudness 0..1 (before sensitivity).
        pub level: f32,
        pub bands: [f32; BANDS],
    }

    struct State {
        running: bool,
        touched: Instant,
        samples: VecDeque<f32>,
        rate: u32,
        last_data: Instant,
        smooth: Level,
        smoothed_at: Instant,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    const WINDOW: usize = 1024;

    /// Keep the capture running and get the current (smoothed) level.
    pub fn touch() -> Level {
        let mut g = STATE.lock().unwrap();
        let st = g.get_or_insert_with(|| State {
            running: false,
            touched: Instant::now(),
            samples: VecDeque::new(),
            rate: 48_000,
            last_data: Instant::now(),
            smooth: Level::default(),
            smoothed_at: Instant::now(),
        });
        st.touched = Instant::now();
        if !st.running {
            st.running = true;
            std::thread::Builder::new()
                .name("audio".into())
                .spawn(capture_thread)
                .ok();
        }
        let raw = if st.last_data.elapsed() > Duration::from_millis(250) {
            Level::default()
        } else {
            analyse(st.samples.make_contiguous(), st.rate)
        };
        let dt = st.smoothed_at.elapsed().as_secs_f32().min(0.5);
        st.smoothed_at = Instant::now();
        let ease = |cur: f32, new: f32| {
            // Fast attack, slower release.
            let k = if new > cur { 1.0 - (-dt * 30.0).exp() } else { 1.0 - (-dt * 6.0).exp() };
            cur + (new - cur) * k
        };
        st.smooth.level = ease(st.smooth.level, raw.level);
        for i in 0..BANDS {
            st.smooth.bands[i] = ease(st.smooth.bands[i], raw.bands[i]);
        }
        st.smooth
    }

    pub(crate) fn analyse(s: &[f32], rate: u32) -> Level {
        if s.len() < 64 {
            return Level::default();
        }
        let s = &s[s.len().saturating_sub(WINDOW)..];
        let rms = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
        // Loudness in dB mapped to 0..1 over -50..-6 dBFS.
        let db = |v: f32| 20.0 * v.max(1e-6).log10();
        let level = ((db(rms) + 50.0) / 44.0).clamp(0.0, 1.0);
        let mut bands = [0.0f32; BANDS];
        let n = s.len() as f32;
        for (b, out) in bands.iter_mut().enumerate() {
            // Log-spaced 50 Hz .. 12 kHz, Goertzel per band centre.
            let f = 50.0 * (12_000.0f32 / 50.0).powf(b as f32 / (BANDS - 1) as f32);
            let w = std::f32::consts::TAU * f / rate as f32;
            let coeff = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for (i, x) in s.iter().enumerate() {
                // Hann window.
                let win = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
                let s0 = x * win + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let mag = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0).sqrt() / (n / 4.0);
            // Treble is quieter; tilt it up a little.
            let tilt = 1.0 + b as f32 * 0.12;
            *out = ((db(mag * tilt) + 55.0) / 45.0).clamp(0.0, 1.0);
        }
        Level { level, bands }
    }

    fn push(data: &[f32], channels: usize) {
        let mut g = STATE.lock().unwrap();
        let Some(st) = g.as_mut() else { return };
        for frame in data.chunks(channels.max(1)) {
            st.samples.push_back(frame.iter().sum::<f32>() / frame.len() as f32);
        }
        while st.samples.len() > WINDOW * 2 {
            st.samples.pop_front();
        }
        st.last_data = Instant::now();
    }

    fn capture_thread() {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let stop = |why: &str| {
            if !why.is_empty() {
                log::warn!("audio meter: {why}");
            }
            if let Some(st) = STATE.lock().unwrap().as_mut() {
                st.running = false;
            }
        };
        let host = cpal::default_host();
        let Some(dev) = host.default_output_device() else {
            return stop("no playback device");
        };
        let cfg = match dev.default_output_config() {
            Ok(c) => c,
            Err(e) => return stop(&e.to_string()),
        };
        let channels = cfg.channels() as usize;
        if let Some(st) = STATE.lock().unwrap().as_mut() {
            st.rate = cfg.sample_rate().0;
        }
        let err = |e: cpal::StreamError| log::warn!("audio meter stream: {e}");
        // An input stream on an output device is WASAPI loopback.
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_input_stream(
                &cfg.config(),
                move |d: &[f32], _: &_| push(d, channels),
                err,
                None,
            ),
            cpal::SampleFormat::I16 => dev.build_input_stream(
                &cfg.config(),
                move |d: &[i16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|x| *x as f32 / 32768.0).collect();
                    push(&f, channels)
                },
                err,
                None,
            ),
            other => return stop(&format!("unsupported sample format {other:?}")),
        };
        let stream = match stream {
            Ok(s) => s,
            Err(e) => return stop(&e.to_string()),
        };
        if let Err(e) = stream.play() {
            return stop(&e.to_string());
        }
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let idle = STATE
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.touched.elapsed() > IDLE_STOP)
                .unwrap_or(true);
            if idle {
                break;
            }
        }
        drop(stream);
        stop("");
    }
}

// ----------------------------------------------------------------------
// Screen (GDI, primary monitor, downscaled)
// ----------------------------------------------------------------------

pub mod screen {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    pub const W: usize = 32;
    pub const H: usize = 18;

    #[derive(Clone)]
    pub struct Grid {
        pub px: Vec<[f32; 3]>,
    }

    impl Grid {
        pub fn at(&self, u: f32, v: f32) -> Rgb {
            let x = ((u.clamp(0.0, 1.0) * (W - 1) as f32).round()) as usize;
            let y = ((v.clamp(0.0, 1.0) * (H - 1) as f32).round()) as usize;
            let p = self.px[y * W + x];
            Rgb::new(p[0] as u8, p[1] as u8, p[2] as u8)
        }
        pub fn average(&self) -> Rgb {
            let mut s = [0.0f32; 3];
            for p in &self.px {
                for k in 0..3 {
                    s[k] += p[k];
                }
            }
            let n = self.px.len() as f32;
            Rgb::new((s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8)
        }
    }

    struct State {
        running: bool,
        touched: Instant,
        grid: Grid,
        /// 0..1: how much of the old frame to keep per capture.
        smoothing: f32,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    pub fn touch(smoothing: f32) -> Grid {
        let mut g = STATE.lock().unwrap();
        let st = g.get_or_insert_with(|| State {
            running: false,
            touched: Instant::now(),
            grid: Grid { px: vec![[0.0; 3]; W * H] },
            smoothing,
        });
        st.touched = Instant::now();
        st.smoothing = smoothing;
        if !st.running {
            st.running = true;
            std::thread::Builder::new()
                .name("screen".into())
                .spawn(capture_thread)
                .ok();
        }
        st.grid.clone()
    }

    fn capture_thread() {
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: W as i32,
                biHeight: -(H as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            let old = SelectObject(mem, bmp);
            SetStretchBltMode(mem, HALFTONE);
            loop {
                let (idle, k) = STATE
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|s| (s.touched.elapsed() > IDLE_STOP, s.smoothing))
                    .unwrap_or((true, 0.5));
                if idle || bits.is_null() {
                    break;
                }
                let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                if StretchBlt(mem, 0, 0, W as i32, H as i32, screen, 0, 0, sw, sh, SRCCOPY) != 0 {
                    let raw = std::slice::from_raw_parts(bits as *const u8, W * H * 4);
                    if let Some(st) = STATE.lock().unwrap().as_mut() {
                        for (i, p) in st.grid.px.iter_mut().enumerate() {
                            let new = [raw[i * 4 + 2] as f32, raw[i * 4 + 1] as f32, raw[i * 4] as f32];
                            for c in 0..3 {
                                p[c] = p[c] * k + new[c] * (1.0 - k);
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(66));
            }
            SelectObject(mem, old);
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            if let Some(st) = STATE.lock().unwrap().as_mut() {
                st.running = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_map_to_grid() {
        assert_eq!(keys::vk_cell(b'Q' as u32, false), Some((2, 2)));
        assert_eq!(keys::vk_cell(b'L' as u32, false), Some((3, 10)));
        assert_eq!(keys::vk_cell(b'M' as u32, false), Some((4, 9)));
        assert_eq!(keys::vk_cell(0x0D, true), Some((4, 21)));
    }

    #[test]
    fn tone_lands_in_its_band() {
        let rate = 48_000;
        let f = 50.0 * (12_000.0f32 / 50.0).powf(5.0 / 15.0);
        let s: Vec<f32> = (0..1024)
            .map(|i| 0.5 * (std::f32::consts::TAU * f * i as f32 / rate as f32).sin())
            .collect();
        let l = audio::analyse(&s, rate);
        let peak = (0..audio::BANDS).max_by(|a, b| l.bands[*a].total_cmp(&l.bands[*b])).unwrap();
        assert_eq!(peak, 5);
        assert!(l.level > 0.5);
    }
}
