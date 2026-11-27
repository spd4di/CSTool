//! Local CS2 Pro POV catalog management, map normalization, and (map, player) resolution.

use crate::config::Config;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const SAMPLE_CATALOG_JSON: &str = include_str!("../assets/pov_catalog.sample.json");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PovEntry {
    pub bvid: String,
    pub url: String,
    pub title: String,
    pub player: String,
    pub map: String,
    pub pubdate: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PovCatalog {
    pub updated_at: u64,
    pub source_mid: String,
    pub items: Vec<PovEntry>,
}

pub fn normalize_map(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let table: &[(&str, &[&str])] = &[
        ("de_mirage", &["de_mirage", "mirage", "荒漠迷城", "迷城"]),
        ("de_inferno", &["de_inferno", "inferno", "炼狱小镇", "小镇"]),
        ("de_dust2", &["de_dust2", "dust2", "dust 2", "dust ii", "炙热沙城", "沙二", "沙漠二"]),
        ("de_ancient", &["de_ancient", "ancient", "远古遗迹", "遗迹"]),
        ("de_anubis", &["de_anubis", "anubis", "阿努比斯"]),
        ("de_nuke", &["de_nuke", "nuke", "核子危机", "核子"]),
        ("de_overpass", &["de_overpass", "overpass", "死亡游乐园", "游乐园"]),
        ("de_vertigo", &["de_vertigo", "vertigo", "陨命大厦", "大厦"]),
        ("de_train", &["de_train", "train", "列车停放站", "火车"]),
    ];
    for (canonical, aliases) in table {
        if aliases.iter().any(|alias| lower == *alias || trimmed == *alias) {
            return (*canonical).to_string();
        }
    }
    if lower.starts_with("de_") {
        return lower;
    }
    format!("de_{lower}")
}

impl PovCatalog {
    pub fn path() -> PathBuf {
        if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local_app).join("CSTool").join("pov_catalog.json");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("cstool").join("pov_catalog.json");
        }
        PathBuf::from("pov_catalog.json")
    }

    pub fn load_default() -> Self {
        let candidates = [
            Self::path(),
            PathBuf::from("pov_catalog.json"),
            PathBuf::from("assets").join("pov_catalog.json"),
        ];
        for path in &candidates {
            if path.is_file() {
                if let Ok(cat) = Self::load_from(path) {
                    if !cat.items.is_empty() {
                        return cat;
                    }
                }
            }
        }
        Self::from_json_bytes(SAMPLE_CATALOG_JSON.as_bytes()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|e| format!("读取片单失败: {e}"))?;
        let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
        Self::from_json_bytes(raw)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {e}"))?;
        }
        std::fs::write(path, self.to_json_bytes()).map_err(|e| format!("写入片单失败: {e}"))
    }

    pub fn from_json_bytes(raw: &[u8]) -> Result<Self, String> {
        let v: Value = serde_json::from_slice(raw).map_err(|e| format!("片单 JSON 解析失败: {e}"))?;
        let raw_items = if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
            arr
        } else if let Some(arr) = v.as_array() {
            arr
        } else {
            return Err("片单 JSON 缺少 items 数组".into());
        };

        let mut items = Vec::with_capacity(raw_items.len());
        for item in raw_items {
            let bvid = item["bvid"].as_str().unwrap_or("").trim().to_string();
            let title = item["title"].as_str().unwrap_or("").trim().to_string();
            if bvid.is_empty() && title.is_empty() {
                continue;
            }
            let url = match item["url"].as_str().map(str::trim).filter(|u| !u.is_empty()) {
                Some(u) => u.to_string(),
                None if !bvid.is_empty() => format!("https://www.bilibili.com/video/{bvid}"),
                None => continue,
            };
            let player = item["player"].as_str().unwrap_or("").trim().to_string();
            let map_raw = item["map"].as_str().unwrap_or("").trim();
            let map = if map_raw.is_empty() {
                String::new()
            } else {
                normalize_map(map_raw)
            };
            let pubdate = item["pubdate"].as_u64().unwrap_or(0);
            items.push(PovEntry {
                bvid,
                url,
                title,
                player,
                map,
                pubdate,
            });
        }

        Ok(PovCatalog {
            updated_at: v["updated_at"].as_u64().unwrap_or(0),
            source_mid: v["source_mid"].as_str().unwrap_or("372881010").to_string(),
            items,
        })
    }

    pub fn to_json_value(&self) -> Value {
        let items: Vec<Value> = self
            .items
            .iter()
            .map(|e| {
                json!({
                    "bvid": e.bvid,
                    "url": e.url,
                    "title": e.title,
                    "player": e.player,
                    "map": e.map,
                    "pubdate": e.pubdate,
                })
            })
            .collect();
        json!({
            "updated_at": self.updated_at,
            "source_mid": self.source_mid,
            "items": items,
        })
    }

    pub fn to_json_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&self.to_json_value()).unwrap_or_default()
    }

    pub fn players(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        for item in &self.items {
            if !item.player.is_empty() {
                set.insert(item.player.clone());
            }
        }
        set.into_iter().collect()
    }

    pub fn maps(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        for item in &self.items {
            if !item.map.is_empty() {
                set.insert(item.map.clone());
            }
        }
        set.into_iter().collect()
    }

    pub fn filter(&self, map: &str, player: &str) -> Vec<PovEntry> {
        let norm_map = normalize_map(map);
        let player_trim = player.trim();
        self.items
            .iter()
            .filter(|item| {
                let map_ok = norm_map.is_empty() || item.map == norm_map;
                let player_ok = player_trim.is_empty()
                    || item.player.eq_ignore_ascii_case(player_trim);
                map_ok && player_ok
            })
            .cloned()
            .collect()
    }

    pub fn resolve_entry(&self, current_map: &str, cfg: &Config) -> Option<PovEntry> {
        if self.items.is_empty() {
            return None;
        }
        if !cfg.pov_pinned_bvid.trim().is_empty() {
            if let Some(pinned) = self
                .items
                .iter()
                .find(|e| e.bvid.eq_ignore_ascii_case(cfg.pov_pinned_bvid.trim()))
            {
                return Some(pinned.clone());
            }
        }

        let effective_map = if !cfg.pov_map_override.trim().is_empty() {
            normalize_map(&cfg.pov_map_override)
        } else {
            normalize_map(current_map)
        };

        let matches = self.filter(&effective_map, &cfg.pov_player);
        if !matches.is_empty() {
            return Some(matches[cfg.pov_index % matches.len()].clone());
        }

        if cfg.pov_fallback_any_player && !cfg.pov_player.trim().is_empty() {
            let map_only = self.filter(&effective_map, "");
            if !map_only.is_empty() {
                return Some(map_only[cfg.pov_index % map_only.len()].clone());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_catalog() -> PovCatalog {
        PovCatalog::from_json_bytes(SAMPLE_CATALOG_JSON.as_bytes()).unwrap()
    }

    #[test]
    fn normalizes_english_and_chinese_map_names() {
        assert_eq!(normalize_map("Mirage"), "de_mirage");
        assert_eq!(normalize_map("荒漠迷城"), "de_mirage");
        assert_eq!(normalize_map("de_inferno"), "de_inferno");
        assert_eq!(normalize_map("炼狱小镇"), "de_inferno");
        assert_eq!(normalize_map("Dust 2"), "de_dust2");
        assert_eq!(normalize_map(""), "");
    }

    #[test]
    fn resolves_by_map_and_player_and_rotates_index() {
        let cat = sample_catalog();
        let mut cfg = Config {
            pov_player: "donk".into(),
            ..Config::default()
        };
        let mirage = cat.resolve_entry("de_mirage", &cfg).unwrap();
        assert_eq!(mirage.player, "donk");
        assert_eq!(mirage.map, "de_mirage");

        let inferno = cat.resolve_entry("de_inferno", &cfg).unwrap();
        assert_eq!(inferno.player, "donk");
        assert_eq!(inferno.map, "de_inferno");

        // All-player Mirage rotation across donk & ropz
        cfg.pov_player.clear();
        cfg.pov_index = 0;
        let m0 = cat.resolve_entry("de_mirage", &cfg).unwrap();
        cfg.pov_index = 1;
        let m1 = cat.resolve_entry("de_mirage", &cfg).unwrap();
        assert_ne!(m0.bvid, m1.bvid);
    }

    #[test]
    fn pinned_bvid_and_fallback_work() {
        let cat = sample_catalog();
        let mut cfg = Config {
            pov_player: "m0NESY".into(),
            pov_fallback_any_player: true,
            ..Config::default()
        };
        // m0NESY has no de_mirage in sample -> falls back to Mirage entry
        let fallback = cat.resolve_entry("de_mirage", &cfg).unwrap();
        assert_eq!(fallback.map, "de_mirage");

        cfg.pov_fallback_any_player = false;
        assert!(cat.resolve_entry("de_mirage", &cfg).is_none());

        cfg.pov_pinned_bvid = "BV1bb411c7mH".into();
        let pinned = cat.resolve_entry("de_mirage", &cfg).unwrap();
        assert_eq!(pinned.bvid, "BV1bb411c7mH");
    }
}
