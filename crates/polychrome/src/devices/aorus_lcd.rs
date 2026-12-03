//! The "LCD Edge View" side screen on GIGABYTE AORUS RTX 30-series cards.
//!
//! The panel sits at I2C address 0x61 on the GPU's I2C port 1 (the RGB
//! controller shares that bus), reached through NVIDIA's NvAPI I2C calls.
//! Every command is one 256-byte write: `[opcode, CB 55 AC 38, args…, 0…]`;
//! queries are that write followed by a 4-byte read. Protocol from
//! whiwoon/aorus-rtx30-lcd (MIT), which documents it for the RTX 3090 XTREME.
//!
//! Only queries live here so far; nothing writes to the panel's flash.

use std::ffi::c_void;

pub const ADDR: u8 = 0x61;

/// Set while an upload runs, so OpenRGB leaves the GPU's I2C bus alone.
pub static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const MAGIC: [u8; 4] = [0xCB, 0x55, 0xAC, 0x38];
const PACKET: usize = 256;

pub const Q_FIRMWARE: u8 = 0xD6;
pub const Q_STATE: u8 = 0xDE;
pub const Q_OVERLAY: u8 = 0xDF;
pub const Q_UPLOAD: u8 = 0xD7;

pub fn packet(op: u8, args: &[u8]) -> [u8; PACKET] {
    let mut p = [0u8; PACKET];
    p[0] = op;
    p[1..5].copy_from_slice(&MAGIC);
    p[5..5 + args.len()].copy_from_slice(args);
    p
}

// ---------------------------------------------------------------------------
// NvAPI (nvapi64.dll, functions looked up by id through nvapi_QueryInterface)

#[repr(C)]
struct I2cInfoV3 {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    dev_address: u8, // 8-bit form (7-bit address << 1)
    reg_address: *const u8,
    reg_addr_size: u32,
    data: *mut u8,
    size: u32,
    speed: u32,     // deprecated, must be 0xFFFF
    speed_khz: u32, // NVAPI_I2C_SPEED_DEFAULT = 0
    port_id: u8,
    is_port_id_set: u32,
}

type QueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
type Initialize = unsafe extern "C" fn() -> i32;
type EnumGpus = unsafe extern "C" fn(*mut *mut c_void, *mut u32) -> i32;
type PciIds = unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32, *mut u32, *mut u32) -> i32;
type I2cEx = unsafe extern "C" fn(*mut c_void, *mut I2cInfoV3, *mut u32) -> i32;

pub struct Nv {
    gpu: *mut c_void,
    pub subsystem: u32,
    pub device: u32,
    write: I2cEx,
    read: I2cEx,
}

unsafe impl Send for Nv {}

