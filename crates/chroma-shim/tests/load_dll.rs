//! Loads the built bridge DLL like a game would and checks what it sends.
use chroma_types::{BridgeMsg, ChromaKind};
use std::net::TcpListener;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

type FnInit = unsafe extern "C" fn() -> i32;
type FnCreate = unsafe extern "C" fn(i32, *const core::ffi::c_void, *mut Guid) -> i32;
type FnSet = unsafe extern "C" fn(Guid) -> i32;

#[test]
fn dll_forwards_effects() {
    let port = 54297;
    std::env::set_var("POLYCHROME_BRIDGE_PORT", port.to_string());
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let dll = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("RzChromaSDK64.dll");
    assert!(dll.exists(), "build the cdylib first: {}", dll.display());
    let wide: Vec<u16> = dll.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let h = LoadLibraryW(wide.as_ptr());
        assert!(!h.is_null());
        let get = |n: &str| {
            GetProcAddress(h, format!("{n}\0").as_ptr())
                .unwrap_or_else(|| panic!("missing export {n}"))
        };
        for n in [
            "Init",
            "InitSDK",
            "UnInit",
            "CreateEffect",
            "CreateKeyboardEffect",
            "CreateMouseEffect",
            "CreateMousepadEffect",
            "CreateHeadsetEffect",
            "CreateKeypadEffect",
            "CreateChromaLinkEffect",
            "SetEffect",
            "DeleteEffect",
            "QueryDevice",
            "RegisterEventNotification",
            "UnregisterEventNotification",
        ] {
            get(n);
        }
        let init: FnInit = std::mem::transmute(get("Init"));
        let create_kb: FnCreate = std::mem::transmute(get("CreateKeyboardEffect"));
        let create_mouse: FnCreate = std::mem::transmute(get("CreateMouseEffect"));
        let set: FnSet = std::mem::transmute(get("SetEffect"));
        let uninit: FnInit = std::mem::transmute(get("UnInit"));

        assert_eq!(init(), 0);
        let (mut s, _) = listener.accept().unwrap();
        assert!(matches!(
            BridgeMsg::read_from(&mut s).unwrap(),
            BridgeMsg::Hello(_)
        ));

        // Static keyboard, applied immediately (null id).
        let red: u32 = 0x0000FF;
        assert_eq!(
            create_kb(4, &red as *const u32 as _, std::ptr::null_mut()),
            0
        );
        match BridgeMsg::read_from(&mut s).unwrap() {
            BridgeMsg::Frame(ChromaKind::Keyboard, c) => {
                assert!(c.len() == 132 && c.iter().all(|x| *x == red))
            }
            m => panic!("unexpected {m:?}"),
        }

        // Custom-key keyboard stored, then set.
        let mut ck = vec![0u32; 132 * 2];
        ck[0] = 0x00FF00;
        ck[132 + 2 * 22 + 3] = 0x0100_00FF | 0xFF0000; // key layer, flag set
        let mut id = Guid::default();
        assert_eq!(create_kb(8, ck.as_ptr() as _, &mut id), 0);
        assert_eq!(set(id), 0);
        match BridgeMsg::read_from(&mut s).unwrap() {
            BridgeMsg::Frame(ChromaKind::Keyboard, c) => {
                assert_eq!(c[0], 0x00FF00);
                assert_eq!(c[2 * 22 + 3], 0xFF00FF);
            }
            m => panic!("unexpected {m:?}"),
        }

        // Mouse custom2 9x7.
        let mut m = vec![0u32; 63];
        m[7 * 7 + 3] = 0x123456;
        assert_eq!(create_mouse(8, m.as_ptr() as _, std::ptr::null_mut()), 0);
        match BridgeMsg::read_from(&mut s).unwrap() {
            BridgeMsg::Frame(ChromaKind::Mouse, c) => assert_eq!(c[7 * 7 + 3], 0x123456),
            m => panic!("unexpected {m:?}"),
        }

        // CHROMA_NONE releases.
        assert_eq!(create_kb(0, std::ptr::null(), std::ptr::null_mut()), 0);
        assert!(matches!(
            BridgeMsg::read_from(&mut s).unwrap(),
            BridgeMsg::Release(ChromaKind::Keyboard)
        ));

        // Unknown effect id.
        assert_eq!(
            set(Guid {
                d1: 1,
                ..Default::default()
            }),
            1168
        );
        assert_eq!(uninit(), 0);
        assert!(matches!(
            BridgeMsg::read_from(&mut s).unwrap(),
            BridgeMsg::Bye
        ));
    }
}
