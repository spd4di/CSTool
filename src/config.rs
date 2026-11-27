//! Settings stored as JSON in %LOCALAPPDATA%\CSTool\config.json (or ~/.config/cstool/config.json on Unix).

use serde_json::{json, Value};
use std::path::PathBuf;

pub const MAX_DELAY: u32 = 10;
pub const DEFAULT_PORT: u16 = 3210;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TargetType {
    Window = 0,
    Url = 1,
    App = 2,
    Pov = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None = 0,
    Close = 1,
    Pause = 2,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WindowSel {
    pub hwnd: isize,
    pub pid: u32,
    pub path: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub enabled: bool,
    pub auto_switch_out: bool,
    pub target_type: TargetType,
    pub window: Option<WindowSel>,
    pub url: String,
    pub app: String,
    pub delay: u32,
    pub return_delay: u32,
    pub action: Action,
    pub release_input: bool,
    pub check_updates: bool,
    pub port: u16,
    pub cs2_path: String,
    pub pov_player: String,
    pub pov_map_override: String,
    pub pov_pinned_bvid: String,
    pub pov_index: usize,
    pub pov_fallback_any_player: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            auto_switch_out: true,
            target_type: TargetType::Window,
            window: None,
            url: "https://space.bilibili.com/372881010".into(),
            app: String::new(),
            delay: 4,
            return_delay: 0,
            action: Action::None,
            release_input: false,
            check_updates: true,
            port: DEFAULT_PORT,
            cs2_path: String::new(),
            pov_player: String::new(),
            pov_map_override: String::new(),
            pov_pinned_bvid: String::new(),
            pov_index: 0,
            pov_fallback_any_player: true,
        }
    }
}

fn delay(value: &Value, fallback: u32) -> u32 {
    value.as_i64().unwrap_or(fallback as i64).clamp(0, MAX_DELAY as i64) as u32
}

fn text(value: &Value, fallback: &str) -> String {
    value.as_str().unwrap_or(fallback).to_string()
}

