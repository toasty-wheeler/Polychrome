//! Receives Chroma SDK lighting from games and apps.
//!
//! Two ways in:
//! * the Chroma SDK **REST API** (`http://localhost:54235/razer/chromasdk`),
//!   used by web pages, mods and many engines;
//! * the **bridge DLL** (our `RzChromaSDK64.dll`), which native games load and
//!   which forwards frames over loopback TCP.
//!
//! Like Razer's own service, the app that set an effect most recently owns a
//! device category until it releases it (`CHROMA_NONE`) or goes away.

use chroma_types::{fit_grid, overlay_keys, solid, BridgeMsg, ChromaKind, Frame};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// REST sessions without any request for this long are dropped (Razer uses 15 s).
const REST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Rest,
    Native,
}

pub struct Session {
    pub id: u64,
    pub title: String,
    pub source: Source,
    pub last_seen: Instant,
    /// Current frame per category and when it was set.
    pub frames: HashMap<ChromaKind, (Vec<u32>, Instant)>,
    /// Stored (created but not yet applied) REST effects.
    effects: HashMap<String, Vec<(ChromaKind, Frame)>>,
}

#[derive(Default)]
pub struct Hub {
    pub sessions: Vec<Session>,
    next_id: u64,
    pub rest_status: ServerStatus,
    pub bridge_status: ServerStatus,
    /// The G HUB stand-in (Logitech LED SDK games), see `ghub`.
    pub ghub_status: ServerStatus,
    /// The OpenRGB SDK server (OpenRGB clients driving Polychrome), see `openrgb_server`.
    pub orgb_server_status: ServerStatus,
    tick: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerStatus {
    #[default]
    Starting,
    Listening(u16),
    PortBusy(u16),
}

pub type SharedHub = Arc<Mutex<Hub>>;

impl Hub {
    pub fn open(&mut self, title: String, source: Source) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        log::info!("Chroma app connected: {title} ({source:?}, session {id})");
        self.sessions.push(Session {
            id,
            title,
            source,
            last_seen: Instant::now(),
            frames: HashMap::new(),
            effects: HashMap::new(),
        });
        id
    }

    pub fn close(&mut self, id: u64) {
        if let Some(s) = self.sessions.iter().find(|s| s.id == id) {
            log::info!("Chroma app disconnected: {} (session {id})", s.title);
        }
        self.sessions.retain(|s| s.id != id);
    }

    fn session(&mut self, id: u64) -> Option<&mut Session> {
        let s = self.sessions.iter_mut().find(|s| s.id == id)?;
        s.last_seen = Instant::now();
        Some(s)
    }

    pub fn set_title(&mut self, id: u64, title: String) {
        if let Some(s) = self.session(id) {
            s.title = title;
        }
    }

    pub fn apply(&mut self, id: u64, kind: ChromaKind, frame: Frame) {
        if let Some(s) = self.session(id) {
            match frame {
                Frame::Colors(c) => {
                    s.frames.insert(kind, (c, Instant::now()));
                }
                Frame::Release => {
                    s.frames.remove(&kind);
                }
            }
        }
    }

    /// The frame games currently want on `kind`, and who set it.
    pub fn active(&self, kind: ChromaKind) -> Option<(&str, &[u32])> {
        self.sessions
            .iter()
            .filter_map(|s| s.frames.get(&kind).map(|(f, t)| (s, f, *t)))
            .max_by_key(|(_, _, t)| *t)
            .map(|(s, f, _)| (s.title.as_str(), f.as_slice()))
    }

    pub fn prune(&mut self) {
        let dead: Vec<u64> = self
            .sessions
            .iter()
            .filter(|s| s.source == Source::Rest && s.last_seen.elapsed() > REST_TIMEOUT)
            .map(|s| s.id)
            .collect();
        for id in dead {
            log::info!("REST session {id} timed out");
            self.close(id);
        }
    }
}

// ---------------------------------------------------------------------------
// Bridge (DLL) listener
// ---------------------------------------------------------------------------

