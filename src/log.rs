//! An optional diagnostic log, written only when started with `--log`, at %LOCALAPPDATA%\\CSTool\\debug.log.
//! It records switching steps only, never keystrokes or window contents.

use std::io::Write;

const MAX_SIZE: u64 = 512 * 1024;

/// True if the program was started with `--log`.
pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::args().any(|argument| argument == "--log"))
}

#[cfg(windows)]
fn timestamp_prefix() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let now = unsafe { GetLocalTime() };
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        now.wHour, now.wMinute, now.wSecond, now.wMilliseconds
    )
}

#[cfg(not(windows))]
fn timestamp_prefix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{ms}")
}

pub fn write(message: &str) {
    if !enabled() {
        return;
    }
    let path = crate::config::Config::path().with_file_name("debug.log");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let fresh = std::fs::metadata(&path)
        .map(|meta| meta.len() > MAX_SIZE)
        .unwrap_or(false);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(!fresh)
        .write(true)
        .truncate(fresh)
        .open(&path);
    if let Ok(mut file) = file {
        let ts = timestamp_prefix();
        let _ = writeln!(file, "{ts} {message}");
    }
}