impl Config {
    pub fn path() -> PathBuf {
        if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local_app).join("CSTool").join("config.json");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("cstool").join("config.json");
        }
        PathBuf::from("config.json")
    }

    pub fn load() -> Config {
        let default = Config::default();
        let Ok(raw) = std::fs::read(Self::path()) else {
            return default;
        };
        let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
        let Ok(v) = serde_json::from_slice::<Value>(raw) else {
            return default;
        };
        let window = v.get("window").filter(|w| w.is_object()).map(|w| WindowSel {
            hwnd: w["hwnd"].as_i64().unwrap_or(0) as isize,
            pid: w["pid"].as_u64().unwrap_or(0) as u32,
            path: text(&w["path"], ""),
            title: text(&w["title"], ""),
        });
        Config {
            auto_switch_out: v["auto_switch_out"].as_bool().unwrap_or(default.auto_switch_out),
            enabled: v["enabled"].as_bool().unwrap_or(default.enabled),
            target_type: match v["target_type"].as_str() {
                Some("url") => TargetType::Url,
                Some("app") => TargetType::App,
                Some("pov") => TargetType::Pov,
                _ => TargetType::Window,
            },
            window: window.filter(|w| !w.path.is_empty()),
            url: text(&v["url"], &default.url).trim().to_string(),
            app: text(&v["app"], "").trim().to_string(),
            delay: delay(&v["delay"], default.delay),
            return_delay: delay(&v["return_delay"], default.return_delay),
            action: match v["action"].as_str() {
                Some("close") => Action::Close,
                Some("pause") => Action::Pause,
                _ => Action::None,
            },
            release_input: v["release_input"].as_bool().unwrap_or(false),
            check_updates: v["check_updates"].as_bool().unwrap_or(default.check_updates),
            port: v["port"]
                .as_u64()
                .filter(|p| (1..=65535).contains(p))
                .unwrap_or(DEFAULT_PORT as u64) as u16,
            cs2_path: text(&v["cs2_path"], ""),
            pov_player: text(&v["pov_player"], "").trim().to_string(),
            pov_map_override: text(&v["pov_map_override"], "").trim().to_string(),
            pov_pinned_bvid: text(&v["pov_pinned_bvid"], "").trim().to_string(),
            pov_index: v["pov_index"].as_u64().unwrap_or(0) as usize,
            pov_fallback_any_player: v["pov_fallback_any_player"]
                .as_bool()
                .unwrap_or(default.pov_fallback_any_player),
        }
    }

    pub fn to_json_value(&self) -> Value {
        let window = match &self.window {
            Some(w) => json!({"hwnd": w.hwnd, "pid": w.pid, "path": w.path, "title": w.title}),
            None => Value::Null,
        };
        json!({
            "enabled": self.enabled,
            "auto_switch_out": self.auto_switch_out,
            "target_type": match self.target_type {
                TargetType::Window => "window",
                TargetType::Url => "url",
                TargetType::App => "app",
                TargetType::Pov => "pov",
            },
            "window": window,
            "url": self.url,
            "app": self.app,
            "delay": self.delay,
            "return_delay": self.return_delay,
            "action": match self.action {
                Action::None => "none",
                Action::Close => "close",
                Action::Pause => "pause",
            },
            "release_input": self.release_input,
            "check_updates": self.check_updates,
            "port": self.port,
            "cs2_path": self.cs2_path,
            "pov_player": self.pov_player,
            "pov_map_override": self.pov_map_override,
            "pov_pinned_bvid": self.pov_pinned_bvid,
            "pov_index": self.pov_index,
            "pov_fallback_any_player": self.pov_fallback_any_player,
        })
    }

    pub fn apply_patch(&mut self, v: &Value) {
        if let Some(b) = v.get("enabled").and_then(|x| x.as_bool()) {
            self.enabled = b;
        }
        if let Some(b) = v.get("auto_switch_out").and_then(|x| x.as_bool()) {
            self.auto_switch_out = b;
        }
        if let Some(s) = v.get("target_type").and_then(|x| x.as_str()) {
            self.target_type = match s {
                "url" => TargetType::Url,
                "app" => TargetType::App,
                "pov" => TargetType::Pov,
                _ => TargetType::Window,
            };
        }
        if let Some(s) = v.get("url").and_then(|x| x.as_str()) {
            self.url = s.trim().to_string();
        }
        if let Some(s) = v.get("app").and_then(|x| x.as_str()) {
            self.app = s.trim().to_string();
        }
        if let Some(d) = v.get("delay") {
            if d.is_i64() || d.is_u64() {
                self.delay = delay(d, self.delay);
            }
        }
        if let Some(d) = v.get("return_delay") {
            if d.is_i64() || d.is_u64() {
                self.return_delay = delay(d, self.return_delay);
            }
        }
        if let Some(s) = v.get("action").and_then(|x| x.as_str()) {
            self.action = match s {
                "close" => Action::Close,
                "pause" => Action::Pause,
                _ => Action::None,
            };
        }
        if let Some(b) = v.get("release_input").and_then(|x| x.as_bool()) {
            self.release_input = b;
        }
        if let Some(s) = v.get("pov_player").and_then(|x| x.as_str()) {
            self.pov_player = s.trim().to_string();
        }
        if let Some(s) = v.get("pov_map_override").and_then(|x| x.as_str()) {
            self.pov_map_override = s.trim().to_string();
        }
        if let Some(s) = v.get("pov_pinned_bvid").and_then(|x| x.as_str()) {
            self.pov_pinned_bvid = s.trim().to_string();
        }
        if let Some(n) = v.get("pov_index").and_then(|x| x.as_u64()) {
            self.pov_index = n as usize;
        }
        if let Some(b) = v.get("pov_fallback_any_player").and_then(|x| x.as_bool()) {
            self.pov_fallback_any_player = b;
        }
    }

    pub fn save(&self) {
        let v = self.to_json_value();
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_vec_pretty(&v).unwrap_or_default());
    }
}
