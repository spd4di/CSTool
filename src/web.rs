//! Lightweight embedded Web Console & JSON API served on the existing GSI listener.

use crate::config::Config;
use crate::engine::Snapshot;
use crate::gsi::{now, LAST_MESSAGE};
use crate::pov::{normalize_map, PovCatalog, PovEntry};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const CONSOLE_HTML: &str = include_str!("../assets/console.html");

pub struct HttpResponse {
    pub status: &'static str,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl HttpResponse {
    fn json(status: &'static str, value: &Value) -> Self {
        HttpResponse {
            status,
            content_type: "application/json; charset=utf-8",
            body: serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec()),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let header = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            self.status,
            self.content_type,
            self.body.len()
        );
        let mut out = header.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

pub struct SharedState {
    pub cfg: Config,
    pub catalog: PovCatalog,
    pub catalog_path: PathBuf,
    pub last_snapshot: Snapshot,
    pub persist_config: bool,
    pub on_config_updated: Option<Box<dyn Fn(&Config) + Send + Sync>>,
}

impl SharedState {
    pub fn new(cfg: Config, catalog: PovCatalog) -> Self {
        SharedState {
            cfg,
            catalog,
            catalog_path: PovCatalog::path(),
            last_snapshot: Snapshot::default(),
            persist_config: true,
            on_config_updated: None,
        }
    }

    fn state_json(&self) -> Value {
        let current_pov = self
            .catalog
            .resolve_entry(&self.last_snapshot.map_name, &self.cfg)
            .map(|e| {
                json!({
                    "bvid": e.bvid,
                    "url": e.url,
                    "title": e.title,
                    "player": e.player,
                    "map": e.map,
                    "pubdate": e.pubdate,
                })
            });
        let last = LAST_MESSAGE.load(Ordering::Relaxed);
        let gsi_connected = last > 0 && now().saturating_sub(last) <= 30;
        json!({
            "config": self.cfg.to_json_value(),
            "live_snapshot": {
                "has_player": self.last_snapshot.has_player,
                "health": self.last_snapshot.health,
                "observing": self.last_snapshot.observing,
                "round_phase": self.last_snapshot.round_phase,
                "map_phase": self.last_snapshot.map_phase,
                "map_name": self.last_snapshot.map_name,
                "team": self.last_snapshot.team,
            },
            "gsi_connected": gsi_connected,
            "current_pov": current_pov,
            "catalog_count": self.catalog.items.len(),
        })
    }
}

pub fn handle_http(
    method: &str,
    path: &str,
    body: &[u8],
    shared: &Arc<Mutex<SharedState>>,
) -> HttpResponse {
    let path_only = path.split('?').next().unwrap_or(path);
    match (method, path_only) {
        ("GET", "/") | ("GET", "/index.html") => HttpResponse {
            status: "200 OK",
            content_type: "text/html; charset=utf-8",
            body: CONSOLE_HTML.as_bytes().to_vec(),
        },
        ("GET", "/api/state") => {
            let guard = shared.lock().unwrap();
            HttpResponse::json("200 OK", &guard.state_json())
        }
        ("POST", "/api/config") => {
            let Ok(patch) = serde_json::from_slice::<Value>(body) else {
                return HttpResponse::json("400 Bad Request", &json!({"error": "invalid JSON"}));
            };
            let mut guard = shared.lock().unwrap();
            guard.cfg.apply_patch(&patch);
            if guard.persist_config {
                guard.cfg.save();
            }
            let updated_cfg = guard.cfg.clone();
            if let Some(cb) = &guard.on_config_updated {
                cb(&updated_cfg);
            }
            HttpResponse::json("200 OK", &guard.state_json())
        }
        ("GET", "/api/catalog") => {
            let guard = shared.lock().unwrap();
            let mut val = guard.catalog.to_json_value();
            if let Some(obj) = val.as_object_mut() {
                obj.insert("players".into(), json!(guard.catalog.players()));
                obj.insert("maps".into(), json!(guard.catalog.maps()));
            }
            HttpResponse::json("200 OK", &val)
        }
        ("POST", "/api/catalog") => {
            let catalog = match PovCatalog::from_json_bytes(body) {
                Ok(cat) => cat,
                Err(err) => {
                    return HttpResponse::json("400 Bad Request", &json!({"error": err}));
                }
            };
            let mut guard = shared.lock().unwrap();
            let count = catalog.items.len();
            if guard.persist_config {
                if let Err(err) = catalog.save_to(&guard.catalog_path) {
                    return HttpResponse::json(
                        "500 Internal Server Error",
                        &json!({"error": err}),
                    );
                }
            }
            guard.catalog = catalog;
            guard.cfg.pov_index = 0;
            guard.cfg.pov_pinned_bvid.clear();
            if guard.persist_config {
                guard.cfg.save();
            }
            HttpResponse::json("200 OK", &json!({"ok": true, "count": count}))
        }
        ("POST", "/api/catalog/add") => {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                return HttpResponse::json("400 Bad Request", &json!({"error": "JSON 格式错误"}));
            };
            let url = payload["url"].as_str().unwrap_or("").trim().to_string();
            if url.is_empty() {
                return HttpResponse::json("400 Bad Request", &json!({"error": "请填写视频链接"}));
            }
            let player = payload["player"].as_str().unwrap_or("").trim().to_string();
            let map_raw = payload["map"].as_str().unwrap_or("").trim();
            let map = if map_raw.is_empty() {
                String::new()
            } else {
                normalize_map(map_raw)
            };
            let bvid = payload["bvid"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| extract_bvid(&url))
                .unwrap_or_else(|| custom_id_from_url(&url));
            let title = payload["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let p = if player.is_empty() { "CS2" } else { player.as_str() };
                    let m = if map.is_empty() { "All Maps" } else { map.as_str() };
                    format!("{p} {m} POV")
                });
            let entry = PovEntry {
                bvid: bvid.clone(),
                url: url.clone(),
                title,
                player,
                map,
                pubdate: now(),
            };
            let mut guard = shared.lock().unwrap();
            guard
                .catalog
                .items
                .retain(|existing| existing.bvid != bvid && existing.url != url);
            guard.catalog.items.insert(0, entry.clone());
            let count = guard.catalog.items.len();
            if guard.persist_config {
                if let Err(err) = guard.catalog.save_to(&guard.catalog_path) {
                    return HttpResponse::json(
                        "500 Internal Server Error",
                        &json!({"error": err}),
                    );
                }
            }
            HttpResponse::json(
                "200 OK",
                &json!({
                    "ok": true,
                    "count": count,
                    "entry": {
                        "bvid": entry.bvid,
                        "url": entry.url,
                        "title": entry.title,
                        "player": entry.player,
                        "map": entry.map,
                    }
                }),
            )
        }
        ("POST", "/api/pov/next") => {
            let mut guard = shared.lock().unwrap();
            guard.cfg.pov_pinned_bvid.clear();
            guard.cfg.pov_index = guard.cfg.pov_index.wrapping_add(1);
            if guard.persist_config {
                guard.cfg.save();
            }
            let updated_cfg = guard.cfg.clone();
            if let Some(cb) = &guard.on_config_updated {
                cb(&updated_cfg);
            }
            HttpResponse::json("200 OK", &guard.state_json())
        }
        _ => HttpResponse::json("404 Not Found", &json!({"error": "not found"})),
    }
}