impl Nv {
    /// The first NVIDIA GPU whose board is made by GIGABYTE (subsystem vendor 0x1458).
    pub fn open_gigabyte() -> Result<Nv, String> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
        unsafe {
            let lib = LoadLibraryA(c"nvapi64.dll".as_ptr() as _);
            if lib.is_null() {
                return Err("no NVIDIA driver (nvapi64.dll)".into());
            }
            let qi = GetProcAddress(lib, c"nvapi_QueryInterface".as_ptr() as _)
                .ok_or("nvapi_QueryInterface missing")?;
            let qi: QueryInterface = std::mem::transmute(qi);
            let get = |id: u32| {
                let p = qi(id);
                if p.is_null() {
                    Err(format!("NvAPI function {id:08X} missing"))
                } else {
                    Ok(p)
                }
            };
            let init: Initialize = std::mem::transmute(get(0x0150_E828)?);
            let enum_gpus: EnumGpus = std::mem::transmute(get(0xE5AC_921F)?);
            let pci: PciIds = std::mem::transmute(get(0x2DDF_B66E)?);
            let write: I2cEx = std::mem::transmute(get(0x283A_C65A)?);
            let read: I2cEx = std::mem::transmute(get(0x4D7B_0709)?);
            let r = init();
            if r != 0 {
                return Err(format!("NvAPI_Initialize failed ({r})"));
            }
            let mut gpus = [std::ptr::null_mut(); 64];
            let mut n = 0u32;
            if enum_gpus(gpus.as_mut_ptr(), &mut n) != 0 {
                return Err("NvAPI_EnumPhysicalGPUs failed".into());
            }
            for &g in &gpus[..n as usize] {
                let (mut dev, mut sub, mut rev, mut ext) = (0, 0, 0, 0);
                if pci(g, &mut dev, &mut sub, &mut rev, &mut ext) == 0 && sub & 0xFFFF == 0x1458 {
                    return Ok(Nv {
                        gpu: g,
                        subsystem: sub,
                        device: dev,
                        write,
                        read,
                    });
                }
            }
            Err("no GIGABYTE NVIDIA card".into())
        }
    }

    fn info(addr: u8, reg: &[u8], data: *mut u8, size: usize) -> I2cInfoV3 {
        I2cInfoV3 {
            version: std::mem::size_of::<I2cInfoV3>() as u32 | (3 << 16),
            display_mask: 0,
            is_ddc_port: 0,
            dev_address: addr << 1,
            reg_address: if reg.is_empty() {
                std::ptr::null()
            } else {
                reg.as_ptr()
            },
            reg_addr_size: reg.len() as u32,
            data,
            size: size as u32,
            speed: 0xFFFF,
            speed_khz: 0,
            port_id: 1,
            is_port_id_set: 1,
        }
    }

    /// Plain write of `data` to the device.
    pub fn write(&self, addr: u8, data: &[u8]) -> Result<(), String> {
        let mut buf = data.to_vec();
        let mut info = Self::info(addr, &[], buf.as_mut_ptr(), buf.len());
        let mut unknown = 0u32;
        let r = unsafe { (self.write)(self.gpu, &mut info, &mut unknown) };
        if r == 0 {
            Ok(())
        } else {
            Err(format!("I2C write failed ({r})"))
        }
    }

    /// Write `out` then read `n` bytes after a repeated start (one transaction).
    pub fn write_read(&self, addr: u8, out: &[u8], n: usize) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; n];
        let mut info = Self::info(addr, out, buf.as_mut_ptr(), n);
        let mut unknown = 0u32;
        let r = unsafe { (self.read)(self.gpu, &mut info, &mut unknown) };
        if r == 0 {
            Ok(buf)
        } else {
            Err(format!("I2C read failed ({r})"))
        }
    }

    /// Plain read of `n` bytes.
    pub fn read(&self, addr: u8, n: usize) -> Result<Vec<u8>, String> {
        self.write_read(addr, &[], n)
    }
}

/// Ask the panel something: tries the combined write+read first, then a
/// separate write and read.
pub fn query(nv: &Nv, op: u8) -> Result<[u8; 4], String> {
    let p = packet(op, &[]);
    let r = match nv.write_read(ADDR, &p, 4) {
        Ok(r) if r[0] == op => r,
        first => {
            nv.write(ADDR, &p)?;
            std::thread::sleep(std::time::Duration::from_millis(20));
            let r = nv.read(ADDR, 4)?;
            if r[0] != op {
                return Err(format!(
                    "no answer (combined: {first:02X?}, separate: {r:02X?})"
                ));
            }
            r
        }
    };
    Ok([r[0], r[1], r[2], r[3]])
}

/// `Polychrome.exe --lcd-probe <out file>`: read-only queries, results to a file.
pub fn probe_cli(out: Option<&str>) -> i32 {
    let mut lines = Vec::new();
    let code = match Nv::open_gigabyte() {
        Err(e) => {
            lines.push(e);
            1
        }
        Ok(nv) => {
            lines.push(format!(
                "GPU device {:08X} subsystem {:08X}",
                nv.device, nv.subsystem
            ));
            match query(&nv, Q_FIRMWARE) {
                Err(e) => {
                    lines.push(format!("firmware query: {e} -- nothing else sent"));
                    2
                }
                Ok(f) => {
                    lines.push(format!("firmware: {f:02X?} = F{}.{}", f[1] >> 4, f[1] & 15));
                    for (name, op) in [
                        ("state", Q_STATE),
                        ("overlay", Q_OVERLAY),
                        ("upload", Q_UPLOAD),
                    ] {
                        lines.push(format!("{name}: {:02X?}", query(&nv, op)));
                    }
                    0
                }
            }
        }
    };
    let text = lines.join("\n");
    match out {
        Some(p) => {
            let _ = std::fs::write(p, &text);
        }
        None => println!("{text}"),
    }
    code
}

