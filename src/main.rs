//! CSTool: switch away from CS2 to a matching Pro POV or target when you die, and back on respawn.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
pub use cstool::{config, engine, gsi, log, pov, web};

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod input_release;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod win;

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "CSTool Windows 托盘程序需在 Windows 上编译运行（可用 GitHub Actions 的 windows-latest 自动构建 .exe）。\n\
         在 macOS/Linux 上可运行以下命令预览 Web 控制台或跑单元测试：\n\
           cargo run --example console_preview\n\
           cargo test"
    );
}

#[cfg(windows)]
use config::{Config, WindowSel};
#[cfg(windows)]
use engine::{Engine, Platform, Snapshot};
#[cfg(windows)]
use input_release::Releaser;
#[cfg(windows)]
use pov::PovCatalog;
#[cfg(windows)]
use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::collections::VecDeque;
#[cfg(windows)]
use std::sync::atomic::{AtomicPtr, Ordering};
#[cfg(windows)]
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use web::SharedState;
#[cfg(windows)]
use windows::core::{w, PCWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::*;
#[cfg(windows)]
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows::Win32::System::Threading::CreateMutexW;
#[cfg(windows)]
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_BAR_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
#[cfg(windows)]
use windows::Win32::UI::Shell::*;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::*;

#[cfg(windows)]
pub const APP_NAME: &str = "CSTool POV";
#[cfg(windows)]
const CLASS_NAME: PCWSTR = w!("CSToolMain");
#[cfg(windows)]
const WM_APP_GSI: u32 = WM_APP + 1;
#[cfg(windows)]
const WM_APP_TRAY: u32 = WM_APP + 2;
#[cfg(windows)]
const WM_APP_SHOW: u32 = WM_APP + 3;
#[cfg(windows)]
const WM_APP_UPDATE: u32 = WM_APP + 4;
#[cfg(windows)]
const WM_APP_WEB_CFG: u32 = WM_APP + 5;
#[cfg(windows)]
const NIN_BALLOONUSERCLICK_: u32 = 0x405;
#[cfg(windows)]
const TIMER_SWITCH_OUT: usize = 1;
#[cfg(windows)]
const TIMER_RETURN: usize = 2;
#[cfg(windows)]
const TIMER_RESTORE: usize = 3;
#[cfg(windows)]
const TIMER_SWITCH_OUT_DONE: usize = 4;
#[cfg(windows)]
const TIMER_LOG_AUDIO: usize = 5;
#[cfg(windows)]
const TIMER_MEDIA_CHECK: usize = 6;
#[cfg(windows)]
const MENU_ENABLE: usize = 1;
#[cfg(windows)]
const MENU_SETTINGS: usize = 2;
#[cfg(windows)]
const MENU_EXIT: usize = 3;
#[cfg(windows)]
const MENU_CHECK_UPDATES: usize = 4;
#[cfg(windows)]
const MENU_DOWNLOAD: usize = 5;
#[cfg(windows)]
const MENU_WEB_CONSOLE: usize = 6;

#[cfg(windows)]
type Step = Box<dyn FnOnce(&mut Engine, &Config, &mut dyn Platform)>;

#[cfg(windows)]
pub struct App {
    pub hwnd: HWND,
    pub hinstance: HINSTANCE,
    pub cfg: RefCell<Config>,
    pub engine: RefCell<Engine>,
    deferred: RefCell<VecDeque<Step>>,
    pub releaser: RefCell<Releaser>,
    pub port: Option<u16>,
    pub ui: ui::UiState,
    pub shared: Arc<Mutex<SharedState>>,
    pub update: RefCell<Option<String>>,
    update_notice_shown: Cell<bool>,
    taskbar_created: u32,
}

#[cfg(windows)]
static APP: AtomicPtr<App> = AtomicPtr::new(std::ptr::null_mut());

#[cfg(windows)]
pub fn app() -> &'static App {
    unsafe { &*APP.load(Ordering::Relaxed) }
}

