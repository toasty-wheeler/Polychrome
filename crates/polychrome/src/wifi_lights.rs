//! Wi-Fi lights (Govee, Philips Hue, Nanoleaf, WLED, Yeelight, WiZ, LIFX,
//! Kasa, Elgato): find them on the local network, pair the ones that need it,
//! and hand them to the bundled OpenRGB, which drives them. Polychrome only
//! writes OpenRGB's own settings for these devices (in our private copy of
//! `OpenRGB.json`); the lights then show up like any other OpenRGB device.
//!
//! Discovery is the vendors' own LAN protocols: UDP broadcast or multicast
//! for Govee, Yeelight, WiZ, LIFX and Kasa, and mDNS for WLED, Nanoleaf, Hue
//! and Elgato. Nothing here talks to the internet.

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Govee,
    Hue,
    Nanoleaf,
    Wled,
    Yeelight,
    Wiz,
    Lifx,
    Kasa,
    ElgatoKeyLight,
    ElgatoStrip,
}

pub const KINDS: [Kind; 10] = [
    Kind::Govee,
    Kind::Hue,
    Kind::Nanoleaf,
    Kind::Wled,
    Kind::Yeelight,
    Kind::Wiz,
    Kind::Lifx,
    Kind::Kasa,
    Kind::ElgatoKeyLight,
    Kind::ElgatoStrip,
];

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Govee => "Govee",
            Kind::Hue => "Philips Hue bridge",
            Kind::Nanoleaf => "Nanoleaf",
            Kind::Wled => "WLED",
            Kind::Yeelight => "Yeelight",
            Kind::Wiz => "WiZ",
            Kind::Lifx => "LIFX",
            Kind::Kasa => "TP-Link Kasa",
            Kind::ElgatoKeyLight => "Elgato Key Light",
            Kind::ElgatoStrip => "Elgato Light Strip",
        }
    }

    /// What the user has to do before it works, if anything.
    pub fn hint(self) -> &'static str {
        match self {
            Kind::Govee => "Turn on \"LAN Control\" for the light in the Govee Home app first.",
            Kind::Hue => "Needs pairing: press the round link button on the bridge, then Pair within 30 seconds.",
            Kind::Nanoleaf => "Needs pairing: hold the controller's power button for 5–7 seconds until the lights flash, then Pair within 30 seconds.",
            Kind::Yeelight => "Turn on \"LAN Control\" for the light in the Yeelight app first.",
            Kind::Wled => "Driven over DDP; WLED switches to it by itself.",
            _ => "",
        }
    }

    pub fn needs_pairing(self) -> bool {
        matches!(self, Kind::Hue | Kind::Nanoleaf)
    }

    /// The section of OpenRGB.json that holds this kind.
    fn section(self) -> &'static str {
        match self {
            Kind::Govee => "GoveeDevices",
            Kind::Hue => "PhilipsHueDevices",
            Kind::Nanoleaf => "NanoleafDevices",
            Kind::Wled => "DDPDevices",
            Kind::Yeelight => "YeelightDevices",
            Kind::Wiz => "PhilipsWizDevices",
            Kind::Lifx => "LIFXDevices",
            Kind::Kasa => "KasaSmartDevices",
            Kind::ElgatoKeyLight => "ElgatoKeyLightDevices",
            Kind::ElgatoStrip => "ElgatoLightStripDevices",
        }
    }
}

/// One light (or bridge), found or configured.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub kind: Kind,
    pub ip: String,
    pub name: String,
    /// Nanoleaf API port (16021) or WLED DDP port (4048).
    pub port: u16,
    /// WLED: number of LEDs.
    pub leds: u32,
    /// Hue: the bridge's MAC address (OpenRGB identifies bridges by it).
    pub mac: String,
    /// Nanoleaf auth token or Hue username, once paired.
    pub token: String,
    /// Hue entertainment client key.
    pub clientkey: String,
}

