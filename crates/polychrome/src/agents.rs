use crate::{
    engine::SharedSnapshot,
    panels, readings,
    settings::{Color, EffectKind, Settings},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::{
    Foundation::{GetLastError, LocalFree, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
    Security::{Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES},
    Storage::FileSystem::{FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS},
};

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Status,
    Lighting {
        device: String,
        effect: String,
        color: Option<Color>,
        speed: f32,
        brightness: Option<u8>,
    },
    Display {
        screen: String,
        readings: Option<Vec<String>>,
        brightness: Option<u8>,
    },
}

fn apply(
    request: Request,
    settings: &Mutex<Settings>,
    snap: &SharedSnapshot,
    demo: bool,
) -> Result<Value, &'static str> {
    let snapshot = snap.lock().unwrap().clone();
    let mut s = settings.lock().unwrap();
    match request {
        Request::Status => {
            let devices: Vec<_> = snapshot
                .devices
                .iter()
                .map(|d| {
                    let cfg = s.device_or_default(&d.desc.key);
                    json!({"key":d.desc.key,"name":d.desc.name,"leds":d.colors.len(),"source":d.source,
                    "enabled":cfg.enabled,"effect":cfg.fx.effect,"variant":cfg.fx.variant,"colors":cfg.fx.palette(),
                    "speed":cfg.fx.speed,"brightness":(100.0*cfg.brightness).round(),"error":d.error})
                })
                .collect();
            let screens: Vec<_> = panels::views()
                .iter()
                .map(|v| {
                    let cfg = panels::cfg(&v.key);
                    json!({"key":v.key,"name":v.name,"size":v.size,"status":v.status,"frames":v.preview_n,
                    "brightness":cfg.brightness,"readings":cfg.readings,"enabled":cfg.on.unwrap_or(v.default_on)})
                })
                .collect();
            let values: Vec<_> = readings::list()
                .into_iter()
                .map(|(id, name, unit, value)| json!({"id":id,"name":name,"value":value,"unit":unit.suffix()}))
                .collect();
            return Ok(
                json!({"demo":demo,"devices":devices,"screens":screens,"readings":values,
                "openrgb":snapshot.openrgb}),
            );
        }
        Request::Lighting {
            device,
            effect,
            color,
            speed,
            brightness,
        } => {
            if !snapshot.devices.iter().any(|d| d.desc.key == device) || !s.device_or_default(&device).enabled {
                return Err("Select an enabled device from status");
            }
            if !(0.1..=4.0).contains(&speed) || brightness > Some(100) {
                return Err("Use speed 0.1-4 and brightness 0-100");
            }
            let kind = match effect.as_str() {
                "breathing" => EffectKind::Breathing,
                "static" => EffectKind::Static,
                "spectrum" => EffectKind::Spectrum,
                "temperature" => EffectKind::Temperature,
                "off" => EffectKind::Off,
                _ => return Err("Unknown effect"),
            };
            let d = s.device(&device);
            d.hw = None;
            d.fx.set_effect(kind);
            d.fx.variant = 0;
            d.fx.speed = speed;
            d.fx.colors.clear();
            if let Some(c) = color {
                d.fx.color = c;
            }
            if let Some(b) = brightness {
                d.brightness = b as f32 / 100.0;
            }
        }
        Request::Display {
            screen,
            readings,
            brightness,
        } => {
            let mut cfg = panels::cfg(&screen);
            if !panels::views().iter().any(|v| {
                v.key == screen && v.connected && v.streams && v.readouts.is_empty() && cfg.on.unwrap_or(v.default_on)
            }) {
                return Err("Enable a streaming LCD in Settings first");
            }
            if let Some(ids) = readings {
                let known = readings::list();
                if ids.len() > 4 || ids.iter().any(|id| !known.iter().any(|r| &r.0 == id)) {
                    return Err("Choose up to four reading IDs from status");
                }
                cfg.source = panels::Source::Readings;
                cfg.readings = ids;
            }
            if let Some(b) = brightness {
                if b > 100 {
                    return Err("Use brightness 0-100");
                }
                cfg.brightness = b;
            }
            panels::set_cfg(&screen, cfg);
            return Ok(json!({"updated":screen}));
        }
    }
    s.save();
    Ok(json!({"updated":true}))
}

pub fn start(settings: Arc<Mutex<Settings>>, snap: SharedSnapshot, demo: bool) {
    std::thread::spawn(move || {
        let suffix = if demo { ".Demo" } else { "" };
        let name: Vec<u16> = format!(r"\\.\pipe\Polychrome.Lighting{suffix}")
            .encode_utf16()
            .chain([0])
            .collect();
        let acl: Vec<u16> = "D:P(A;;GA;;;OW)".encode_utf16().chain([0]).collect();
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 0,
        };
        let mut file = unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                acl.as_ptr(),
                1,
                &mut sa.lpSecurityDescriptor,
                std::ptr::null_mut(),
            ) == 0
            {
                log::error!("Cannot restrict the agent pipe to its owner");
                return;
            }
            let handle = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                8192,
                1500,
                &sa,
            );
            LocalFree(sa.lpSecurityDescriptor);
            if handle == INVALID_HANDLE_VALUE {
                log::error!("Cannot open the agent pipe. Check for another instance.");
                return;
            }
            std::fs::File::from_raw_handle(handle)
        };
        let handle = file.as_raw_handle();
        loop {
            if unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) == 0 && GetLastError() != ERROR_PIPE_CONNECTED }
            {
                log::error!("Agent pipe failed: {}", std::io::Error::last_os_error());
                return;
            }
            let mut line = String::new();
            if BufReader::new((&file).take(8192)).read_line(&mut line).is_ok() && line.ends_with('\n') {
                let result = serde_json::from_str(&line)
                    .map_err(|_| "Invalid request")
                    .and_then(|r| apply(r, &settings, &snap, demo))
                    .unwrap_or_else(|e| json!({"error":e}));
                if writeln!(file, "{result}").is_ok() {
                    unsafe { FlushFileBuffers(handle) };
                }
            }
            unsafe { DisconnectNamedPipe(handle) };
        }
    });
}