#[cfg(windows)]
pub fn sync_shared_from_cfg() {
    let a = app();
    let snapshot = a.cfg.borrow().clone();
    if let Ok(mut guard) = a.shared.lock() {
        guard.cfg = snapshot;
    }
}

#[cfg(windows)]
struct Plat {
    hwnd: HWND,
    release_input: bool,
}

#[cfg(windows)]
impl Platform for Plat {
    fn schedule_switch_out(&mut self, ms: u32) {
        log::write(&format!("death detected, switch-out in {ms} ms"));
        unsafe { SetTimer(self.hwnd, TIMER_SWITCH_OUT, ms, None) };
    }
    fn poll_release(&mut self) {
        unsafe { SetTimer(self.hwnd, TIMER_SWITCH_OUT, 50, None) };
    }
    fn input_held(&self) -> bool {
        self.release_input && Releaser::held().next().is_some()
    }
    fn start_return_timer(&mut self, ms: u32) {
        log::write(&format!("return conditions met, returning in {ms} ms"));
        unsafe { SetTimer(self.hwnd, TIMER_RETURN, ms, None) };
    }
    fn stop_return_timer(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_RETURN);
        }
    }
    fn schedule_restore_game(&mut self) {
        log::write("returning to the game");
        unsafe { SetTimer(self.hwnd, TIMER_RESTORE, 100, None) };
    }
    fn restore_game_now(&mut self) {
        if win::find_cs2_window().is_some() {
            self.prepare_input_switch();
            win::restore_cs2();
        }
    }
    fn minimize_game(&mut self) {
        log::write("minimizing the game");
        win::minimize_cs2();
    }
    fn prepare_input_switch(&mut self) -> bool {
        if !self.release_input {
            return true;
        }
        let result = app()
            .releaser
            .try_borrow_mut()
            .map_err(|_| "releaser already in use".to_string())
            .and_then(|mut releaser| releaser.release());
        if let Err(error) = result {
            log::write(&format!("held input release failed: {error}"));
            return false;
        }
        true
    }
    fn resolve_window(&mut self, sel: &WindowSel, rebind: bool) -> Result<Option<WindowSel>, ()> {
        Ok(win::resolve_window(sel, rebind))
    }
    fn activate_window(&mut self, window: &WindowSel) -> bool {
        let activated = win::activate_window(window);
        log::write(&format!(
            "activate target window: {activated}; foreground is now {}",
            win::foreground_exe()
        ));
        activated
    }
    fn close_window(&mut self, window: &WindowSel) {
        win::close_window(window);
    }
    fn send_media_key(&mut self) {
        log::write(&format!(
            "pressing the play/pause key; foreground is {}",
            win::foreground_exe()
        ));
        win::send_media_key();
    }
    fn media_command(&mut self, play: bool, exe: Option<&str>) -> bool {
        let (handled, sessions) = media::command(play, exe);
        log::write(&format!(
            "direct media play={play} for {exe:?}: handled={handled} :: {sessions}"
        ));
        handled
    }
    fn game_in_front(&self) -> bool {
        win::foreground_exe() == "cs2.exe"
    }
    fn schedule_media_check(&mut self, ms: u32) {
        unsafe { SetTimer(self.hwnd, TIMER_MEDIA_CHECK, ms, None) };
    }
    fn is_audio_playing(&mut self, app_exe: Option<&str>) -> bool {
        let playing = audio::is_audio_playing(app_exe);
        if log::enabled() {
            log::write(&format!(
                "audio check for {app_exe:?}: playing={playing} :: {}",
                audio::describe_sessions()
            ));
        }
        playing
    }
    fn browser_exe(&self, url: &str) -> Option<String> {
        win::browser_exe(url)
    }
    fn open_url(&mut self, url: &str) -> bool {
        win::shell_open(url)
    }
    fn launch_app(&mut self, path: &str) -> bool {
        std::path::Path::new(path).is_file() && win::shell_open(path)
    }
    fn app_exe_name(&mut self, path: &str) -> String {
        win::app_exe_name(path)
    }
    fn activate_browser(&mut self, exe: &str) -> bool {
        win::activate_browser(exe)
    }
    fn minimize_browser(&mut self, app_exe: Option<&str>) {
        win::minimize_browser(app_exe);
    }
    fn kill_browsers(&mut self) {
        win::kill_browsers();
    }
    fn kill_app(&mut self, exe: &str) {
        win::kill_app(exe);
    }
    fn notify_failure(&mut self, message: &str) {
        balloon(self.hwnd, message, true);
    }
    fn resolve_pov_url(&mut self, map_name: &str, cfg: &Config) -> Option<String> {
        let guard = app().shared.lock().ok()?;
        guard
            .catalog
            .resolve_entry(map_name, cfg)
            .map(|entry| entry.url)
    }
}