impl Light {
    pub fn new(kind: Kind, ip: &str) -> Light {
        Light {
            kind,
            ip: ip.trim().to_string(),
            name: String::new(),
            port: match kind {
                Kind::Nanoleaf => 16021,
                Kind::Wled => 4048,
                _ => 0,
            },
            leds: 0,
            mac: String::new(),
            token: String::new(),
            clientkey: String::new(),
        }
    }

    pub fn paired(&self) -> bool {
        !self.kind.needs_pairing() || !self.token.is_empty()
    }

    pub fn title(&self) -> String {
        if self.name.is_empty() {
            format!("{} at {}", self.kind.label(), self.ip)
        } else {
            format!("{} ({}, {})", self.name, self.kind.label(), self.ip)
        }
    }
}

// ---------------------------------------------------------------------------
// OpenRGB.json

fn config_file(dir: &Path) -> std::path::PathBuf {
    dir.join("OpenRGB.json")
}

fn read_config(dir: &Path) -> Value {
    std::fs::read(config_file(dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()))
}

fn write_config(dir: &Path, v: &Value) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(v).map_err(std::io::Error::other)?;
    // Write then rename, so OpenRGB never reads half a file.
    let tmp = dir.join("OpenRGB.json.polychrome-tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, config_file(dir))
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn n(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

/// The Wi-Fi lights OpenRGB is set up to drive.
pub fn configured(dir: &Path) -> Vec<Light> {
    let cfg = read_config(dir);
    let mut out = Vec::new();
    for kind in KINDS {
        let Some(sec) = cfg.get(kind.section()) else { continue };
        let entries: Vec<&Value> = match kind {
            Kind::Hue => sec.get("bridges").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default(),
            Kind::Nanoleaf => sec.get("devices").and_then(Value::as_object).map(|o| o.values().collect()).unwrap_or_default(),
            _ => sec.get("devices").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default(),
        };
        for e in entries {
            let ip = s(e, "ip");
            if ip.is_empty() {
                continue;
            }
            let mut l = Light::new(kind, &ip);
            l.name = s(e, "name");
            if let Some(p) = e.get("port").and_then(Value::as_u64) {
                l.port = p as u16;
            }
            l.leds = n(e, "num_leds") as u32;
            l.mac = s(e, "mac");
            l.token = if kind == Kind::Hue { s(e, "username") } else { s(e, "auth_token") };
            l.clientkey = s(e, "clientkey");
            out.push(l);
        }
    }
    out
}

fn entry(l: &Light) -> Value {
    match l.kind {
        Kind::Govee | Kind::Wiz | Kind::ElgatoKeyLight | Kind::ElgatoStrip => json!({ "ip": l.ip }),
        Kind::Yeelight => json!({ "ip": l.ip, "music_mode": false }),
        Kind::Lifx => json!({ "ip": l.ip, "name": if l.name.is_empty() { "LIFX".to_string() } else { l.name.clone() },
                              "multizone": false, "extended_multizone": false }),
        Kind::Kasa => json!({ "ip": l.ip, "name": if l.name.is_empty() { "Kasa".to_string() } else { l.name.clone() } }),
        Kind::Wled => json!({ "name": if l.name.is_empty() { format!("WLED {}", l.ip) } else { l.name.clone() },
                              "ip": l.ip, "port": l.port, "num_leds": l.leds }),
        Kind::Nanoleaf => json!({ "ip": l.ip, "port": l.port, "auth_token": l.token }),
        Kind::Hue => json!({ "ip": l.ip, "mac": l.mac, "username": l.token, "clientkey": l.clientkey,
                             "entertainment": false, "autoconnect": false }),
    }
}

/// Add a light to OpenRGB's settings, or update the one at the same address.
pub fn save(dir: &Path, l: &Light) -> std::io::Result<()> {
    let mut cfg = read_config(dir);
    let root = cfg.as_object_mut().unwrap();
    let sec = root
        .entry(l.kind.section())
        .or_insert_with(|| Value::Object(Map::new()));
    if !sec.is_object() {
        *sec = Value::Object(Map::new());
    }
    let sec = sec.as_object_mut().unwrap();
    match l.kind {
        // OpenRGB only reads the first bridge.
        Kind::Hue => {
            sec.insert("bridges".into(), json!([entry(l)]));
        }
        Kind::Nanoleaf => {
            let devs = sec.entry("devices").or_insert_with(|| Value::Object(Map::new()));
            if !devs.is_object() {
                *devs = Value::Object(Map::new());
            }
            devs.as_object_mut()
                .unwrap()
                .insert(format!("{}:{}", l.ip, l.port), entry(l));
        }
        _ => {
            let devs = sec.entry("devices").or_insert_with(|| Value::Array(Vec::new()));
            if !devs.is_array() {
                *devs = Value::Array(Vec::new());
            }
            let a = devs.as_array_mut().unwrap();
            a.retain(|e| s(e, "ip") != l.ip);
            a.push(entry(l));
        }
    }
    write_config(dir, &cfg)
}

/// Take a light out of OpenRGB's settings (Nanoleaf: also revoke its token).
pub fn remove(dir: &Path, l: &Light) -> std::io::Result<()> {
    if l.kind == Kind::Nanoleaf && !l.token.is_empty() {
        let _ = http("DELETE", &l.ip, l.port, &format!("/api/v1/{}", l.token), "", Duration::from_secs(2));
    }
    let mut cfg = read_config(dir);
    if let Some(sec) = cfg.get_mut(l.kind.section()).and_then(Value::as_object_mut) {
        match l.kind {
            Kind::Hue => {
                if let Some(a) = sec.get_mut("bridges").and_then(Value::as_array_mut) {
                    a.retain(|e| s(e, "ip") != l.ip);
                }
            }
            Kind::Nanoleaf => {
                if let Some(o) = sec.get_mut("devices").and_then(Value::as_object_mut) {
                    o.retain(|_, e| s(e, "ip") != l.ip);
                }
            }
            _ => {
                if let Some(a) = sec.get_mut("devices").and_then(Value::as_array_mut) {
                    a.retain(|e| s(e, "ip") != l.ip);
                }
            }
        }
    }
    write_config(dir, &cfg)
}

// ---------------------------------------------------------------------------
// Minimal HTTP/1.1 client (the lights only speak plain HTTP on the LAN)

pub fn http(method: &str, host: &str, port: u16, path: &str, body: &str, timeout: Duration) -> Result<(u16, String), String> {
    let ip: IpAddr = host.parse().map_err(|_| format!("\"{host}\" is not an IP address"))?;
    let addr = SocketAddr::new(ip, if port == 0 { 80 } else { port });
    let mut t = TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("{addr}: {e}"))?;
    t.set_read_timeout(Some(timeout)).ok();
    t.set_write_timeout(Some(timeout)).ok();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    t.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let _ = t.read_to_end(&mut buf); // a timeout after data is fine
    let text = String::from_utf8_lossy(&buf);
    let (head, rest) = text.split_once("\r\n\r\n").ok_or("no HTTP response")?;
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or("bad HTTP status line")?;
    let chunked = head
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    let body = if chunked { dechunk(rest) } else { rest.to_string() };
    Ok((status, body))
}

fn dechunk(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = s.split_once("\r\n") {
        let Ok(len) = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16) else { break };
        if len == 0 || rest.len() < len {
            out.push_str(&rest[..len.min(rest.len())]);
            break;
        }
        out.push_str(&rest[..len]);
        s = rest[len..].trim_start_matches("\r\n");
    }
    out
}

