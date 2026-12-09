//! Loads the iCUE SDK 4 build under Corsair's file name like a game would:
//! connect, wait for the session, list devices and LED positions, set colours,
//! and check they reach Polychrome. Run with `--features icue4`.
#![cfg(feature = "icue4")]
use chroma_types::{keys, BridgeMsg, ChromaKind};
use core::ffi::{c_char, c_void};
use std::net::TcpListener;
use std::sync::mpsc;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[repr(C)]
#[derive(Clone, Copy)]
struct DeviceInfo {
    ty: i32,
    id: [c_char; 128],
    serial: [c_char; 128],
    model: [c_char; 128],
    led_count: i32,
    channel_count: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LedPosition {
    id: u32,
    cx: f64,
    cy: f64,
}

#[repr(C)]
struct LedColor {
    id: u32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

unsafe extern "C" fn on_state(ctx: *mut c_void, ev: *const i32) {
    let tx = &*(ctx as *const mpsc::Sender<i32>);
    let _ = tx.send(*ev);
}

#[test]
fn game_session_reaches_polychrome() {
    let port = 54297;
    std::env::set_var("POLYCHROME_BRIDGE_PORT", port.to_string());
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let built = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("RzChromaSDK64.dll");
    assert!(built.exists(), "build the cdylib first: {}", built.display());
    let dir = std::env::temp_dir().join(format!("polychrome-icue4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("iCUESDK.x64_2019.dll");
    std::fs::copy(&built, &dll).unwrap();
    let wide: Vec<u16> = dll.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let h = LoadLibraryW(wide.as_ptr());
        assert!(!h.is_null());
        let get = |n: &str| GetProcAddress(h, format!("{n}\0").as_ptr()).unwrap_or_else(|| panic!("missing export {n}"));
        for n in [
            "CorsairConnect", "CorsairGetSessionDetails", "CorsairDisconnect", "CorsairGetDevices",
            "CorsairGetDeviceInfo", "CorsairGetLedPositions", "CorsairSubscribeForEvents",
            "CorsairUnsubscribeFromEvents", "CorsairConfigureKeyEvent", "CorsairGetDevicePropertyInfo",
            "CorsairReadDeviceProperty", "CorsairWriteDeviceProperty", "CorsairFreeProperty",
            "CorsairSetLedColors", "CorsairSetLedColorsBuffer", "CorsairSetLedColorsFlushBufferAsync",
            "CorsairGetLedColors", "CorsairSetLayerPriority", "CorsairGetLedLuidForKeyName",
            "CorsairRequestControl", "CorsairReleaseControl",
        ] {
            get(n);
        }
        type Handler = unsafe extern "C" fn(*mut c_void, *const i32);
        let connect: unsafe extern "C" fn(Handler, *mut c_void) -> i32 = std::mem::transmute(get("CorsairConnect"));
        let devices: unsafe extern "C" fn(*const i32, i32, *mut DeviceInfo, *mut i32) -> i32 =
            std::mem::transmute(get("CorsairGetDevices"));
        let positions: unsafe extern "C" fn(*const c_char, i32, *mut LedPosition, *mut i32) -> i32 =
            std::mem::transmute(get("CorsairGetLedPositions"));
        let set: unsafe extern "C" fn(*const c_char, i32, *const LedColor) -> i32 =
            std::mem::transmute(get("CorsairSetLedColors"));

        let (tx, rx) = mpsc::channel::<i32>();
        assert_eq!(connect(on_state, &tx as *const _ as *mut c_void), 0);
        let t = std::time::Duration::from_secs(2);
        assert_eq!(rx.recv_timeout(t), Ok(2)); // connecting
        assert_eq!(rx.recv_timeout(t), Ok(6)); // connected

        let keyboards = 0x01;
        let mut list = [DeviceInfo { ty: 0, id: [0; 128], serial: [0; 128], model: [0; 128], led_count: 0, channel_count: 0 }; 64];
        let mut n = 0;
        assert_eq!(devices(&keyboards, 64, list.as_mut_ptr(), &mut n), 0);
        assert_eq!(n, 1);
        let kb = list[0];
        let mut pos = vec![LedPosition { id: 0, cx: 0.0, cy: 0.0 }; 512];
        let mut np = 0;
        assert_eq!(positions(kb.id.as_ptr(), 512, pos.as_mut_ptr(), &mut np), 0);
        assert_eq!(np, kb.led_count);

        // Every key green.
        let colors: Vec<LedColor> = pos[..np as usize]
            .iter()
            .map(|p| LedColor { id: p.id, r: 0, g: 255, b: 0, a: 255 })
            .collect();
        assert_eq!(set(kb.id.as_ptr(), colors.len() as i32, colors.as_ptr()), 0);

        let (mut s, _) = listener.accept().unwrap();
        match BridgeMsg::read_from(&mut s).unwrap() {
            BridgeMsg::Hello(t) => assert!(t.ends_with("(iCUE)"), "{t}"),
            m => panic!("unexpected {m:?}"),
        }
        match BridgeMsg::read_from(&mut s).unwrap() {
            BridgeMsg::Frame(ChromaKind::Keyboard, c) => {
                let esc = keys::by_hid(0x29).unwrap();
                let space = keys::by_hid(0x2C).unwrap();
                assert_eq!(c[esc.row * 22 + esc.col], 0x00FF00);
                assert_eq!(c[space.row * 22 + space.col], 0x00FF00);
            }
            m => panic!("unexpected {m:?}"),
        }
    }
}
