//! Loads the bridge DLL under the LightFX name like a game would, checks the
//! Logitech / LightFX / Corsair exports exist and that LightFX calls arrive.
use chroma_types::{BridgeMsg, ChromaKind};
use std::net::TcpListener;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[test]
fn wrapper_exports_and_lightfx() {
    let port = 54298;
    std::env::set_var("POLYCHROME_BRIDGE_PORT", port.to_string());
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let built = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("RzChromaSDK64.dll");
    assert!(built.exists(), "build the cdylib first: {}", built.display());
    let dir = std::env::temp_dir().join(format!("polychrome-wrap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("LightFX.dll");
    std::fs::copy(&built, &dll).unwrap();
    let wide: Vec<u16> = dll.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let h = LoadLibraryW(wide.as_ptr());
        assert!(!h.is_null());
        let get = |n: &str| GetProcAddress(h, format!("{n}\0").as_ptr()).unwrap_or_else(|| panic!("missing export {n}"));
        for n in [
            "LogiLedInit", "LogiLedInitWithName", "LogiLedGetSdkVersion", "LogiLedSetTargetDevice",
            "LogiLedSaveCurrentLighting", "LogiLedSetLighting", "LogiLedRestoreLighting",
            "LogiLedFlashLighting", "LogiLedPulseLighting", "LogiLedStopEffects",
            "LogiLedSetLightingFromBitmap", "LogiLedSetLightingForKeyWithScanCode",
            "LogiLedSetLightingForKeyWithHidCode", "LogiLedSetLightingForKeyWithQuartzCode",
            "LogiLedSetLightingForKeyWithKeyName", "LogiLedSaveLightingForKey",
            "LogiLedRestoreLightingForKey", "LogiLedExcludeKeysFromBitmap", "LogiLedFlashSingleKey",
            "LogiLedPulseSingleKey", "LogiLedStopEffectsOnKey", "LogiLedSetLightingForTargetZone",
            "LogiLedShutdown",
            "LogiGetConfigOptionBool", "LogiGetConfigOptionColor", "LogiGetConfigOptionKeyInput",
            "LogiGetConfigOptionNumber", "LogiGetConfigOptionRange", "LogiGetConfigOptionRect",
            "LogiGetConfigOptionSelect", "LogiSetConfigOptionLabel",
            "LFX_Initialize", "LFX_Release", "LFX_Reset", "LFX_Update", "LFX_UpdateDefault",
            "LFX_GetNumDevices", "LFX_GetDeviceDescription", "LFX_GetNumLights",
            "LFX_GetLightDescription", "LFX_GetLightLocation", "LFX_GetLightColor",
            "LFX_SetLightColor", "LFX_Light", "LFX_SetLightActionColor", "LFX_SetLightActionColorEx",
            "LFX_ActionColor", "LFX_ActionColorEx", "LFX_SetTiming", "LFX_GetVersion",
        ] {
            get(n);
        }
        // The iCUE SDK 4 build exports SDK 4's functions instead.
        #[cfg(not(feature = "icue4"))]
        for n in [
            "CorsairPerformProtocolHandshake", "CorsairRequestControl", "CorsairReleaseControl",
            "CorsairGetLastError", "CorsairGetDeviceCount", "CorsairGetDeviceInfo",
            "CorsairGetLedPositions", "CorsairGetLedPositionsByDeviceIndex", "CorsairGetLedIdForKeyName",
            "CorsairSetLedsColors", "CorsairSetLedsColorsAsync", "CorsairSetLedsColorsBufferByDeviceIndex",
            "CorsairSetLedsColorsFlushBuffer", "CorsairSetLedsColorsFlushBufferAsync",
            "CorsairGetLedsColors", "CorsairGetLedsColorsByDeviceIndex", "CorsairSetLayerPriority",
            "CorsairRegisterKeypressCallback", "CorsairSubscribeForEvents", "CorsairUnsubscribeFromEvents",
            "CorsairGetBoolPropertyValue", "CorsairGetInt32PropertyValue",
        ] {
            get(n);
        }
        let init: unsafe extern "C" fn() -> u32 = std::mem::transmute(get("LFX_Initialize"));
        let light: unsafe extern "C" fn(u32, u32) -> u32 = std::mem::transmute(get("LFX_Light"));
        let update: unsafe extern "C" fn() -> u32 = std::mem::transmute(get("LFX_Update"));
        assert_eq!(init(), 0);
        assert_eq!(light(0x07FF_FFFF, 0xFF00_00FF), 0); // everything blue
        assert_eq!(update(), 0);
        let (mut s, _) = listener.accept().unwrap();
        match BridgeMsg::read_from(&mut s).unwrap() {
            BridgeMsg::Hello(t) => assert!(t.ends_with("(LightFX)"), "{t}"),
            m => panic!("unexpected {m:?}"),
        }
        // Every device gets a frame; the order isn't fixed.
        let mut kb = None;
        for _ in 0..12 {
            if let BridgeMsg::Frame(ChromaKind::Keyboard, c) = BridgeMsg::read_from(&mut s).unwrap() {
                kb = Some(c);
                break;
            }
        }
        assert!(kb.expect("no keyboard frame").iter().all(|x| *x == 0xFF0000));
    }
}