fn get_json(host: &str, port: u16, path: &str) -> Option<Value> {
    let (code, body) = http("GET", host, port, path, "", Duration::from_millis(1500)).ok()?;
    (code == 200).then(|| serde_json::from_str(&body).ok()).flatten()
}

/// Fill in what OpenRGB needs that the user can't be expected to know
/// (WLED's LED count, the Hue bridge's MAC, Key Light vs Light Strip).
pub fn complete(l: &mut Light) -> Result<(), String> {
    match l.kind {
        Kind::Wled => {
            let info = get_json(&l.ip, 80, "/json/info").ok_or_else(|| format!("No WLED answer at {}", l.ip))?;
            l.leds = info.pointer("/leds/count").and_then(Value::as_u64).unwrap_or(0) as u32;
            if l.name.is_empty() {
                l.name = s(&info, "name");
            }
            if l.leds == 0 {
                return Err("WLED reports no LEDs; set the LED count in WLED first.".into());
            }
        }
        Kind::Hue => {
            let c = get_json(&l.ip, 80, "/api/config").ok_or_else(|| format!("No Hue bridge answer at {}", l.ip))?;
            l.mac = s(&c, "mac");
            if l.name.is_empty() {
                l.name = s(&c, "name");
            }
            if l.mac.is_empty() {
                return Err("The Hue bridge did not report its MAC address.".into());
            }
        }
        Kind::ElgatoKeyLight | Kind::ElgatoStrip => {
            if let Some(i) = get_json(&l.ip, 9123, "/elgato/accessory-info") {
                let product = s(&i, "productName");
                l.kind = if product.to_ascii_lowercase().contains("strip") { Kind::ElgatoStrip } else { Kind::ElgatoKeyLight };
                if l.name.is_empty() {
                    l.name = s(&i, "displayName");
                    if l.name.is_empty() {
                        l.name = product;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Pair a Hue bridge or Nanoleaf controller (the user has just pressed its
/// button). On success the token is stored in `l`.
pub fn pair(l: &mut Light) -> Result<(), String> {
    let t = Duration::from_secs(4);
    match l.kind {
        Kind::Nanoleaf => {
            let (code, body) = http("POST", &l.ip, l.port, "/api/v1/new", "", t)?;
            match code {
                200 => {
                    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
                    l.token = s(&v, "auth_token");
                    if l.token.is_empty() { Err("Nanoleaf sent no token.".into()) } else { Ok(()) }
                }
                403 => Err("The Nanoleaf isn't in pairing mode. Hold its power button for 5–7 seconds until the lights flash, then press Pair.".into()),
                c => Err(format!("Nanoleaf answered HTTP {c}.")),
            }
        }
        Kind::Hue => {
            if l.mac.is_empty() {
                complete(l)?;
            }
            let (_, body) = http("POST", &l.ip, 80, "/api", r#"{"devicetype":"polychrome#pc","generateclientkey":true}"#, t)?;
            let v: Value = serde_json::from_str(&body).map_err(|e| format!("Hue: {e}"))?;
            let first = v.get(0).cloned().unwrap_or(Value::Null);
            if let Some(ok) = first.get("success") {
                l.token = s(ok, "username");
                l.clientkey = s(ok, "clientkey");
                return Ok(());
            }
            if first.pointer("/error/type").and_then(Value::as_u64) == Some(101) {
                return Err("Press the round link button on the Hue bridge, then press Pair within 30 seconds.".into());
            }
            Err(format!("Hue: {}", first.pointer("/error/description").and_then(Value::as_str).unwrap_or("unexpected answer")))
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Discovery

/// Look for lights for about `wait`. Blocking: run it on a thread.
/// Returns what was found and notes about scans that could not run.
pub fn scan(wait: Duration) -> (Vec<Light>, Vec<String>) {
    let mut notes = Vec::new();
    let mut socks: Vec<(UdpSocket, Proto)> = Vec::new();
    let any = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));

    // Govee answers on a fixed port (4002), not to the sender.
    match UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 4002))) {
        Ok(sk) => {
            let msg = br#"{"msg":{"cmd":"scan","data":{"account_topic":"reserve"}}}"#;
            let _ = sk.send_to(msg, "239.255.255.250:4001");
            socks.push((sk, Proto::Govee));
        }
        Err(e) => notes.push(format!("Govee scan skipped (port 4002 is in use: {e}). Add Govee lights by IP, or scan with OpenRGB off.")),
    }
    if let Ok(sk) = UdpSocket::bind(any) {
        let msg = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1982\r\nMAN: \"ssdp:discover\"\r\nST: wifi_bulb\r\n\r\n";
        let _ = sk.send_to(msg.as_bytes(), "239.255.255.250:1982");
        socks.push((sk, Proto::Yeelight));
    }
    if let Ok(sk) = UdpSocket::bind(any) {
        let _ = sk.set_broadcast(true);
        let _ = sk.send_to(br#"{"method":"getPilot","params":{}}"#, "255.255.255.255:38899");
        socks.push((sk, Proto::Wiz));
    }
    if let Ok(sk) = UdpSocket::bind(any) {
        let _ = sk.set_broadcast(true);
        let _ = sk.send_to(&lifx_get_service(), "255.255.255.255:56700");
        socks.push((sk, Proto::Lifx));
    }
    if let Ok(sk) = UdpSocket::bind(any) {
        let _ = sk.set_broadcast(true);
        let _ = sk.send_to(&kasa_crypt(br#"{"system":{"get_sysinfo":{}}}"#), "255.255.255.255:9999");
        socks.push((sk, Proto::Kasa));
    }
    if let Ok(sk) = UdpSocket::bind(any) {
        let _ = sk.send_to(&mdns_query(&MDNS_SERVICES.map(|(s, _)| s)), "224.0.0.251:5353");
        socks.push((sk, Proto::Mdns));
    }

    let mut found: HashMap<(Kind, String), Light> = HashMap::new();
    let end = Instant::now() + wait;
    let mut buf = [0u8; 4096];
    while Instant::now() < end {
        let mut got = false;
        for (sk, proto) in &socks {
            let _ = sk.set_read_timeout(Some(Duration::from_millis(30)));
            while let Ok((len, from)) = sk.recv_from(&mut buf) {
                got = true;
                for l in parse_reply(*proto, &buf[..len], from) {
                    found.entry((l.kind, l.ip.clone())).or_insert(l);
                }
            }
        }
        if !got {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    // Look up what the replies don't carry, a few at a time.
    let mut out: Vec<Light> = found.into_values().collect();
    std::thread::scope(|sc| {
        for l in out.iter_mut() {
            sc.spawn(move || {
                let _ = complete(l);
            });
        }
    });
    out.sort_by(|a, b| (a.kind.label(), &a.ip).cmp(&(b.kind.label(), &b.ip)));
    (out, notes)
}

#[derive(Clone, Copy)]
enum Proto {
    Govee,
    Yeelight,
    Wiz,
    Lifx,
    Kasa,
    Mdns,
}

const MDNS_SERVICES: [(&str, Kind); 4] = [
    ("_wled._tcp.local", Kind::Wled),
    ("_nanoleafapi._tcp.local", Kind::Nanoleaf),
    ("_hue._tcp.local", Kind::Hue),
    ("_elg._tcp.local", Kind::ElgatoKeyLight),
];

fn parse_reply(proto: Proto, data: &[u8], from: SocketAddr) -> Vec<Light> {
    let ip = from.ip().to_string();
    match proto {
        Proto::Govee => {
            let Ok(v) = serde_json::from_slice::<Value>(data) else { return vec![] };
            let d = v.pointer("/msg/data").cloned().unwrap_or(Value::Null);
            let mut l = Light::new(Kind::Govee, &{
                let i = s(&d, "ip");
                if i.is_empty() { ip } else { i }
            });
            let sku = s(&d, "sku");
            l.name = if sku.is_empty() { "Govee".into() } else { format!("Govee {sku}") };
            vec![l]
        }
        Proto::Yeelight => {
            let text = String::from_utf8_lossy(data);
            let mut l = Light::new(Kind::Yeelight, &ip);
            for line in text.lines() {
                let low = line.to_ascii_lowercase();
                if let Some(rest) = low.strip_prefix("location: yeelight://") {
                    if let Some(h) = rest.split(':').next() {
                        l.ip = h.trim().to_string();
                    }
                } else if low.starts_with("model:") && l.name.is_empty() {
                    l.name = format!("Yeelight {}", line[6..].trim());
                } else if low.starts_with("name:") && !line[5..].trim().is_empty() {
                    l.name = line[5..].trim().to_string();
                }
            }
            vec![l]
        }
        Proto::Wiz => {
            if !String::from_utf8_lossy(data).contains("\"result\"") {
                return vec![];
            }
            let mut l = Light::new(Kind::Wiz, &ip);
            l.name = "WiZ light".into();
            vec![l]
        }
        Proto::Lifx => {
            // StateService (type 3), from a device rather than our own broadcast.
            if data.len() >= 36 && u16::from_le_bytes([data[32], data[33]]) == 3 {
                let mut l = Light::new(Kind::Lifx, &ip);
                l.name = "LIFX".into();
                vec![l]
            } else {
                vec![]
            }
        }
        Proto::Kasa => {
            let plain = kasa_decrypt(data);
            let Ok(v) = serde_json::from_slice::<Value>(&plain) else { return vec![] };
            let info = v.pointer("/system/get_sysinfo").cloned().unwrap_or(Value::Null);
            // OpenRGB drives Kasa colour bulbs and light strips, not plugs.
            if info.get("is_color").and_then(Value::as_u64) != Some(1) {
                return vec![];
            }
            let mut l = Light::new(Kind::Kasa, &ip);
            l.name = s(&info, "alias");
            vec![l]
        }
        Proto::Mdns => {
            let mut out = Vec::new();
            for (service, instance) in mdns_ptrs(data) {
                if let Some((_, kind)) = MDNS_SERVICES.iter().find(|(s, _)| s.eq_ignore_ascii_case(&service)) {
                    let mut l = Light::new(*kind, &ip);
                    l.name = instance;
                    out.push(l);
                }
            }
            out
        }
    }
}

fn lifx_get_service() -> [u8; 36] {
    let mut p = [0u8; 36];
    p[0..2].copy_from_slice(&36u16.to_le_bytes());
    // protocol 1024, addressable, tagged (to every device)
    p[2..4].copy_from_slice(&(1024u16 | 1 << 12 | 1 << 13).to_le_bytes());
    p[4..8].copy_from_slice(&0x5043_484Du32.to_le_bytes()); // source "PCHM"
    p[32..34].copy_from_slice(&2u16.to_le_bytes()); // GetService
    p
}

/// TP-Link's XOR "autokey" cipher (UDP form: no length prefix).
fn kasa_crypt(plain: &[u8]) -> Vec<u8> {
    let mut key = 171u8;
    plain
        .iter()
        .map(|b| {
            key ^= b;
            key
        })
        .collect()
}

fn kasa_decrypt(data: &[u8]) -> Vec<u8> {
    let mut key = 171u8;
    data.iter()
        .map(|&c| {
            let b = c ^ key;
            key = c;
            b
        })
        .collect()
}

/// A one-shot mDNS query for PTR records. Sent from an ephemeral port, so
/// responders answer us directly (RFC 6762 §6.7) and the "QU" bit asks for
/// that too.
fn mdns_query(names: &[&str]) -> Vec<u8> {
    let mut p = vec![0, 0, 0, 0];
    p.extend_from_slice(&(names.len() as u16).to_be_bytes());
    p.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for name in names {
        for label in name.split('.') {
            p.push(label.len() as u8);
            p.extend_from_slice(label.as_bytes());
        }
        p.push(0);
        p.extend_from_slice(&12u16.to_be_bytes()); // PTR
        p.extend_from_slice(&0x8001u16.to_be_bytes()); // IN, unicast response
    }
    p
}

/// Read a DNS name at `pos` (following compression pointers). Returns the
/// name and the position after it in the original record.
fn dns_name(d: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *d.get(pos)? as usize;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let ptr = ((len & 0x3F) << 8) | *d.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ptr;
            continue;
        }
        labels.push(String::from_utf8_lossy(d.get(pos + 1..pos + 1 + len)?).into_owned());
        pos += 1 + len;
    }
    None
}

/// (service, instance label) for every PTR record in an mDNS answer.
fn mdns_ptrs(d: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if d.len() < 12 {
        return out;
    }
    let count = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]) as usize;
    let (qd, records) = (count(4), count(6) + count(8) + count(10));
    let mut pos = 12;
    for _ in 0..qd {
        let Some((_, p)) = dns_name(d, pos) else { return out };
        pos = p + 4;
    }
    for _ in 0..records {
        let Some((name, p)) = dns_name(d, pos) else { break };
        if p + 10 > d.len() {
            break;
        }
        let rtype = u16::from_be_bytes([d[p], d[p + 1]]);
        let rdlen = u16::from_be_bytes([d[p + 8], d[p + 9]]) as usize;
        if rtype == 12 {
            if let Some((target, _)) = dns_name(d, p + 10) {
                let instance = target
                    .strip_suffix(&format!(".{name}"))
                    .unwrap_or(&target)
                    .replace("\\032", " ");
                out.push((name, instance));
            }
        }
        pos = p + 10 + rdlen;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kasa_round_trip() {
        let m = br#"{"system":{"get_sysinfo":{}}}"#;
        assert_eq!(kasa_decrypt(&kasa_crypt(m)), m.to_vec());
    }

    #[test]
    fn mdns_ptr_parse() {
        // Answer: _wled._tcp.local PTR "Desk._wled._tcp.local" (compressed).
        let mut d = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        let svc_at = d.len();
        for l in ["_wled", "_tcp", "local"] {
            d.push(l.len() as u8);
            d.extend_from_slice(l.as_bytes());
        }
        d.push(0);
        d.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 120]);
        let rdata = [&[4u8][..], b"Desk", &[0xC0, svc_at as u8]].concat();
        d.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        d.extend_from_slice(&rdata);
        assert_eq!(mdns_ptrs(&d), vec![("_wled._tcp.local".to_string(), "Desk".to_string())]);
    }

    #[test]
    fn config_round_trip() {
        let dir = std::env::temp_dir().join(format!("polychrome-wifi-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("OpenRGB.json"), r#"{"Detectors":{"detectors":{"Razer Basilisk":false}}}"#).unwrap();
        let mut w = Light::new(Kind::Wled, "192.168.1.20");
        w.leds = 60;
        let mut nl = Light::new(Kind::Nanoleaf, "192.168.1.21");
        nl.token = "abc".into();
        let mut hue = Light::new(Kind::Hue, "192.168.1.22");
        hue.mac = "00:17:88:01:02:03".into();
        hue.token = "user".into();
        for l in [&w, &nl, &hue, &Light::new(Kind::Govee, "192.168.1.23")] {
            save(&dir, l).unwrap();
        }
        save(&dir, &w).unwrap(); // no duplicate
        let c = configured(&dir);
        assert_eq!(c.len(), 4);
        assert!(c.iter().any(|l| l.kind == Kind::Wled && l.leds == 60));
        assert!(c.iter().any(|l| l.kind == Kind::Nanoleaf && l.token == "abc" && l.port == 16021));
        assert!(c.iter().any(|l| l.kind == Kind::Hue && l.paired()));
        let v = read_config(&dir);
        assert_eq!(v.pointer("/Detectors/detectors/Razer Basilisk"), Some(&Value::Bool(false)));
        assert!(v.pointer("/NanoleafDevices/devices/192.168.1.21:16021/auth_token").is_some());
        remove(&dir, &Light::new(Kind::Govee, "192.168.1.23")).unwrap();
        assert_eq!(configured(&dir).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