// ---------------------------------------------------------------------------
// Writes and uploads

pub const W: usize = 320;
pub const H: usize = 170;
pub const MODE_GIF: u8 = 5;
pub const MODE_CHIBI: u8 = 6;
const BOUNCE_MODE: u8 = 0;

pub fn command(nv: &Nv, op: u8, args: &[u8]) -> Result<(), String> {
    nv.write(ADDR, &packet(op, args))
}

/// E3: live values for the panel's stat overlay, which can't read the GPU
/// itself. `[temp u8][clock u16][usage u8][fan u16][vram clock u16]
/// [vram % u8][fps u16][power u16]`, big-endian (whiwoon/aorus-rtx30-lcd).
pub fn sensor_args(s: &crate::gpu_stats::Stats) -> Vec<u8> {
    let u8_ = |v: u32| v.min(255) as u8;
    let u16_ = |v: u32| (v.min(65535) as u16).to_be_bytes();
    let vram = if s.vram_total_mb > 0 { (s.vram_used_mb as u64 * 100 / s.vram_total_mb as u64) as u32 } else { 0 };
    let mut a = vec![u8_(s.temp_c)];
    a.extend(u16_(s.core_mhz));
    a.push(u8_(s.usage_pct));
    a.extend(u16_(s.fan_pct));
    a.extend(u16_(s.mem_mhz));
    a.push(u8_(vram));
    a.extend(u16_(0)); // fps: not known outside the game
    a.extend(u16_(s.power_w.max(0.0).round() as u32));
    a
}

/// E5: show built-in mode `m` (0 faith1, 1 faith2, 2 faith3, 3 image, 4 text,
/// 5 gif, 6 chibi).
pub fn set_mode(nv: &Nv, m: u8) -> Result<(), String> {
    command(nv, 0xE5, &[m + 1])
}

pub fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

/// The panel's RLE (fmt 3): u16 LE head, bit 15 = run of one pixel,
/// otherwise a literal of `count` pixels; count 1..=0x7FFF.
pub fn rle(px: &[u16]) -> Vec<u8> {
    fn flush(lit: &mut Vec<u16>, out: &mut Vec<u8>) {
        for chunk in lit.chunks(0x7FFF) {
            out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            for p in chunk {
                out.extend_from_slice(&p.to_le_bytes());
            }
        }
        lit.clear();
    }
    let mut out = Vec::new();
    let mut lit: Vec<u16> = Vec::new();
    let mut i = 0;
    while i < px.len() {
        let mut j = i + 1;
        while j < px.len() && px[j] == px[i] && j - i < 0x7FFF {
            j += 1;
        }
        if j - i >= 3 {
            flush(&mut lit, &mut out);
            out.extend_from_slice(&((j - i) as u16 | 0x8000).to_le_bytes());
            out.extend_from_slice(&px[i].to_le_bytes());
            i = j;
        } else {
            lit.push(px[i]);
            i += 1;
        }
    }
    flush(&mut lit, &mut out);
    out
}

/// Container: u16 LE count, then per frame [u32 LE inclusive end offset
/// (absolute), u16 w, u16 h, u16 fmt], then the frame data.
pub fn container(frames: &[Vec<u8>], fmt: u16) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    let mut end = 2 + 10 * frames.len();
    for f in frames {
        end += f.len();
        out.extend_from_slice(&((end - 1) as u32).to_le_bytes());
        out.extend_from_slice(&(W as u16).to_le_bytes());
        out.extend_from_slice(&(H as u16).to_le_bytes());
        out.extend_from_slice(&fmt.to_le_bytes());
    }
    for f in frames {
        out.extend_from_slice(f);
    }
    out
}