#[cfg(windows)]
fn run_with<P: Platform>(
    engine: &RefCell<Engine>,
    deferred: &RefCell<VecDeque<Step>>,
    cfg: &RefCell<Config>,
    mut make_plat: impl FnMut(&Config) -> P,
    step: impl FnOnce(&mut Engine, &Config, &mut dyn Platform) + 'static,
) {
    let Ok(mut guard) = engine.try_borrow_mut() else {
        deferred.borrow_mut().push_back(Box::new(step));
        return;
    };
    let current = cfg.borrow().clone();
    let mut platform = make_plat(&current);
    step(&mut guard, &current, &mut platform);
    while let Some(next) = deferred.borrow_mut().pop_front() {
        let current = cfg.borrow().clone();
        let mut platform = make_plat(&current);
        next(&mut guard, &current, &mut platform);
    }
}

#[cfg(windows)]
pub fn with_engine(step: impl FnOnce(&mut Engine, &Config, &mut dyn Platform) + 'static) {
    let a = app();
    run_with(
        &a.engine,
        &a.deferred,
        &a.cfg,
        |cfg| Plat {
            hwnd: a.hwnd,
            release_input: cfg.release_input,
        },
        step,
    );
}

#[cfg(windows)]
fn copy_text(target: &mut [u16], text: &str) {
    let source: Vec<u16> = text.encode_utf16().take(target.len() - 1).collect();
    target[..source.len()].copy_from_slice(&source);
    target[source.len()] = 0;
}

#[cfg(windows)]
fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

#[cfg(windows)]
pub fn load_icon(size: i32) -> HICON {
    let handle = unsafe {
        LoadImageW(
            app().hinstance,
            PCWSTR(1 as _),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR | LR_SHARED,
        )
    };
    HICON(handle.map(|h| h.0).unwrap_or(std::ptr::null_mut()))
}

#[cfg(windows)]
pub fn update_tray(add: bool) {
    let a = app();
    let enabled = a.cfg.borrow().enabled;
    let mut data = tray_data(a.hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_APP_TRAY;
    data.hIcon = load_icon(unsafe { GetSystemMetrics(SM_CXSMICON) });
    let state = if enabled { "已启用" } else { "已停用" };
    copy_text(&mut data.szTip, &format!("{APP_NAME}（{state}）"));
    unsafe {
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &data);
    }
}

#[cfg(windows)]
fn balloon(hwnd: HWND, message: &str, warning: bool) {
    app().update_notice_shown.set(!warning);
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
    copy_text(&mut data.szInfoTitle, APP_NAME);
    copy_text(&mut data.szInfo, message);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

#[cfg(windows)]
pub fn set_enabled(enabled: bool) {
    {
        let mut cfg = app().cfg.borrow_mut();
        cfg.enabled = enabled;
        cfg.save();
    }
    sync_shared_from_cfg();
    with_engine(|engine, cfg, platform| engine.on_config_changed(cfg, platform));
    update_tray(false);
    ui::sync_enabled();
}

#[cfg(windows)]
pub fn open_download() {
    win::shell_open(update::RELEASES_URL);
}

#[cfg(windows)]
pub fn open_web_console() {
    let port = app().port.unwrap_or_else(|| app().cfg.borrow().port);
    win::shell_open(&format!("http://127.0.0.1:{port}/"));
}

#[cfg(windows)]
fn start_update_check(hwnd: HWND) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        if let Some(tag) = update::newer_release() {
            let pointer = Box::into_raw(Box::new(tag));
            unsafe {
                if PostMessageW(
                    HWND(target as *mut _),
                    WM_APP_UPDATE,
                    WPARAM(0),
                    LPARAM(pointer as isize),
                )
                .is_err()
                {
                    drop(Box::from_raw(pointer));
                }
            }
        }
    });
}