pub fn start_bridge(hub: SharedHub, port: u16) {
    std::thread::Builder::new()
        .name("bridge".into())
        .spawn(move || loop {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(l) => {
                    hub.lock().unwrap().bridge_status = ServerStatus::Listening(port);
                    log::info!("bridge listening on 127.0.0.1:{port}");
                    for stream in l.incoming().flatten() {
                        let hub = hub.clone();
                        std::thread::spawn(move || bridge_client(hub, stream));
                    }
                }
                Err(e) => {
                    hub.lock().unwrap().bridge_status = ServerStatus::PortBusy(port);
                    log::warn!("bridge port {port} unavailable: {e}");
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        })
        .expect("spawn bridge thread");
}

fn bridge_client(hub: SharedHub, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let mut r = BufReader::new(stream);
    let mut id: Option<u64> = None;
    loop {
        let msg = match BridgeMsg::read_from(&mut r) {
            Ok(m) => m,
            Err(_) => break,
        };
        let mut h = hub.lock().unwrap();
        match msg {
            BridgeMsg::Hello(title) => match id {
                Some(i) => h.set_title(i, title),
                None => id = Some(h.open(title, Source::Native)),
            },
            BridgeMsg::Frame(kind, colors) => {
                let i = *id.get_or_insert_with(|| h.open("Chroma app".into(), Source::Native));
                let colors = fit_grid(kind, &colors, kind.grid().0, kind.grid().1);
                h.apply(i, kind, Frame::Colors(colors));
            }
            BridgeMsg::Release(kind) => {
                if let Some(i) = id {
                    h.apply(i, kind, Frame::Release);
                }
            }
            BridgeMsg::Bye => break,
        }
    }
    if let Some(i) = id {
        hub.lock().unwrap().close(i);
    }
}

// ---------------------------------------------------------------------------
// REST server
// ---------------------------------------------------------------------------

pub fn start_rest(hub: SharedHub, port: u16) {
    std::thread::Builder::new()
        .name("rest".into())
        .spawn(move || loop {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(l) => {
                    hub.lock().unwrap().rest_status = ServerStatus::Listening(port);
                    log::info!(
                        "Chroma REST API listening on http://localhost:{port}/razer/chromasdk"
                    );
                    for stream in l.incoming().flatten() {
                        let hub = hub.clone();
                        std::thread::spawn(move || rest_client(hub, stream, port));
                    }
                }
                Err(_) => {
                    // Usually Razer's own Chroma SDK service (http.sys) holds the port.
                    hub.lock().unwrap().rest_status = ServerStatus::PortBusy(port);
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        })
        .expect("spawn rest thread");
}

struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
    keep_alive: bool,
}

fn read_request(r: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut line = String::new();
    if r.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let path = parts.next()?.to_string();
    let http10 = parts
        .next()
        .map(|v| v.eq_ignore_ascii_case("HTTP/1.0"))
        .unwrap_or(false);
    let mut len = 0usize;
    let mut keep_alive = !http10;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).ok()? == 0 {
            return None;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                len = v.parse().ok()?;
            } else if k.eq_ignore_ascii_case("connection") {
                keep_alive = !v.eq_ignore_ascii_case("close");
            }
        }
    }
    if len > 4 * 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).ok()?;
    Some(Request {
        method,
        path,
        body,
        keep_alive,
    })
}

fn rest_client(hub: SharedHub, stream: TcpStream, port: u16) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let mut w = match stream.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    let mut r = BufReader::new(stream);
    while let Some(req) = read_request(&mut r) {
        let (code, body) = if req.method == "OPTIONS" {
            (200, String::new())
        } else {
            let v: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let (code, out) = route(&hub, &req.method, &req.path, &v, port);
            (code, out.to_string())
        };
        let reason = match code {
            200 => "OK",
            400 => "Bad Request",
            404 => "Not Found",
            _ => "Error",
        };
        let resp = format!(
            "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\n\
             Access-Control-Allow-Headers: Content-Type\r\nConnection: {}\r\n\r\n{body}",
            body.len(),
            if req.keep_alive { "keep-alive" } else { "close" }
        );
        if w.write_all(resp.as_bytes()).is_err() || !req.keep_alive {
            break;
        }
    }
}

