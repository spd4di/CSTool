//! Death-switch state machine with dynamic Pro POV URL support.

use std::time::{Duration, Instant};

use crate::config::{Action, Config, TargetType, WindowSel};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub has_player: bool,
    pub health: i64,
    pub observing: bool,
    pub round_phase: String,
    pub map_phase: String,
    pub map_name: String,
    pub team: String,
}

pub trait Platform {
    fn schedule_switch_out(&mut self, ms: u32);
    fn start_return_timer(&mut self, ms: u32);
    fn stop_return_timer(&mut self);
    fn schedule_restore_game(&mut self);
    fn restore_game_now(&mut self);
    fn minimize_game(&mut self);
    fn prepare_input_switch(&mut self) -> bool;
    fn input_held(&self) -> bool;
    fn poll_release(&mut self);
    fn resolve_window(&mut self, sel: &WindowSel, rebind: bool) -> Result<Option<WindowSel>, ()>;
    fn activate_window(&mut self, window: &WindowSel) -> bool;
    fn close_window(&mut self, window: &WindowSel);
    fn send_media_key(&mut self);
    fn media_command(&mut self, play: bool, exe: Option<&str>) -> bool;
    fn schedule_media_check(&mut self, ms: u32);
    fn game_in_front(&self) -> bool;
    fn is_audio_playing(&mut self, app_exe: Option<&str>) -> bool;
    fn open_url(&mut self, url: &str) -> bool;
    fn browser_exe(&self, url: &str) -> Option<String>;
    fn launch_app(&mut self, path: &str) -> bool;
    fn app_exe_name(&mut self, path: &str) -> String;
    fn activate_browser(&mut self, exe: &str) -> bool;
    fn minimize_browser(&mut self, app_exe: Option<&str>);
    fn kill_browsers(&mut self);
    fn kill_app(&mut self, exe: &str);
    fn notify_failure(&mut self, message: &str);
    fn resolve_pov_url(&mut self, _map_name: &str, _cfg: &Config) -> Option<String> {
        None
    }
}

fn exe_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

