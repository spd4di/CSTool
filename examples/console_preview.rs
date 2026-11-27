//! Cross-platform Web Console & mock CS2 GSI preview server (runnable on macOS/Linux/Windows).

use cstool::config::{Action, Config, TargetType};
use cstool::gsi;
use cstool::pov::PovCatalog;
use cstool::web::SharedState;
use std::sync::{Arc, Mutex};

fn main() {
    let mut cfg = Config::load();
    cfg.target_type = TargetType::Pov;
    cfg.action = Action::Pause;
    if cfg.pov_player.is_empty() {
        cfg.pov_player = "donk".into();
    }

    let catalog = PovCatalog::load_default();
    let count = catalog.items.len();
    let (listener, port) = gsi::bind(cfg.port).expect("failed to bind local preview port");
    let shared = Arc::new(Mutex::new(SharedState::new(cfg, catalog)));

    println!("CSTool POV Web 控制台预览已启动：");
    println!("  控制台地址: http://127.0.0.1:{port}/");
    println!("  已加载片单: {count} 部 POV");
    println!();
    println!("可另开终端模拟 CS2 推入当前地图（Mirage）：");
    println!(
        "  curl -s -X POST http://127.0.0.1:{port}/ -d '{{\"provider\":{{\"steamid\":\"1\"}},\"map\":{{\"name\":\"de_mirage\",\"phase\":\"live\"}},\"round\":{{\"phase\":\"live\"}},\"player\":{{\"steamid\":\"1\",\"team\":\"CT\",\"activity\":\"playing\",\"state\":{{\"health\":0}}}}}}'"
    );

    gsi::serve_with_web(listener, shared, |snap| {
        println!(
            "[GSI] map={} phase={}/{} health={} observing={}",
            snap.map_name, snap.map_phase, snap.round_phase, snap.health, snap.observing
        );
    });
}