fn ok() -> Value {
    json!({ "result": 0 })
}

fn err(code: i64) -> Value {
    json!({ "result": code })
}

/// Handle one REST call. Returns (HTTP status, JSON body).
pub fn route(hub: &SharedHub, method: &str, path: &str, body: &Value, port: u16) -> (u16, Value) {
    let path = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let mut h = hub.lock().unwrap();
    if path.eq_ignore_ascii_case("/razer/chromasdk") {
        return match method {
            "GET" => (
                200,
                json!({ "core": "3.37.02", "device": "3.37.02", "version": "3.37.02" }),
            ),
            "POST" => {
                let title = body["title"].as_str().unwrap_or("Chroma app").to_string();
                let id = h.open(title, Source::Rest);
                (
                    200,
                    json!({ "sessionid": id, "uri": format!("http://localhost:{port}/sid/{id}/chromasdk") }),
                )
            }
            _ => (404, err(1168)),
        };
    }
    // /sid/{id}/chromasdk[/{what}]
    let seg: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if seg.len() < 3 || seg[0] != "sid" || !seg[2].eq_ignore_ascii_case("chromasdk") {
        return (404, err(1168));
    }
    let Some(id) = seg[1].parse::<u64>().ok() else {
        return (404, err(1168));
    };
    if h.session(id).is_none() {
        return (404, err(1168));
    }
    let what = seg.get(3).copied().unwrap_or("");
    match (method, what) {
        ("DELETE", "") => {
            h.close(id);
            (200, ok())
        }
        ("PUT", "heartbeat") | ("GET", "heartbeat") => {
            h.tick += 1;
            (200, json!({ "tick": h.tick }))
        }
        ("PUT", "effect") => {
            let ids = effect_ids(body);
            let mut results = Vec::new();
            for eid in &ids {
                let list = h.session(id).and_then(|s| s.effects.get(eid).cloned());
                let code = match list {
                    Some(list) => {
                        for (k, f) in list {
                            h.apply(id, k, f);
                        }
                        0
                    }
                    None => 1168,
                };
                results.push(json!({ "id": eid, "result": code }));
            }
            single_or_many(body, results)
        }
        ("DELETE", "effect") => {
            let ids = effect_ids(body);
            let s = h.session(id).unwrap();
            let results: Vec<Value> = ids
                .iter()
                .map(|eid| json!({ "id": eid, "result": if s.effects.remove(eid).is_some() { 0 } else { 1168 } }))
                .collect();
            single_or_many(body, results)
        }
        ("PUT", dev) | ("POST", dev) => {
            let Some(kind) = ChromaKind::from_rest_name(dev) else {
                return (404, err(1168));
            };
            // A batch may be posted as {"effects": [...]}.
            let items: Vec<&Value> = match body.get("effects").and_then(|e| e.as_array()) {
                Some(a) if method == "POST" => a.iter().collect(),
                _ => vec![body],
            };
            let mut results = Vec::new();
            for item in items {
                let frame = match decode_rest(kind, item) {
                    Ok(f) => f,
                    Err(code) => {
                        results.push(json!({ "result": code }));
                        continue;
                    }
                };
                if method == "PUT" {
                    if let Some(f) = frame {
                        h.apply(id, kind, f);
                    }
                    results.push(ok());
                } else {
                    let eid = new_uuid();
                    let list = frame.map(|f| vec![(kind, f)]).unwrap_or_default();
                    h.session(id).unwrap().effects.insert(eid.clone(), list);
                    results.push(json!({ "result": 0, "id": eid }));
                }
            }
            if body.get("effects").is_some() && method == "POST" {
                (200, json!({ "results": results }))
            } else {
                (200, results.into_iter().next().unwrap_or_else(ok))
            }
        }
        _ => (404, err(1168)),
    }
}

