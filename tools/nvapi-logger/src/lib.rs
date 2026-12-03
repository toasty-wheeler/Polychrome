//! Stand-in for NVIDIA's `nvapi64.dll` (or `nvapi.dll` when built 32-bit).
//!
//! Put it next to the exe of an RGB tool (RGB Fusion, ...). Windows loads it
//! instead of the driver's copy; it loads the real one from the system folder,
//! hands out the real functions for everything, and wraps the I2C calls so
//! every packet sent to the card is written to `nvapi-log.txt` (next to this
//! DLL, or in %TEMP% if that folder is not writable).

use std::collections::HashSet;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GetProcAddress, LoadLibraryW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

#[cfg(target_pointer_width = "64")]
const REAL_DLL: &str = "nvapi64.dll";
#[cfg(target_pointer_width = "32")]
const REAL_DLL: &str = "nvapi.dll";

const ID_I2C_WRITE_EX: u32 = 0x283A_C65A;
const ID_I2C_READ_EX: u32 = 0x4D7B_0709;
const ID_I2C_WRITE: u32 = 0xE812_EB07;
const ID_I2C_READ: u32 = 0x2FDE_12C5;

type Qi = unsafe extern "C" fn(u32) -> *mut c_void;
type I2cEx = unsafe extern "C" fn(*mut c_void, *mut I2cInfo, *mut u32) -> i32;
type I2c = unsafe extern "C" fn(*mut c_void, *mut I2cInfo) -> i32;

/// NV_I2C_INFO v2/v3 (v3 adds the last two fields).
#[repr(C)]
pub struct I2cInfo {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    dev_address: u8,
    reg_address: *const u8,
    reg_addr_size: u32,
    data: *mut u8,
    size: u32,
    speed: u32,
    speed_khz: u32,
    port_id: u8,
    is_port_id_set: u32,
}

static REAL_QI: AtomicUsize = AtomicUsize::new(0);
static WRITE_EX: AtomicUsize = AtomicUsize::new(0);
static READ_EX: AtomicUsize = AtomicUsize::new(0);
static WRITE: AtomicUsize = AtomicUsize::new(0);
static READ: AtomicUsize = AtomicUsize::new(0);

struct Log {
    file: Option<std::fs::File>,
    start: Instant,
    seen: HashSet<u32>,
}

fn log() -> &'static Mutex<Log> {
    static L: OnceLock<Mutex<Log>> = OnceLock::new();
    L.get_or_init(|| {
        let mut file = None;
        for dir in [own_dir(), std::env::var_os("TEMP").map(Into::into)].into_iter().flatten() {
            let path: std::path::PathBuf = std::path::Path::new(&dir).join("nvapi-log.txt");
            if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                file = Some(f);
                break;
            }
        }
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let mut l = Log { file, start: Instant::now(), seen: HashSet::new() };
        line(&mut l, &format!("---- loaded into {exe} ({}-bit)", usize::BITS));
        Mutex::new(l)
    })
}

fn line(l: &mut Log, s: &str) {
    let t = l.start.elapsed().as_secs_f64();
    if let Some(f) = l.file.as_mut() {
        let _ = writeln!(f, "{t:10.3} {s}");
        let _ = f.flush();
    }
}

fn say(s: &str) {
    if let Ok(mut l) = log().lock() {
        line(&mut l, s);
    }
}

fn own_dir() -> Option<std::path::PathBuf> {
    unsafe {
        let mut h = std::ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, own_dir as *const u16, &mut h) == 0 {
            return None;
        }
        let mut buf = [0u16; 1024];
        let n = GetModuleFileNameW(h, buf.as_mut_ptr(), buf.len() as u32) as usize;
        let p = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        p.parent().map(|d| d.to_path_buf())
    }
}