fn erase_mode(size: usize) -> u8 {
    if size >= 20480 {
        2
    } else {
        1
    }
}

pub fn erase_wait(size: usize) -> f32 {
    if erase_mode(size) == 2 {
        size.div_ceil(65536) as f32 * 2.0
    } else {
        size.div_ceil(4096) as f32 * 0.4
    }
}

fn pause(s: f32) {
    std::thread::sleep(std::time::Duration::from_secs_f32(s));
}

/// Upload an animation into the GIF slot and show it, with the sequence and
/// timings of aorus_lcd.py. Never saves (AA), so a power cycle returns the
/// panel to its saved mode. If a page fails it closes the upload and goes back
/// to `fallback_mode`.
pub fn upload_gif(
    nv: &Nv,
    frames: usize,
    blob: &[u8],
    delay_ms: u8,
    fallback_mode: u8,
    log: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let size = blob.len();
    let pages = size / 256 + 1;
    log(format!(
        "container {size} bytes, {frames} frames, {pages} pages, erase mode {}",
        erase_mode(size)
    ));
    set_mode(nv, MODE_GIF)?;
    pause(0.5);
    pause(2.0);
    command(nv, 0xF2, &[1])?;
    log("begin marker sent".into());
    pause(0.5);
    let mut h = Vec::new();
    h.extend_from_slice(&0u32.to_be_bytes()); // GIF flash address
    h.push(2); // storage
    h.extend_from_slice(&(pages as u32).to_be_bytes());
    h.extend_from_slice(&(frames as u16).to_be_bytes());
    h.push(delay_ms);
    h.push(erase_mode(size));
    h.push(0);
    command(nv, 0xF1, &h)?;
    log(format!(
        "header sent; waiting {:.1}s for the erase",
        erase_wait(size) + 1.0
    ));
    pause(erase_wait(size));
    pause(1.0);
    let mut data = blob.to_vec();
    data.resize(pages * 256, 0);
    let mut retries = 0;
    for (i, page) in data.chunks(256).enumerate() {
        let mut ok = false;
        for attempt in 0..=8 {
            match nv.write(ADDR, page) {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) => {
                    retries += 1;
                    log(format!("page {i} attempt {attempt}: {e}"));
                    pause(0.25);
                }
            }
        }
        if !ok {
            log("giving up: closing the upload and returning to the previous mode".into());
            pause(0.5);
            let _ = command(nv, 0xF2, &[2]);
            pause(0.5);
            let _ = set_mode(nv, fallback_mode);
            return Err(format!("page {i} failed"));
        }
        if i % 8 == 0 {
            progress(i as f32 / pages as f32);
        }
        pause(0.001);
    }
    log(format!("{pages} pages written ({retries} retries)"));
    pause(0.5);
    command(nv, 0xF2, &[2])?;
    log("end marker sent".into());
    pause(0.5);
    set_mode(nv, BOUNCE_MODE)?;
    pause(1.0);
    set_mode(nv, MODE_GIF)?;
    pause(0.5);
    log("GIF mode selected".into());
    Ok(())
}

/// Test animation: rainbow bands scrolling down. Horizontal bands compress to
/// a few RLE runs per frame, so it stays far below 20 KB (small-sector erase).
pub fn test_frames(n: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|f| {
            let mut px = Vec::with_capacity(W * H);
            for y in 0..H {
                let band = ((y + f * H / n) % H) * 8 / H;
                let c = chroma_types::Rgb::hue(band as f32 / 8.0);
                px.extend(std::iter::repeat_n(rgb565(c.r, c.g, c.b), W));
            }
            rle(&px)
        })
        .collect()
}

fn with_log(out: Option<&str>, f: impl FnOnce(&mut dyn FnMut(String)) -> i32) -> i32 {
    use std::io::Write;
    let mut file = out.and_then(|p| std::fs::File::create(p).ok());
    let start = std::time::Instant::now();
    let mut log = move |s: String| {
        let line = format!("[{:6.2}] {s}", start.elapsed().as_secs_f32());
        match file.as_mut() {
            Some(f) => {
                let _ = writeln!(f, "{line}");
                let _ = f.flush();
            }
            None => println!("{line}"),
        }
    };
    f(&mut log)
}