fn effect_ids(body: &Value) -> Vec<String> {
    if let Some(a) = body["ids"].as_array() {
        a.iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    } else {
        body["id"]
            .as_str()
            .map(|s| vec![s.to_string()])
            .unwrap_or_default()
    }
}

fn single_or_many(body: &Value, results: Vec<Value>) -> (u16, Value) {
    if body.get("ids").is_some() {
        (200, json!({ "results": results }))
    } else {
        (
            200,
            results
                .into_iter()
                .next()
                .map(|r| json!({ "result": r["result"] }))
                .unwrap_or_else(|| err(87)),
        )
    }
}

pub(crate) fn new_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut a = std::collections::hash_map::RandomState::new().build_hasher();
    a.write_u128(Instant::now().elapsed().as_nanos());
    let x = a.finish();
    let mut b = std::collections::hash_map::RandomState::new().build_hasher();
    b.write_u64(x);
    let y = b.finish();
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (x >> 32) as u32,
        (x >> 16) as u16,
        x as u16 & 0x0FFF,
        (y >> 48) as u16 & 0x3FFF | 0x8000,
        y & 0xFFFF_FFFF_FFFF
    )
}

/// Flatten a JSON colour array (1D or 2D). Returns (values, rows, cols).
fn json_grid(v: &Value) -> Option<(Vec<u32>, usize, usize)> {
    let a = v.as_array()?;
    if a.first().map(|x| x.is_array()).unwrap_or(false) {
        let cols = a
            .iter()
            .map(|r| r.as_array().map(|r| r.len()).unwrap_or(0))
            .max()
            .unwrap_or(0);
        let mut out = vec![0u32; a.len() * cols];
        for (r, row) in a.iter().enumerate() {
            for (c, x) in row.as_array()?.iter().enumerate() {
                out[r * cols + c] = x.as_u64().unwrap_or(0) as u32;
            }
        }
        Some((out, a.len(), cols))
    } else {
        Some((
            a.iter().map(|x| x.as_u64().unwrap_or(0) as u32).collect(),
            1,
            a.len(),
        ))
    }
}