fn normalized_url(url: &str) -> String {
    if url.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || url.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

#[derive(Default)]
pub struct Engine {
    is_dead: bool,
    triggered: bool,
    waiting_for_release: bool,
    played_in_foreground: bool,
    last_manual_focus: Option<bool>,
    previous_buy_phase: Option<bool>,
    last_manual_round_update: Option<Instant>,
    restore_pending: bool,
    media_toggled: bool,
    switched_config: Option<Config>,
    browser_target: Option<String>,
    opened_url: Option<String>,
    current_map: String,
    target_opened: bool,
    return_timer_active: bool,
    manual_return_pending: bool,
    last_return_trace: String,
    media_checks_left: u8,
    pause_recheck: Option<String>,
    pause_recheck_armed: bool,
    selected_window: Option<WindowSel>,
}

const MEDIA_CHECKS: u8 = 4;
const MEDIA_CHECK_INTERVAL_MS: u32 = 250;
const MAX_ROUND_DATA_GAP: Duration = Duration::from_secs(30);

impl Engine {
    fn pending(&self) -> bool {
        self.triggered || self.restore_pending || self.media_toggled
    }

    fn cancel_switch_out(&mut self) {
        if self.switched_config.is_none() {
            self.triggered = false;
            self.restore_pending = false;
            self.waiting_for_release = false;
        }
    }

    fn app_exe(cfg: &Config, p: &mut dyn Platform) -> Option<String> {
        if cfg.target_type == TargetType::App && !cfg.app.is_empty() {
            Some(p.app_exe_name(&cfg.app)).filter(|name| !name.is_empty())
        } else {
            None
        }
    }

    fn can_use_media_key(cfg: &Config, exe: Option<&str>) -> bool {
        !matches!(cfg.target_type, TargetType::Url | TargetType::Pov)
            && exe.is_some_and(|e| e.ends_with(".exe") && !crate::is_browser_exe(e))
    }

    fn target_url(&self, cfg: &Config, p: &mut dyn Platform) -> Option<String> {
        let raw = match cfg.target_type {
            TargetType::Url => (!cfg.url.is_empty()).then(|| cfg.url.clone()),
            TargetType::Pov => p
                .resolve_pov_url(&self.current_map, cfg)
                .or_else(|| (!cfg.url.is_empty()).then(|| cfg.url.clone())),
            _ => None,
        }?;
        Some(normalized_url(&raw))
    }

    pub fn on_config_changed(&mut self, cfg: &Config, p: &mut dyn Platform) {
        if !cfg.enabled {
            self.pause_recheck = None;
            self.pause_recheck_armed = false;
            if self.manual_return_pending {
                self.manual_return_pending = false;
                self.return_timer_active = false;
                p.stop_return_timer();
            }
            self.cancel_switch_out();
            if self.pending() {
                self.restore_context(cfg, p);
            }
        } else if !cfg.auto_switch_out {
            self.cancel_switch_out();
        } else if self.manual_return_pending {
            self.manual_return_pending = false;
            self.return_timer_active = false;
            p.stop_return_timer();
        }
    }

    pub fn on_snapshot(&mut self, s: &Snapshot, cfg: &Config, p: &mut dyn Platform) {
        if !s.map_name.is_empty() {
            self.current_map = s.map_name.clone();
        }
        if !cfg.auto_switch_out {
            self.cancel_switch_out();
        }
        let active =
            cfg.enabled && s.has_player && !s.observing && s.health > 0 && s.map_phase == "live";
        let intermission = cfg.enabled && s.has_player && s.map_phase == "intermission";
        let keep_manual_round =
            (!cfg.auto_switch_out && cfg.enabled && s.has_player && s.map_phase == "live")
                || intermission;
        let foreground = active && p.game_in_front();
        if crate::log::enabled() && cfg.enabled && !cfg.auto_switch_out {
            let trace = format!(
                "return-only state: round={:?} map={:?} player={} observing={} alive={} active={} game_in_front={} pending={} delay={}s",
                s.round_phase,
                s.map_phase,
                s.has_player,
                s.observing,
                s.health > 0,
                active,
                p.game_in_front(),
                self.manual_return_pending,
                cfg.return_delay,
            );
            if self.last_return_trace != trace {
                crate::log::write(&trace);
                self.last_return_trace = trace;
            }
        }
        if self.manual_return_pending
            && (!active || cfg.auto_switch_out || foreground || s.round_phase == "over")
        {
            self.manual_return_pending = false;
            self.return_timer_active = false;
            p.stop_return_timer();
            crate::log::write("return-only countdown cancelled");
        }
        let recent_round = self
            .last_manual_round_update
            .is_some_and(|received| received.elapsed() <= MAX_ROUND_DATA_GAP);
        let incomplete_update =
            cfg.enabled && !s.has_player && s.map_phase.is_empty() && s.round_phase.is_empty();
        if !recent_round {
            self.previous_buy_phase = None;
        }
        if (active || keep_manual_round)
            && (intermission || matches!(s.round_phase.as_str(), "freezetime" | "live" | "over"))
        {
            self.last_manual_round_update = Some(Instant::now());
        }
        if (!active && !keep_manual_round) || self.pending() {
            if !(incomplete_update && recent_round && !self.pending()) {
                self.played_in_foreground = false;
                self.last_manual_focus = None;
                self.previous_buy_phase = None;
                self.last_manual_round_update = None;
            }
        } else if !active {
            let in_front = p.game_in_front();
            if in_front && self.last_manual_focus == Some(false) {
                self.pause_manual_media(cfg, p);
            }
            self.last_manual_focus = Some(in_front);
            if intermission || matches!(s.round_phase.as_str(), "live" | "over") {
                self.previous_buy_phase = Some(false);
                self.played_in_foreground |= in_front;
            }
        } else if matches!(s.round_phase.as_str(), "freezetime" | "live" | "over") {
            let buy_phase = s.round_phase == "freezetime";
            let entered_buy =
                self.previous_buy_phase.replace(buy_phase) == Some(false) && buy_phase;
            let buy_return = entered_buy && (self.played_in_foreground || !cfg.auto_switch_out);
            let respawn_return = !cfg.auto_switch_out
                && self.is_dead
                && matches!(s.round_phase.as_str(), "live" | "freezetime");
            let auto_return = !foreground && (buy_return || respawn_return);
            let user_returned = foreground && self.last_manual_focus == Some(false);
            self.last_manual_focus = Some(foreground);
            if auto_return && !self.manual_return_pending {
                if cfg.auto_switch_out || cfg.return_delay == 0 {
                    self.finish_manual_return(cfg, p);
                } else {
                    self.manual_return_pending = true;
                }
            } else if user_returned {
                self.pause_manual_media(cfg, p);
            }
            if self.manual_return_pending && !self.return_timer_active {
                if cfg.return_delay == 0 {
                    self.manual_return_pending = false;
                    self.finish_manual_return(cfg, p);
                } else {
                    self.return_timer_active = true;
                    p.start_return_timer(cfg.return_delay * 1000);
                }
            }
            if entered_buy {
                self.played_in_foreground = false;
            }
            self.played_in_foreground |= foreground;
        }
        if !cfg.enabled {
            if self.pending() {
                self.restore_context(cfg, p);
            }
            return;
        }
        if self.waiting_for_release && (!s.has_player || (!s.observing && s.health > 0)) {
            self.cancel_switch_out();
        }
        if !s.has_player {
            self.cancel_switch_out();
            if !(incomplete_update && recent_round && !self.pending()) {
                self.is_dead = false;
            }
            return;
        }

        if !s.observing && s.health == 0 && !self.is_dead {
            self.pause_recheck = None;
            self.pause_recheck_armed = false;
            self.waiting_for_release = false;
            self.is_dead = true;
            if cfg.auto_switch_out {
                self.triggered = true;
                self.restore_pending = true;
                p.schedule_switch_out(if cfg.delay > 0 { cfg.delay * 1000 } else { 100 });
            }
        } else if !s.observing && s.health > 0 && self.is_dead && s.map_phase != "intermission" {
            self.is_dead = false;
        }

        if self.should_restore(s) {
            self.schedule_return(cfg, p);
        } else if self.return_timer_active && !self.manual_return_pending {
            self.return_timer_active = false;
            p.stop_return_timer();
        }
    }

    fn should_restore(&self, s: &Snapshot) -> bool {
        if !self.pending() || s.observing || s.map_phase == "intermission" {
            return false;
        }
        s.health > 0 && matches!(s.round_phase.as_str(), "freezetime" | "" | "live")
    }

    fn schedule_return(&mut self, cfg: &Config, p: &mut dyn Platform) {
        if self.return_timer_active {
            return;
        }
        if cfg.return_delay > 0 {
            self.triggered = false;
            self.restore_pending = true;
            self.return_timer_active = true;
            p.start_return_timer(cfg.return_delay * 1000);
        } else {
            self.restore_context(cfg, p);
        }
    }

    pub fn on_return_timer(&mut self, cfg: &Config, p: &mut dyn Platform) {
        if !self.return_timer_active {
            return;
        }
        if self.manual_return_pending {
            crate::log::write("return-only countdown elapsed");
            self.return_timer_active = false;
            self.manual_return_pending = false;
            if cfg.enabled && !cfg.auto_switch_out && !p.game_in_front() {
                self.finish_manual_return(cfg, p);
            }
        } else {
            self.restore_context(cfg, p);
        }
    }

    fn finish_manual_return(&mut self, cfg: &Config, p: &mut dyn Platform) {
        self.last_manual_focus = Some(true);
        p.restore_game_now();
        crate::log::write(&format!(
            "manual return attempted; CS2 in foreground: {}",
            p.game_in_front()
        ));
        self.pause_manual_media(cfg, p);
    }

    fn pause_manual_media(&mut self, cfg: &Config, p: &mut dyn Platform) {
        if cfg.action != Action::Pause {
            return;
        }
        let target = match cfg.target_type {
            TargetType::Window => cfg
                .window
                .as_ref()
                .map(|w| exe_name(&w.path))
                .filter(|e| !e.is_empty()),
            TargetType::Url | TargetType::Pov => self
                .opened_url
                .clone()
                .or_else(|| self.target_url(cfg, p))
                .and_then(|url| p.browser_exe(&url)),
            TargetType::App => Self::app_exe(cfg, p),
        };
        if let Some(exe) = target {
            let handled = p.media_command(false, Some(&exe));
            if matches!(cfg.target_type, TargetType::Url | TargetType::Pov)
                || crate::is_browser_exe(&exe)
            {
                self.pause_recheck = Some(exe);
                self.pause_recheck_armed = true;
                p.schedule_media_check(500);
            } else if !handled
                && Self::can_use_media_key(cfg, Some(&exe))
                && p.is_audio_playing(Some(&exe))
            {
                p.send_media_key();
            }
        }
    }

    pub fn on_return_delay_changed(&mut self, p: &mut dyn Platform) {
        if self.return_timer_active {
            self.return_timer_active = false;
            p.stop_return_timer();
        }
    }

    fn restore_context(&mut self, _cfg: &Config, p: &mut dyn Platform) {
        if self.return_timer_active {
            self.return_timer_active = false;
            p.stop_return_timer();
        }
        self.triggered = false;
        self.restore_pending = false;
        self.media_checks_left = 0;

        let Some(cfg) = self.switched_config.take() else {
            return;
        };
        let cfg = &cfg;
        match (cfg.target_type, cfg.action) {
            (TargetType::Window, Action::Close) if self.target_opened => {
                if let Some(selected) = self.selected_window.clone() {
                    match p.resolve_window(&selected, false) {
                        Ok(Some(window)) => p.close_window(&window),
                        Ok(None) => {}
                        Err(()) => p.notify_failure("无法关闭所选窗口，请手动关闭。"),
                    }
                }
            }
            (TargetType::Window, Action::Pause) if self.media_toggled => {
                let exe = self.media_exe(cfg, p);
                if !p.media_command(false, exe.as_deref())
                    && Self::can_use_media_key(cfg, exe.as_deref())
                    && p.is_audio_playing(exe.as_deref())
                {
                    p.send_media_key();
                }
            }
            (TargetType::Window, _) => {}
            (TargetType::Url | TargetType::Pov, Action::Close) => {
                if let Some(exe) = &self.browser_target {
                    p.kill_app(exe);
                }
                p.kill_browsers();
                self.opened_url = None;
            }
            (TargetType::App, Action::Close) => {
                if let Some(exe) = Self::app_exe(cfg, p) {
                    if self.browser_target.as_deref() == Some(exe.as_str()) {
                        self.opened_url = None;
                    }
                    p.kill_app(&exe);
                }
            }
            (_, Action::Pause) => {
                let exe = self.media_exe(cfg, p);
                if self.media_toggled
                    && exe.is_some()
                    && !p.media_command(false, exe.as_deref())
                    && Self::can_use_media_key(cfg, exe.as_deref())
                    && p.is_audio_playing(exe.as_deref())
                {
                    p.send_media_key();
                }
                if matches!(cfg.target_type, TargetType::Url | TargetType::Pov)
                    || exe.as_deref().is_some_and(|e| e.ends_with(".exe"))
                {
                    p.minimize_browser(exe.as_deref());
                }
            }
            (_, Action::None) => {}
        }

        p.schedule_restore_game();
        if self.media_toggled && cfg.action == Action::Pause {
            self.pause_recheck = self.media_exe(cfg, p).filter(|exe| {
                matches!(cfg.target_type, TargetType::Url | TargetType::Pov)
                    || crate::is_browser_exe(exe)
            });
            self.pause_recheck_armed = false;
        } else {
            self.pause_recheck = None;
            self.pause_recheck_armed = false;
        }
        self.media_toggled = false;
        self.target_opened = false;
    }

    pub fn on_restore_timer(&mut self, p: &mut dyn Platform) {
        if self.triggered || self.switched_config.is_some() {
            return;
        }
        p.restore_game_now();
        if self.pause_recheck.is_some() {
            self.pause_recheck_armed = true;
            p.schedule_media_check(500);
        }
    }

    fn ready_to_leave(&mut self, p: &mut dyn Platform) -> bool {
        self.waiting_for_release = !p.prepare_input_switch();
        if self.waiting_for_release {
            p.poll_release();
        }
        !self.waiting_for_release
    }

    pub fn on_switch_out_timer(&mut self, cfg: &Config, p: &mut dyn Platform) {
        if !self.triggered || !cfg.enabled || !cfg.auto_switch_out {
            self.cancel_switch_out();
            return;
        }
        if self.waiting_for_release && p.input_held() {
            p.poll_release();
            return;
        }

        if cfg.target_type == TargetType::Window {
            let resolved = match &cfg.window {
                Some(sel) => p.resolve_window(sel, true),
                None => Ok(None),
            };
            match resolved {
                Ok(Some(window)) => {
                    if !self.ready_to_leave(p) {
                        return;
                    }
                    p.minimize_game();
                    if p.activate_window(&window) {
                        self.target_opened = true;
                        self.selected_window = Some(window);
                        self.switched_config = Some(cfg.clone());
                        if cfg.action == Action::Pause {
                            self.start_media(cfg, p);
                        }
                    } else {
                        self.cancel_switch_out();
                        p.restore_game_now();
                        p.notify_failure("Windows 未允许切换到所选应用，请重试。");
                    }
                }
                Ok(None) => {
                    self.cancel_switch_out();
                    self.selected_window = None;
                    p.notify_failure("所选应用已关闭或有多个同名窗口，请在设置中重新选择。");
                }
                Err(()) => {
                    self.cancel_switch_out();
                    p.restore_game_now();
                    p.notify_failure("无法读取应用窗口，请重新选择应用。");
                }
            }
            return;
        }

        if !self.ready_to_leave(p) {
            return;
        }
        p.minimize_game();

        if cfg.target_type == TargetType::App {
            if cfg.app.is_empty() || !p.launch_app(&cfg.app) {
                self.cancel_switch_out();
                p.restore_game_now();
                return;
            }
        } else {
            let Some(url) = self.target_url(cfg, p) else {
                self.cancel_switch_out();
                p.restore_game_now();
                return;
            };
            let browser = p.browser_exe(&url);
            if self.opened_url.as_deref() != Some(url.as_str())
                || browser != self.browser_target
                || !browser.as_deref().is_some_and(|exe| p.activate_browser(exe))
            {
                if !p.open_url(&url) {
                    self.cancel_switch_out();
                    p.restore_game_now();
                    return;
                }
                self.opened_url = Some(url);
            }
            self.browser_target = browser;
        }

        self.switched_config = Some(cfg.clone());
        if cfg.action == Action::Pause {
            self.start_media(cfg, p);
        }
    }

    fn media_exe(&self, cfg: &Config, p: &mut dyn Platform) -> Option<String> {
        match cfg.target_type {
            TargetType::Window => self
                .selected_window
                .as_ref()
                .map(|w| exe_name(&w.path))
                .filter(|e| !e.is_empty()),
            TargetType::Url | TargetType::Pov => self.browser_target.clone(),
            _ => Self::app_exe(cfg, p),
        }
    }

    fn start_media(&mut self, cfg: &Config, p: &mut dyn Platform) {
        self.media_toggled = true;
        let exe = self.media_exe(cfg, p);
        let handled = exe.as_deref().is_some_and(|e| p.media_command(true, Some(e)));
        if handled || !Self::can_use_media_key(cfg, exe.as_deref()) {
            return;
        }
        self.media_checks_left = MEDIA_CHECKS;
        p.schedule_media_check(MEDIA_CHECK_INTERVAL_MS);
    }

    pub fn on_media_check_timer(&mut self, cfg: &Config, p: &mut dyn Platform) {
        if self.pause_recheck_armed {
            self.pause_recheck_armed = false;
            if let Some(exe) = self.pause_recheck.take() {
                if cfg.enabled && cfg.action == Action::Pause && p.game_in_front() {
                    p.media_command(false, Some(&exe));
                }
            }
            return;
        }
        if self.media_checks_left == 0 {
            return;
        }
        if !cfg.enabled || self.switched_config.is_none() {
            self.media_checks_left = 0;
            return;
        }
        let active_cfg = self.switched_config.as_ref().unwrap_or(cfg);
        let exe = self.media_exe(active_cfg, p);
        if p.is_audio_playing(exe.as_deref()) {
            self.media_checks_left = 0;
            return;
        }
        self.media_checks_left -= 1;
        if self.media_checks_left == 0 {
            p.send_media_key();
        } else {
            p.schedule_media_check(MEDIA_CHECK_INTERVAL_MS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pov::PovCatalog;

    #[derive(Default)]
    struct Mock {
        log: Vec<String>,
        activate_ok: bool,
        window_found: bool,
        audio_playing: bool,
        direct_media: bool,
        away: bool,
        held: bool,
        browser: String,
        app_exe_override: Option<String>,
        catalog: Option<PovCatalog>,
    }

    impl Platform for Mock {
        fn schedule_switch_out(&mut self, ms: u32) {
            self.log.push(format!("switch_out_in {ms}"));
        }
        fn start_return_timer(&mut self, ms: u32) {
            self.log.push(format!("return_in {ms}"));
        }
        fn stop_return_timer(&mut self) {
            self.log.push("stop_return".into());
        }
        fn schedule_restore_game(&mut self) {
            self.log.push("restore_game".into());
        }
        fn restore_game_now(&mut self) {
            self.log.push("restore_game_now".into());
        }
        fn minimize_game(&mut self) {
            self.log.push("minimize_game".into());
        }
        fn input_held(&self) -> bool {
            self.held
        }
        fn poll_release(&mut self) {
            self.log.push("poll".into());
        }
        fn prepare_input_switch(&mut self) -> bool {
            !self.held
        }
        fn resolve_window(&mut self, sel: &WindowSel, _rebind: bool) -> Result<Option<WindowSel>, ()> {
            Ok(self.window_found.then(|| sel.clone()))
        }
        fn activate_window(&mut self, _window: &WindowSel) -> bool {
            self.log.push("activate_window".into());
            self.activate_ok
        }
        fn close_window(&mut self, _window: &WindowSel) {
            self.log.push("close_window".into());
        }
        fn send_media_key(&mut self) {
            self.log.push("media_key".into());
        }
        fn schedule_media_check(&mut self, ms: u32) {
            self.log.push(format!("media_check_in {ms}"));
        }
        fn game_in_front(&self) -> bool {
            !self.away
        }
        fn media_command(&mut self, play: bool, _exe: Option<&str>) -> bool {
            if self.direct_media {
                self.log
                    .push(if play { "direct_play" } else { "direct_pause" }.into());
            }
            self.direct_media
        }
        fn is_audio_playing(&mut self, _app_exe: Option<&str>) -> bool {
            self.audio_playing
        }
        fn browser_exe(&self, url: &str) -> Option<String> {
            let exe = if self.browser.is_empty() {
                "msedge.exe"
            } else {
                &self.browser
            };
            url.contains(':').then(|| exe.into())
        }
        fn open_url(&mut self, url: &str) -> bool {
            self.log.push(format!("open_url {url}"));
            true
        }
        fn launch_app(&mut self, path: &str) -> bool {
            self.log.push(format!("launch {path}"));
            true
        }
        fn app_exe_name(&mut self, path: &str) -> String {
            self.app_exe_override
                .clone()
                .unwrap_or_else(|| path.to_lowercase())
        }
        fn activate_browser(&mut self, exe: &str) -> bool {
            let expected = if self.browser.is_empty() {
                "msedge.exe"
            } else {
                &self.browser
            };
            assert_eq!(exe, expected);
            self.log.push("activate_browser".into());
            true
        }
        fn minimize_browser(&mut self, app_exe: Option<&str>) {
            self.log.push("minimize_browser".into());
            if app_exe.is_none() {
                self.log.push("minimize_all_browsers".into());
            }
        }
        fn kill_browsers(&mut self) {
            self.log.push("kill_browsers".into());
        }
        fn kill_app(&mut self, exe: &str) {
            self.log.push(format!("kill {exe}"));
        }
        fn notify_failure(&mut self, message: &str) {
            self.log.push(format!("fail {message}"));
        }
        fn resolve_pov_url(&mut self, map_name: &str, cfg: &Config) -> Option<String> {
            self.catalog
                .as_ref()
                .and_then(|c| c.resolve_entry(map_name, cfg))
                .map(|e| e.url)
        }
    }

    fn snap(health: i64, observing: bool, round: &str, map: &str) -> Snapshot {
        Snapshot {
            has_player: true,
            health,
            observing,
            round_phase: round.into(),
            map_phase: map.into(),
            map_name: "de_mirage".into(),
            team: "CT".into(),
        }
    }

    fn window_cfg() -> Config {
        Config {
            window: Some(WindowSel {
                hwnd: 1,
                pid: 2,
                path: "c:\\a.exe".into(),
                title: "A".into(),
            }),
            delay: 0,
            ..Config::default()
        }
    }

    fn mock() -> Mock {
        Mock {
            activate_ok: true,
            window_found: true,
            ..Mock::default()
        }
    }

    fn has(m: &Mock, entry: &str) -> bool {
        m.log.iter().any(|l| l == entry)
    }

    #[test]
    fn death_switches_out_and_next_round_switches_back() {
        let (mut e, mut m, cfg) = (Engine::default(), mock(), window_cfg());
        e.on_snapshot(&snap(100, false, "live", "live"), &cfg, &mut m);
        assert!(m.log.is_empty());
        e.on_snapshot(&snap(0, false, "live", "live"), &cfg, &mut m);
        assert_eq!(m.log, ["switch_out_in 100"]);
        e.on_switch_out_timer(&cfg, &mut m);
        assert!(has(&m, "minimize_game") && has(&m, "activate_window"));
        e.on_snapshot(&snap(80, true, "live", "live"), &cfg, &mut m);
        assert!(!has(&m, "restore_game"));
        e.on_snapshot(&snap(0, false, "over", "live"), &cfg, &mut m);
        assert!(!has(&m, "restore_game"));
        e.on_snapshot(&snap(100, false, "freezetime", "live"), &cfg, &mut m);
        assert!(has(&m, "restore_game"));
    }

    #[test]
    fn rejected_release_waits_and_respawn_cancels() {
        for respawn in [true, false] {
            let (mut e, mut m, cfg) = (Engine::default(), mock(), window_cfg());
            m.held = true;
            e.on_snapshot(&snap(0, false, "live", "live"), &cfg, &mut m);
            e.on_switch_out_timer(&cfg, &mut m);
            e.on_switch_out_timer(&cfg, &mut m);
            assert!(has(&m, "poll") && !has(&m, "minimize_game"));
            if respawn {
                e.on_snapshot(&snap(100, false, "live", "live"), &cfg, &mut m);
            }
            m.held = false;
            e.on_switch_out_timer(&cfg, &mut m);
            assert_eq!(has(&m, "activate_window"), !respawn);
        }
    }

    #[test]
    fn manual_switch_returns_only_on_next_buy_phase() {
        let (mut e, mut m, cfg) = (Engine::default(), mock(), window_cfg());
        let buy = snap(100, false, "freezetime", "live");
        let live = snap(100, false, "live", "live");
        e.on_snapshot(&buy, &cfg, &mut m);
        m.away = true;
        e.on_snapshot(&buy, &cfg, &mut m);
        e.on_snapshot(&live, &cfg, &mut m);
        assert!(m.log.is_empty());
        e.on_snapshot(&buy, &cfg, &mut m);
        e.on_snapshot(&buy, &cfg, &mut m);
        assert_eq!(m.log, ["restore_game_now"]);
    }

    #[test]
    fn manual_returns_pause_selected_browser_only_once_per_return() {
        for at_buy in [true, false] {
            let (mut e, mut m, mut cfg) = (Engine::default(), mock(), window_cfg());
            cfg.window.as_mut().unwrap().path = "msedge.exe".into();
            cfg.action = Action::Pause;
            m.direct_media = true;
            let live = snap(100, false, "live", "live");
            e.on_snapshot(&live, &cfg, &mut m);
            m.away = true;
            e.on_snapshot(&live, &cfg, &mut m);
            m.away = at_buy;
            let next = snap(100, false, if at_buy { "freezetime" } else { "live" }, "live");
            e.on_snapshot(&next, &cfg, &mut m);
            m.away = false;
            e.on_snapshot(&next, &cfg, &mut m);
            assert_eq!(e.pause_recheck.as_deref(), Some("msedge.exe"));
            m.log.clear();
            e.on_media_check_timer(&cfg, &mut m);
            assert_eq!(m.log, ["direct_pause"]);
            m.log.clear();
            e.on_snapshot(&next, &cfg, &mut m);
            assert!(m.log.is_empty());
        }
    }

    #[test]
    fn pov_mode_reuses_tab_on_same_map_and_switches_url_on_map_change() {
        let mut e = Engine::default();
        let mut m = mock();
        m.catalog = Some(PovCatalog::load_default());
        m.direct_media = true;
        let cfg = Config {
            target_type: TargetType::Pov,
            pov_player: "donk".into(),
            action: Action::Pause,
            delay: 0,
            ..Config::default()
        };

        // Round 1 death on de_mirage -> opens Mirage POV URL
        e.on_snapshot(&snap(0, false, "live", "live"), &cfg, &mut m);
        e.on_switch_out_timer(&cfg, &mut m);
        assert!(has(&m, "open_url https://www.bilibili.com/video/BV1xx411c7mD"));
        assert!(has(&m, "direct_play"));

        // Respawn
        e.on_snapshot(&snap(100, false, "freezetime", "live"), &cfg, &mut m);
        m.log.clear();

        // Round 2 death on same map de_mirage -> reuses browser tab via activate_browser!
        e.on_snapshot(&snap(0, false, "live", "live"), &cfg, &mut m);
        e.on_switch_out_timer(&cfg, &mut m);
        assert!(has(&m, "activate_browser"));
        assert!(!has(&m, "open_url https://www.bilibili.com/video/BV1xx411c7mD"));

        // Respawn & switch map to de_inferno
        e.on_snapshot(&snap(100, false, "freezetime", "live"), &cfg, &mut m);
        m.log.clear();
        let mut inferno_dead = snap(0, false, "live", "live");
        inferno_dead.map_name = "de_inferno".into();
        e.on_snapshot(&inferno_dead, &cfg, &mut m);
        e.on_switch_out_timer(&cfg, &mut m);
        assert!(has(&m, "open_url https://www.bilibili.com/video/BV1yy411c7mE"));
    }

    #[test]
    fn pov_mode_falls_back_to_default_url_when_catalog_misses() {
        let mut e = Engine::default();
        let mut m = mock();
        m.catalog = Some(PovCatalog::default());
        let cfg = Config {
            target_type: TargetType::Pov,
            pov_player: "donk".into(),
            url: "https://space.bilibili.com/372881010".into(),
            delay: 0,
            ..Config::default()
        };
        e.on_snapshot(&snap(0, false, "live", "live"), &cfg, &mut m);
        e.on_switch_out_timer(&cfg, &mut m);
        assert!(has(&m, "open_url https://space.bilibili.com/372881010"));
    }
}