/// `--lcd-test-gif <log>`: one test upload, with checks before and after.
pub fn test_gif_cli(out: Option<&str>) -> i32 {
    with_log(out, |log| {
        let nv = match Nv::open_gigabyte() {
            Ok(n) => n,
            Err(e) => {
                log(e);
                return 1;
            }
        };
        let fw = match query(&nv, Q_FIRMWARE) {
            Ok(f) => f,
            Err(e) => {
                log(format!("no answer from the panel ({e}); nothing sent"));
                return 2;
            }
        };
        log(format!("firmware F{}.{}", fw[1] >> 4, fw[1] & 15));
        let before = query(&nv, Q_STATE);
        log(format!("state before: {before:02X?}"));
        let busy = query(&nv, Q_UPLOAD);
        log(format!("upload state before: {busy:02X?}"));
        if !matches!(busy, Ok(r) if r[1] == 0) {
            log("panel not idle; nothing sent".into());
            return 3;
        }
        let fallback = match before {
            Ok(r) if (1..=7).contains(&r[1]) => r[1] - 1,
            _ => MODE_CHIBI,
        };
        let frames = test_frames(16);
        let blob = container(&frames, 3);
        if blob.len() >= 20480 {
            log("test container too big for the small-erase path; nothing sent".into());
            return 4;
        }
        let r = upload_gif(&nv, frames.len(), &blob, 80, fallback, log, &mut |_| {});
        pause(1.0);
        log(format!("result: {r:?}"));
        log(format!("state after: {:02X?}", query(&nv, Q_STATE)));
        log(format!("upload state after: {:02X?}", query(&nv, Q_UPLOAD)));
        if r.is_ok() {
            0
        } else {
            5
        }
    })
}

/// `--lcd-mode <n> <log>`: switch to a built-in mode (recovery; no flash write).
pub fn mode_cli(m: Option<&str>, out: Option<&str>) -> i32 {
    with_log(out, |log| {
        let Some(m) = m.and_then(|m| m.parse::<u8>().ok()).filter(|m| *m <= 6) else {
            log("mode must be 0..=6".into());
            return 1;
        };
        let nv = match Nv::open_gigabyte() {
            Ok(n) => n,
            Err(e) => {
                log(e);
                return 1;
            }
        };
        if let Err(e) = query(&nv, Q_FIRMWARE) {
            log(format!("no answer from the panel ({e}); nothing sent"));
            return 2;
        }
        let r = set_mode(&nv, m);
        pause(0.5);
        log(format!(
            "set mode {m}: {r:?}; state now {:02X?}",
            query(&nv, Q_STATE)
        ));
        if r.is_ok() {
            0
        } else {
            3
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn still_container_head_matches_reference() {
        let c = super::container(&[vec![0u8; 108800]], 1);
        assert_eq!(&c[..12], &[1, 0, 0x0b, 0xa9, 1, 0, 0x40, 1, 0xaa, 0, 1, 0]);
    }

    #[test]
    fn rle_runs_and_literals() {
        let px = [7u16, 7, 7, 7, 1, 2];
        assert_eq!(super::rle(&px), vec![4, 0x80, 7, 0, 2, 0, 1, 0, 2, 0]);
        let f = super::test_frames(16);
        assert!(super::container(&f, 3).len() < 20480);
    }

    #[test]
    fn packet_matches_reference() {
        let s = crate::gpu_stats::Stats { temp_c: 61, core_mhz: 1905, usage_pct: 97, fan_pct: 55, mem_mhz: 9501, vram_used_mb: 4096, vram_total_mb: 8192, power_w: 250.4 };
        assert_eq!(super::sensor_args(&s), vec![61, 0x07, 0x71, 97, 0, 55, 0x25, 0x1D, 50, 0, 0, 0, 250]);
        let p = super::packet(0xE5, &[4]);
        assert_eq!(&p[..7], &[0xE5, 0xCB, 0x55, 0xAC, 0x38, 4, 0]);
        assert_eq!(p.len(), 256);
    }
}