#[cfg(windows)]
fn tray_menu(hwnd: HWND) {
    let (enabled, check_updates) = {
        let cfg = app().cfg.borrow();
        (cfg.enabled, cfg.check_updates)
    };
    let update = app().update.borrow().clone();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let checked = if enabled { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING | checked, MENU_ENABLE, w!("启用切屏助手"));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_WEB_CONSOLE,
            w!("打开 Web 控制台 (POV)…"),
        );
        let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("原生设置…"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        if let Some(tag) = &update {
            let text = win::wide(&format!("下载新版本 {tag}…"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_DOWNLOAD, PCWSTR(text.as_ptr()));
        }
        let checking = if check_updates {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let _ = AppendMenuW(
            menu,
            MF_STRING | checking,
            MENU_CHECK_UPDATES,
            w!("启动时检查更新"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("退出"));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        match command.0 as usize {
            MENU_ENABLE => {
                let enabled = app().cfg.borrow().enabled;
                set_enabled(!enabled);
            }
            MENU_WEB_CONSOLE => open_web_console(),
            MENU_SETTINGS => ui::show(),
            MENU_DOWNLOAD => open_download(),
            MENU_CHECK_UPDATES => {
                {
                    let mut cfg = app().cfg.borrow_mut();
                    cfg.check_updates = !cfg.check_updates;
                    cfg.save();
                }
                sync_shared_from_cfg();
            }
            MENU_EXIT => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if APP.load(Ordering::Relaxed).is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    match message {
        WM_APP_GSI => {
            let snapshot = Box::from_raw(lparam.0 as *mut Snapshot);
            with_engine(move |engine, cfg, platform| engine.on_snapshot(&snapshot, cfg, platform));
        }
        WM_APP_WEB_CFG => {
            let new_cfg = Box::from_raw(lparam.0 as *mut Config);
            *app().cfg.borrow_mut() = *new_cfg;
            with_engine(|engine, cfg, platform| engine.on_config_changed(cfg, platform));
            update_tray(false);
            ui::sync_from_config();
        }
        WM_TIMER => {
            let _ = KillTimer(hwnd, wparam.0);
            match wparam.0 {
                TIMER_SWITCH_OUT => {
                    with_engine(|engine, cfg, platform| engine.on_switch_out_timer(cfg, platform));
                    if log::enabled() {
                        SetTimer(hwnd, TIMER_SWITCH_OUT_DONE, 1500, None);
                    }
                }
                TIMER_MEDIA_CHECK => {
                    with_engine(|engine, cfg, platform| engine.on_media_check_timer(cfg, platform))
                }
                TIMER_RETURN => {
                    with_engine(|engine, cfg, platform| engine.on_return_timer(cfg, platform))
                }
                TIMER_RESTORE => {
                    with_engine(|engine, _, platform| engine.on_restore_timer(platform));
                    if log::enabled() {
                        log::write(&format!(
                            "game restored; foreground is now {}",
                            win::foreground_exe()
                        ));
                        SetTimer(hwnd, TIMER_LOG_AUDIO, 1500, None);
                    }
                }
                TIMER_SWITCH_OUT_DONE | TIMER_LOG_AUDIO if log::enabled() => {
                    let (_, media) = media::command(false, Some("no-such-program.exe"));
                    log::write(&format!("media sessions: {media}"));
                    log::write(&format!(
                        "1.5 s later: foreground is {} :: {}",
                        win::foreground_exe(),
                        audio::describe_sessions()
                    ));
                }
                _ => {}
            }
        }
        WM_APP_UPDATE => {
            let tag = Box::from_raw(lparam.0 as *mut String);
            balloon(
                hwnd,
                &format!("发现新版本 {tag}，点击这里前往下载。"),
                false,
            );
            *app().update.borrow_mut() = Some(*tag);
            ui::sync_update();
        }
        WM_APP_TRAY => match lparam.0 as u32 {
            NIN_BALLOONUSERCLICK_ if app().update_notice_shown.get() => open_download(),
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_web_console(),
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        WM_APP_SHOW => open_web_console(),
        WM_DESTROY => {
            if let Ok(mut releaser) = app().releaser.try_borrow_mut() {
                releaser.close();
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            PostQuitMessage(0);
        }
        other if other != 0 && other == app().taskbar_created => update_tray(true),
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(windows)]
fn main() {
    unsafe {
        let _mutex = CreateMutexW(None, true, w!("CSTool.SingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(existing) = FindWindowW(CLASS_NAME, PCWSTR::null()) {
                let _ = PostMessageW(existing, WM_APP_SHOW, WPARAM(0), LPARAM(0));
            }
            return;
        }

        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&controls);

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let mut cfg = Config::load();
        let no_game = gsi::cfg_status(&cfg.cs2_path, cfg.port) == gsi::CfgStatus::NoGame;
        if no_game || !gsi::has_cs2_binary(&cfg.cs2_path) {
            if let Some(found) = win::steam_path().and_then(|steam| gsi::find_cs2(&steam)) {
                if no_game || gsi::has_cs2_binary(&found) {
                    cfg.cs2_path = found;
                    cfg.save();
                }
            }
        }

        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            w!("CSTool"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let bound = gsi::bind(cfg.port);
        let port = bound.as_ref().map(|(_, port)| *port);
        if let Some(port) = port {
            if !matches!(
                gsi::cfg_status(&cfg.cs2_path, port),
                gsi::CfgStatus::Ready | gsi::CfgStatus::NoGame
            ) {
                gsi::write_cfg(&cfg.cs2_path, port);
            }
        }

        let catalog = PovCatalog::load_default();
        let mut shared_state = SharedState::new(cfg.clone(), catalog);
        let target_hwnd = hwnd.0 as isize;
        shared_state.on_config_updated = Some(Box::new(move |updated: &Config| {
            let pointer = Box::into_raw(Box::new(updated.clone()));
            if PostMessageW(
                HWND(target_hwnd as *mut _),
                WM_APP_WEB_CFG,
                WPARAM(0),
                LPARAM(pointer as isize),
            )
            .is_err()
            {
                drop(Box::from_raw(pointer));
            }
        }));
        let shared = Arc::new(Mutex::new(shared_state));

        let state = Box::new(App {
            hwnd,
            hinstance,
            cfg: RefCell::new(cfg),
            engine: RefCell::new(Engine::default()),
            deferred: RefCell::new(VecDeque::new()),
            releaser: RefCell::new(Releaser::default()),
            port,
            ui: ui::UiState::default(),
            shared: Arc::clone(&shared),
            update: RefCell::new(None),
            update_notice_shown: Cell::new(false),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        });
        APP.store(Box::into_raw(state), Ordering::Relaxed);
        if log::enabled() {
            log::write(&format!(
                "CSTool {} diagnostic session started; GSI port: {port:?}",
                env!("CARGO_PKG_VERSION")
            ));
        }

        if let Some((listener, _)) = bound {
            let target = hwnd.0 as isize;
            std::thread::spawn(move || {
                gsi::serve_with_web(listener, shared, |snapshot| {
                    let pointer = Box::into_raw(Box::new(snapshot));
                    if PostMessageW(
                        HWND(target as *mut _),
                        WM_APP_GSI,
                        WPARAM(0),
                        LPARAM(pointer as isize),
                    )
                    .is_err()
                    {
                        drop(Box::from_raw(pointer));
                    }
                })
            });
        }

        update_tray(true);
        if app().cfg.borrow().check_updates {
            start_update_check(hwnd);
        }
        if !std::env::args().any(|argument| argument == "--tray") {
            open_web_console();
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, HWND::default(), 0, 0).0 > 0 {
            let settings = app().ui.hwnd.get();
            if !settings.0.is_null() && IsDialogMessageW(settings, &message).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
