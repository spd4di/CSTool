//! Receives CS2 Game State Integration messages and shares the local port with the Web Console.

use crate::engine::Snapshot;
use crate::web::SharedState;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CFG_NAME: &str = "gamestate_integration_cstool.cfg";
const MAX_BODY: usize = 4 << 20;

pub static LAST_MESSAGE: AtomicU64 = AtomicU64::new(0);

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn bind(port: u16) -> Option<(TcpListener, u16)> {
    (port..=port.saturating_add(9))
        .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok().map(|l| (l, p)))
}

pub fn serve(listener: TcpListener, deliver: impl Fn(Snapshot)) {
    for stream in listener.incoming().flatten() {
        if let Some(body) = read_request(stream) {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                LAST_MESSAGE.store(now(), Ordering::Relaxed);
                deliver(parse(&value));
            }
        }
    }
}

pub fn serve_with_web(
    listener: TcpListener,
    shared: Arc<Mutex<SharedState>>,
    deliver: impl Fn(Snapshot),
) {
    for mut stream in listener.incoming().flatten() {
        let Some((method, path, body)) = read_http_request(&mut stream) else {
            continue;
        };
        if method == "POST" && (path == "/" || path.starts_with("/gsi")) {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
            );
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                LAST_MESSAGE.store(now(), Ordering::Relaxed);
                let snap = parse(&value);
                if let Ok(mut guard) = shared.lock() {
                    guard.last_snapshot = snap.clone();
                }
                deliver(snap);
            }
        } else {
            let resp = crate::web::handle_http(&method, &path, &body, &shared);
            let _ = stream.write_all(&resp.to_bytes());
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut data = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if data.len() > 16384 {
            return None;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
    };
    let head_raw = String::from_utf8_lossy(&data[..header_end]);
    let mut lines = head_raw.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let path = parts.next().unwrap_or("/").to_string();

    let head = head_raw.to_ascii_lowercase();
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    if length > MAX_BODY {
        return None;
    }
    let mut body = data.split_off(header_end);
    if body.len() < length
        && head
            .lines()
            .any(|l| l.strip_prefix("expect:").is_some_and(|v| v.trim() == "100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    while body.len() < length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Some((method, path, body))
}

fn read_request(mut stream: TcpStream) -> Option<Vec<u8>> {
    let (method, _path, body) = read_http_request(&mut stream)?;
    if method != "POST" {
        let _ = stream.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return None;
    }
    let _ = stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
    );
    Some(body)
}

pub fn parse(v: &Value) -> Snapshot {
    let player = &v["player"];
    let map_name = v["map"]["name"].as_str().unwrap_or("").trim().to_string();
    let map_phase = v["map"]["phase"].as_str().unwrap_or("").to_string();
    let round_phase = v["round"]["phase"].as_str().unwrap_or("").to_string();
    if !player.as_object().is_some_and(|o| !o.is_empty()) {
        return Snapshot {
            map_name,
            map_phase,
            round_phase,
            ..Snapshot::default()
        };
    }
    let own_id = v["provider"]["steamid"].as_str().unwrap_or("");
    let player_id = player["steamid"].as_str().unwrap_or("");
    let team = player["team"].as_str().unwrap_or("").to_string();
    let observing = (!own_id.is_empty() && !player_id.is_empty() && own_id != player_id)
        || !player["spectarget"].is_null()
        || player["activity"].as_str() == Some("spectating")
        || !matches!(team.as_str(), "T" | "CT");
    Snapshot {
        has_player: true,
        health: player["state"]["health"].as_i64().unwrap_or(100),
        observing,
        round_phase,
        map_phase,
        map_name,
        team,
    }
}

fn cfg_content(port: u16) -> String {
    format!(
        "\"CSTool\"\r\n{{\r\n    \"uri\" \"http://127.0.0.1:{port}\"\r\n    \"timeout\" \"1.0\"\r\n    \"buffer\"  \"0.0\"\r\n    \"throttle\" \"0.0\"\r\n    \"heartbeat\" \"1.0\"\r\n    \"data\"\r\n    {{\r\n        \"provider\" \"1\"\r\n        \"map\" \"1\"\r\n        \"round\" \"1\"\r\n        \"player_id\" \"1\"\r\n        \"player_state\" \"1\"\r\n    }}\r\n}}\r\n"
    )
}

fn cfg_dir(cs2_path: &str) -> PathBuf {
    Path::new(cs2_path).join("game").join("csgo").join("cfg")
}

#[derive(PartialEq, Clone, Copy)]
pub enum CfgStatus {
    NoGame,
    Missing,
    Outdated,
    Ready,
}

pub fn cfg_status(cs2_path: &str, port: u16) -> CfgStatus {
    let dir = cfg_dir(cs2_path);
    if cs2_path.is_empty() || !dir.is_dir() {
        return CfgStatus::NoGame;
    }
    match std::fs::read_to_string(dir.join(CFG_NAME)) {
        Ok(text) if text == cfg_content(port) => CfgStatus::Ready,
        Ok(_) => CfgStatus::Outdated,
        Err(_) => CfgStatus::Missing,
    }
}

pub fn write_cfg(cs2_path: &str, port: u16) -> bool {
    let dir = cfg_dir(cs2_path);
    !cs2_path.is_empty() && dir.is_dir() && std::fs::write(dir.join(CFG_NAME), cfg_content(port)).is_ok()
}

pub fn has_cs2_binary(cs2_path: &str) -> bool {
    !cs2_path.is_empty()
        && Path::new(cs2_path)
            .join("game")
            .join("bin")
            .join("win64")
            .join("cs2.exe")
            .is_file()
}

pub fn find_cs2(steam_path: &str) -> Option<String> {
    let mut libraries = vec![if cfg!(windows) {
        steam_path.replace('/', "\\")
    } else {
        steam_path.to_string()
    }];
    let vdf = Path::new(steam_path)
        .join("steamapps")
        .join("libraryfolders.vdf");
    for line in std::fs::read_to_string(vdf).unwrap_or_default().lines() {
        let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        for pair in quoted.windows(2) {
            if pair[0].eq_ignore_ascii_case("path") {
                libraries.push(pair[1].replace("\\\\", "\\"));
            }
        }
    }
    let candidates: Vec<String> = libraries
        .into_iter()
        .map(|lib| {
            Path::new(&lib)
                .join("steamapps")
                .join("common")
                .join("Counter-Strike Global Offensive")
                .to_string_lossy()
                .into_owned()
        })
        .filter(|game| cfg_dir(game).is_dir())
        .collect();
    candidates
        .iter()
        .find(|game| has_cs2_binary(game))
        .cloned()
        .or_else(|| candidates.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn own_player_is_not_observing_and_parses_map_and_team() {
        let s = parse(&json!({
            "provider": {"steamid": "1"},
            "player": {"steamid": "1", "team": "CT", "activity": "playing", "state": {"health": 0}},
            "round": {"phase": "live"},
            "map": {"name": "de_mirage", "phase": "live"}
        }));
        assert_eq!(
            s,
            Snapshot {
                has_player: true,
                health: 0,
                observing: false,
                round_phase: "live".into(),
                map_phase: "live".into(),
                map_name: "de_mirage".into(),
                team: "CT".into(),
            }
        );
    }

    #[test]
    fn spectated_player_and_menu_are_observing() {
        let other = parse(&json!({
            "provider": {"steamid": "1"},
            "player": {"steamid": "2", "team": "CT", "state": {"health": 55}}
        }));
        assert!(other.observing && other.health == 55);
        let menu = parse(&json!({"provider": {"steamid": "1"}, "player": {"steamid": "1", "activity": "menu"}}));
        assert!(menu.observing);
        assert!(!parse(&json!({"provider": {"steamid": "1"}})).has_player);
    }

    #[test]
    fn find_cs2_prefers_real_install_over_leftover_cfg_dir() {
        let root = std::env::temp_dir().join(format!("cstool_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let steam = root.join("Steam");
        let lib2 = root.join("SteamLibrary");
        let ghost_cfg = steam
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive")
            .join("game")
            .join("csgo")
            .join("cfg");
        let real_game = lib2
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive");
        std::fs::create_dir_all(&ghost_cfg).unwrap();
        std::fs::create_dir_all(real_game.join("game").join("csgo").join("cfg")).unwrap();
        std::fs::create_dir_all(real_game.join("game").join("bin").join("win64")).unwrap();
        std::fs::write(
            real_game.join("game").join("bin").join("win64").join("cs2.exe"),
            b"",
        )
        .unwrap();
        let vdf = format!(
            "\"libraryfolders\"\n{{\n  \"1\" {{ \"path\" \"{}\" }}\n}}\n",
            lib2.to_string_lossy().replace('\\', "\\\\")
        );
        std::fs::write(steam.join("steamapps").join("libraryfolders.vdf"), vdf).unwrap();

        let found = find_cs2(&steam.to_string_lossy());
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(found.as_deref(), Some(real_game.to_string_lossy().as_ref()));
    }

    #[test]
    fn read_request_answers_expect_100_continue_without_stalling() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let body = b"{\"provider\":{\"steamid\":\"1\"}}";
            let headers = format!(
                "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            stream.write_all(headers.as_bytes()).unwrap();
            let mut interim = [0u8; 64];
            let n = stream.read(&mut interim).unwrap();
            assert!(String::from_utf8_lossy(&interim[..n]).starts_with("HTTP/1.1 100"));
            stream.write_all(body).unwrap();
        });
        let (server_stream, _) = listener.accept().unwrap();
        let received = read_request(server_stream);
        client.join().unwrap();
        assert!(received.is_some());
    }
}
