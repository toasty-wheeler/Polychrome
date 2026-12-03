//! Live graphics card readings from NVML (nvml.dll ships with the NVIDIA
//! driver), for the AORUS LCD preview: the panel shows the same values.

use std::ffi::c_void;

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub temp_c: u32,
    pub core_mhz: u32,
    pub usage_pct: u32,
    pub fan_pct: u32,
    pub mem_mhz: u32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
    pub power_w: f32,
}

type Init = unsafe extern "C" fn() -> i32;
type Handle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type U32Arg = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type U32 = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type Util = unsafe extern "C" fn(*mut c_void, *mut [u32; 2]) -> i32;
type Mem = unsafe extern "C" fn(*mut c_void, *mut [u64; 3]) -> i32;

pub struct Nvml {
    dev: *mut c_void,
    temp: U32Arg,
    clock: U32Arg,
    util: Util,
    fan: U32,
    mem: Mem,
    power: U32,
}

unsafe impl Send for Nvml {}

impl Nvml {
    pub fn open() -> Option<Nvml> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
        unsafe {
            let lib = LoadLibraryA(c"nvml.dll".as_ptr() as _);
            if lib.is_null() {
                return None;
            }
            macro_rules! f {
                ($n:literal, $t:ty) => {
                    std::mem::transmute::<_, $t>(GetProcAddress(lib, concat!($n, "\0").as_ptr())?)
                };
            }
            let init: Init = f!("nvmlInit_v2", Init);
            if init() != 0 {
                return None;
            }
            let handle: Handle = f!("nvmlDeviceGetHandleByIndex_v2", Handle);
            let mut dev = std::ptr::null_mut();
            if handle(0, &mut dev) != 0 {
                return None;
            }
            Some(Nvml {
                dev,
                temp: f!("nvmlDeviceGetTemperature", U32Arg),
                clock: f!("nvmlDeviceGetClockInfo", U32Arg),
                util: f!("nvmlDeviceGetUtilizationRates", Util),
                fan: f!("nvmlDeviceGetFanSpeed", U32),
                mem: f!("nvmlDeviceGetMemoryInfo", Mem),
                power: f!("nvmlDeviceGetPowerUsage", U32),
            })
        }
    }

    pub fn read(&self) -> Stats {
        let mut s = Stats::default();
        unsafe {
            (self.temp)(self.dev, 0, &mut s.temp_c);
            (self.clock)(self.dev, 0, &mut s.core_mhz);
            (self.clock)(self.dev, 2, &mut s.mem_mhz);
            let mut u = [0u32; 2];
            if (self.util)(self.dev, &mut u) == 0 {
                s.usage_pct = u[0];
            }
            (self.fan)(self.dev, &mut s.fan_pct);
            let mut m = [0u64; 3];
            if (self.mem)(self.dev, &mut m) == 0 {
                s.vram_used_mb = (m[2] >> 20) as u32;
                s.vram_total_mb = (m[0] >> 20) as u32;
            }
            let mut mw = 0u32;
            if (self.power)(self.dev, &mut mw) == 0 {
                s.power_w = mw as f32 / 1000.0;
            }
        }
        s
    }
}

/// Plausible numbers for demo mode.
pub fn demo(t: f32) -> Stats {
    Stats {
        temp_c: (58.0 + 6.0 * (t * 0.2).sin()) as u32,
        core_mhz: (1830.0 + 60.0 * (t * 0.7).sin()) as u32,
        usage_pct: (72.0 + 20.0 * (t * 0.4).sin()) as u32,
        fan_pct: 48,
        mem_mhz: 9501,
        vram_used_mb: 5210,
        vram_total_mb: 8192,
        power_w: 214.0 + 30.0 * (t * 0.5).sin(),
    }
}