fn extract_bvid(url: &str) -> Option<String> {
    let idx = url.find("BV")?;
    let tail = &url[idx..];
    let len = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    (len >= 10).then(|| tail[..len].to_string())
}

fn custom_id_from_url(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in url.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("CUSTOM-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TargetType;
    use crate::gsi::{self, serve_with_web};
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn http_call(addr: std::net::SocketAddr, req: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(req.as_bytes()).unwrap();
        let mut buf = String::new();
        stream.read_to_string(&mut buf).unwrap();
        buf
    }

    #[test]
    fn web_console_routes_and_gsi_work_on_same_listener() {
        let (listener, port) = gsi::bind(0).unwrap();
        let addr = listener.local_addr().unwrap();
        let _ = port;
        let cfg = Config {
            target_type: TargetType::Pov,
            pov_player: "donk".into(),
            ..Config::default()
        };
        let cat = PovCatalog::load_default();
        let mut state = SharedState::new(cfg, cat);
        state.persist_config = false;
        let shared = Arc::new(Mutex::new(state));
        let shared_srv = Arc::clone(&shared);

        std::thread::spawn(move || {
            serve_with_web(listener, shared_srv, |_snap| {});
        });

        // 1. GET /
        let html_resp = http_call(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(html_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(html_resp.contains("CSTool POV"));

        // 2. POST / (CS2 GSI snapshot with map_name)
        let gsi_body = r#"{"provider":{"steamid":"1"},"map":{"name":"de_mirage","phase":"live"},"round":{"phase":"live"},"player":{"steamid":"1","team":"CT","activity":"playing","state":{"health":100}}}"#;
        let gsi_req = format!(
            "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
            gsi_body.len(),
            gsi_body
        );
        let gsi_resp = http_call(addr, &gsi_req);
        assert!(gsi_resp.starts_with("HTTP/1.1 200 OK"));

        // 3. GET /api/state resolves donk + de_mirage
        let st_resp = http_call(addr, "GET /api/state HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(st_resp.contains("\"map_name\":\"de_mirage\""));
        assert!(st_resp.contains("BV1xx411c7mD"));

        // 4. POST /api/config switches player to NiKo & map override de_nuke
        let cfg_body = r#"{"pov_player":"NiKo","pov_map_override":"de_nuke"}"#;
        let cfg_req = format!(
            "POST /api/config HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
            cfg_body.len(),
            cfg_body
        );
        let cfg_resp = http_call(addr, &cfg_req);
        assert!(cfg_resp.contains("BV1bb411c7mH"));

        // 5. POST /api/pov/next rotates index
        let next_req = "POST /api/pov/next HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n{}";
        let next_resp = http_call(addr, next_req);
        assert!(next_resp.contains("\"pov_index\":1"));

        // 6. POST /api/catalog/add appends custom player & POV URL
        let add_body = r#"{"url":"https://www.bilibili.com/video/BV1999999999","player":"JamYoung","map":"Inferno","title":"JamYoung Inferno POV"}"#;
        let add_req = format!(
            "POST /api/catalog/add HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
            add_body.len(),
            add_body
        );
        let add_resp = http_call(addr, &add_req);
        assert!(add_resp.contains("\"ok\":true"));
        assert!(add_resp.contains("\"map\":\"de_inferno\""));
        let cat_resp = http_call(addr, "GET /api/catalog HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(cat_resp.contains("JamYoung"));
    }
}