/// Decode a REST effect body. Ok(None) = valid but unsupported (ignored).
pub fn decode_rest(kind: ChromaKind, body: &Value) -> Result<Option<Frame>, i64> {
    let effect = body["effect"].as_str().ok_or(87)?.to_ascii_uppercase();
    let param = &body["param"];
    let color = |key: &str| param[key].as_u64().map(|c| c as u32);
    Ok(match effect.as_str() {
        "CHROMA_NONE" => Some(Frame::Release),
        "CHROMA_STATIC" => Some(solid(kind, color("color").ok_or(87)?)),
        "CHROMA_CUSTOM" | "CHROMA_CUSTOM2" => {
            let (v, r, c) = json_grid(param).ok_or(87)?;
            let (v, r, c) = if kind == ChromaKind::Mouse && r == 1 {
                // Legacy 1D mouse array indexed by RZLED.
                (chroma_types::mouse_from_rzled(&v), 9, 7)
            } else {
                (v, r, c)
            };
            Some(Frame::Colors(fit_grid(kind, &v, r, c)))
        }
        "CHROMA_CUSTOM_KEY" => {
            let (cv, cr, cc) = json_grid(&param["color"]).ok_or(87)?;
            let mut base = fit_grid(kind, &cv, cr, cc);
            if let Some((kv, kr, kc)) = json_grid(&param["key"]) {
                let (rows, cols) = kind.grid();
                let mut keys = vec![0u32; rows * cols];
                for r in 0..rows.min(kr) {
                    for c in 0..cols.min(kc) {
                        keys[r * cols + c] = kv[r * kc + c];
                    }
                }
                overlay_keys(&mut base, &keys);
            }
            Some(Frame::Colors(base))
        }
        // Animated hardware effects are approximated by their first colour.
        "CHROMA_BREATHING" | "CHROMA_REACTIVE" | "CHROMA_BLINKING" => {
            color("color1").or(color("color")).map(|c| solid(kind, c))
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub() -> SharedHub {
        Arc::new(Mutex::new(Hub::default()))
    }

    #[test]
    fn rest_session_flow() {
        let h = hub();
        let (c, v) = route(
            &h,
            "POST",
            "/razer/chromasdk",
            &json!({"title": "Test"}),
            54235,
        );
        assert_eq!(c, 200);
        let uri = v["uri"].as_str().unwrap().to_string();
        let base = uri.trim_start_matches("http://localhost:54235");
        let (_, r) = route(
            &h,
            "PUT",
            &format!("{base}/keyboard"),
            &json!({"effect":"CHROMA_STATIC","param":{"color":255}}),
            54235,
        );
        assert_eq!(r["result"], 0);
        {
            let g = h.lock().unwrap();
            let (title, f) = g.active(ChromaKind::Keyboard).unwrap();
            assert_eq!(title, "Test");
            assert!(f.iter().all(|c| *c == 255));
        }
        // Stored effect, then apply.
        let mut grid = vec![vec![0u32; 7]; 9];
        grid[7][3] = 0x00FF00;
        let (_, r) = route(
            &h,
            "POST",
            &format!("{base}/mouse"),
            &json!({"effect":"CHROMA_CUSTOM2","param":grid}),
            54235,
        );
        let eid = r["id"].as_str().unwrap().to_string();
        assert!(h.lock().unwrap().active(ChromaKind::Mouse).is_none());
        let (_, r) = route(
            &h,
            "PUT",
            &format!("{base}/effect"),
            &json!({"id": eid}),
            54235,
        );
        assert_eq!(r["result"], 0);
        assert_eq!(
            h.lock().unwrap().active(ChromaKind::Mouse).unwrap().1[7 * 7 + 3],
            0x00FF00
        );
        // Heartbeat, release, delete.
        let (_, r) = route(&h, "PUT", &format!("{base}/heartbeat"), &Value::Null, 54235);
        assert!(r["tick"].as_u64().unwrap() >= 1);
        route(
            &h,
            "PUT",
            &format!("{base}/keyboard"),
            &json!({"effect":"CHROMA_NONE"}),
            54235,
        );
        assert!(h.lock().unwrap().active(ChromaKind::Keyboard).is_none());
        let (_, r) = route(&h, "DELETE", base, &Value::Null, 54235);
        assert_eq!(r["result"], 0);
        assert!(h.lock().unwrap().sessions.is_empty());
    }

    #[test]
    fn newest_app_wins() {
        let h = hub();
        let mut g = h.lock().unwrap();
        let a = g.open("A".into(), Source::Native);
        let b = g.open("B".into(), Source::Native);
        g.apply(a, ChromaKind::Keyboard, solid(ChromaKind::Keyboard, 1));
        std::thread::sleep(Duration::from_millis(2));
        g.apply(b, ChromaKind::Keyboard, solid(ChromaKind::Keyboard, 2));
        assert_eq!(g.active(ChromaKind::Keyboard).unwrap().0, "B");
        g.close(b);
        assert_eq!(g.active(ChromaKind::Keyboard).unwrap().0, "A");
    }

    #[test]
    fn custom_key_rest() {
        let mut color = vec![vec![0u32; 22]; 6];
        color[0][0] = 0xFF;
        let mut key = vec![vec![0u32; 22]; 6];
        key[2][3] = 0x0100_FF00;
        let f = decode_rest(
            ChromaKind::Keyboard,
            &json!({"effect":"CHROMA_CUSTOM_KEY","param":{"color":color,"key":key}}),
        )
        .unwrap()
        .unwrap();
        let Frame::Colors(v) = f else { panic!() };
        assert_eq!(v[0], 0xFF);
        assert_eq!(v[2 * 22 + 3], 0x00FF00);
    }

    #[test]
    fn bridge_port_constant() {
        assert_ne!(chroma_types::BRIDGE_PORT, chroma_types::REST_PORT);
    }
}
