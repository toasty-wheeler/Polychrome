//! Lights off while the PC sleeps. Devices on standby power (RAM, the
//! motherboard, the GPU on some boards) keep showing their last colour in
//! sleep, so on suspend the engine writes black to everything and Windows is
//! held until it has; on resume the engine writes the normal colours again.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

pub const AWAKE: u8 = 0;
/// Suspend is coming: the engine should write black to every device.
pub const GOING_TO_SLEEP: u8 = 1;
/// Everything has been written black.
pub const DARK: u8 = 2;
/// Woke up: the engine should write every device again.
pub const WOKE: u8 = 3;

pub static STATE: AtomicU8 = AtomicU8::new(AWAKE);

/// Time drivers that write from their own thread (the GPU) get to finish
/// after the engine has handed them black.
const SETTLE: Duration = Duration::from_millis(150);
/// How long Windows is held for the engine: it may be in the middle of a
/// frame, and RAM over SMBus is slow. Windows allows about two seconds.
const MAX_WAIT: Duration = Duration::from_millis(1500);

#[cfg(windows)]
unsafe extern "system" fn on_power(_ctx: *const core::ffi::c_void, kind: u32, _setting: *const core::ffi::c_void) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND};
    match kind {
        PBT_APMSUSPEND => {
            log::info!("PC going to sleep: lights off");
            STATE.store(GOING_TO_SLEEP, Ordering::SeqCst);
            // Windows waits for this callback before it suspends.
            let start = Instant::now();
            while STATE.load(Ordering::SeqCst) == GOING_TO_SLEEP && start.elapsed() < MAX_WAIT {
                std::thread::sleep(Duration::from_millis(5));
            }
            if STATE.load(Ordering::SeqCst) == GOING_TO_SLEEP {
                log::warn!("lights off for sleep: still busy after {} ms, Windows goes on", MAX_WAIT.as_millis());
            }
            std::thread::sleep(SETTLE);
        }
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
            if STATE.load(Ordering::SeqCst) != AWAKE {
                log::info!("PC woke up: lights back on");
                STATE.store(WOKE, Ordering::SeqCst);
            }
        }
        _ => {}
    }
    0
}

/// Ask Windows to tell us about sleep and wake.
pub fn watch() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS};
        use windows_sys::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;
        // Must stay alive as long as the registration.
        let params: &'static mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS =
            Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_power), Context: std::ptr::null_mut() }));
        let mut handle: *mut core::ffi::c_void = std::ptr::null_mut();
        let r = PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, params as *mut _ as _, &mut handle);
        if r != 0 {
            log::warn!("can't watch for sleep (error {r}): lights will stay on in sleep");
        }
    }
}