fn real_qi() -> Option<Qi> {
    let mut p = REAL_QI.load(Ordering::Acquire);
    if p == 0 {
        unsafe {
            let mut buf = [0u16; 512];
            let n = GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) as usize;
            let path = format!("{}\\{REAL_DLL}", String::from_utf16_lossy(&buf[..n]));
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let m = LoadLibraryW(wide.as_ptr());
            if m.is_null() {
                say(&format!("could not load the real {path}"));
                return None;
            }
            let f = GetProcAddress(m, c"nvapi_QueryInterface".as_ptr().cast());
            match f {
                Some(f) => p = f as usize,
                None => {
                    say("real DLL has no nvapi_QueryInterface");
                    return None;
                }
            }
            say(&format!("forwarding to {path}"));
        }
        REAL_QI.store(p, Ordering::Release);
    }
    Some(unsafe { std::mem::transmute::<usize, Qi>(p) })
}

fn hex(p: *const u8, n: u32) -> String {
    if p.is_null() || n == 0 {
        return "-".into();
    }
    let n = n.min(64) as usize;
    let s = unsafe { std::slice::from_raw_parts(p, n) };
    s.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

unsafe fn describe(kind: &str, i: *const I2cInfo, r: i32) {
    if i.is_null() {
        say(&format!("{kind} (no info) -> {r}"));
        return;
    }
    let i = &*i;
    let ver = i.version >> 16;
    let port = if ver >= 3 && i.is_port_id_set != 0 { format!("port {}", i.port_id) } else { "port ?".into() };
    let more = if i.size > 64 { format!(" (+{} more)", i.size - 64) } else { String::new() };
    say(&format!(
        "{kind} {port} addr 0x{:02X} reg [{}] data [{}]{more} -> {r}",
        i.dev_address >> 1,
        hex(i.reg_address, i.reg_addr_size),
        hex(i.data, i.size)
    ));
}

unsafe extern "C" fn write_ex(gpu: *mut c_void, info: *mut I2cInfo, unk: *mut u32) -> i32 {
    let f: I2cEx = std::mem::transmute(WRITE_EX.load(Ordering::Acquire));
    let r = f(gpu, info, unk);
    describe("W", info, r);
    r
}

unsafe extern "C" fn read_ex(gpu: *mut c_void, info: *mut I2cInfo, unk: *mut u32) -> i32 {
    let f: I2cEx = std::mem::transmute(READ_EX.load(Ordering::Acquire));
    let r = f(gpu, info, unk);
    describe("R", info, r);
    r
}

unsafe extern "C" fn write_plain(gpu: *mut c_void, info: *mut I2cInfo) -> i32 {
    let f: I2c = std::mem::transmute(WRITE.load(Ordering::Acquire));
    let r = f(gpu, info);
    describe("W(old)", info, r);
    r
}

unsafe extern "C" fn read_plain(gpu: *mut c_void, info: *mut I2cInfo) -> i32 {
    let f: I2c = std::mem::transmute(READ.load(Ordering::Acquire));
    let r = f(gpu, info);
    describe("R(old)", info, r);
    r
}

/// The only export of the real DLL: every other function is looked up by id.
#[no_mangle]
pub unsafe extern "C" fn nvapi_QueryInterface(id: u32) -> *mut c_void {
    let Some(qi) = real_qi() else {
        return std::ptr::null_mut();
    };
    let real = qi(id);
    if let Ok(mut l) = log().lock() {
        if l.seen.insert(id) {
            line(&mut l, &format!("asked for function 0x{id:08X}{}", if real.is_null() { " (not in driver)" } else { "" }));
        }
    }
    if real.is_null() {
        return real;
    }
    let (slot, wrapper): (&AtomicUsize, usize) = match id {
        ID_I2C_WRITE_EX => (&WRITE_EX, write_ex as I2cEx as usize),
        ID_I2C_READ_EX => (&READ_EX, read_ex as I2cEx as usize),
        ID_I2C_WRITE => (&WRITE, write_plain as I2c as usize),
        ID_I2C_READ => (&READ, read_plain as I2c as usize),
        _ => return real,
    };
    slot.store(real as usize, Ordering::Release);
    wrapper as *mut c_void
}
