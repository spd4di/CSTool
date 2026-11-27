pub mod config;
pub mod engine;
pub mod gsi;
pub mod log;
pub mod pov;
pub mod web;

pub const BROWSER_EXES: [&str; 10] = [
    "msedge.exe",
    "chrome.exe",
    "firefox.exe",
    "360se.exe",
    "iexplore.exe",
    "sogouexplorer.exe",
    "browser.exe",
    "yandex.exe",
    "opera.exe",
    "brave.exe",
];

pub fn is_browser_exe(exe: &str) -> bool {
    BROWSER_EXES.contains(&exe.to_ascii_lowercase().as_str())
}
