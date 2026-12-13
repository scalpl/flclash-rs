//! FlClash v0.9.4 `plugins/rust_api/rust/src/launch` (last changed in
//! 7f50d30), reused as source: `entries.rs` and `windows.rs` are upstream's
//! (the latter with the windows-sys 0.61 path); this file keeps
//! `launch/mod.rs`'s autostart and URL scheme entry points for Windows. The
//! HKLM helper stays unused. `app_links::register` decides which schemes to
//! take, so an installed FlClash keeps its own.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod entries;
#[cfg(windows)]
#[allow(dead_code)]
mod windows;

#[cfg(windows)]
use windows as platform;

#[cfg(not(windows))]
mod platform {
    pub fn autostart_enabled(_id: &str, _executable: &str) -> bool {
        false
    }

    pub fn set_autostart(_id: &str, _display_name: &str, _executable: &str, _enabled: bool) -> bool {
        false
    }
}

pub fn autostart_enabled(id: &str, executable: &str) -> bool {
    platform::autostart_enabled(id, executable)
}

pub fn set_autostart(id: &str, display_name: &str, executable: &str, enabled: bool) -> bool {
    platform::set_autostart(id, display_name, executable, enabled)
}

#[cfg(windows)]
pub fn register_url_scheme(scheme: &str, executable: &str) -> bool {
    platform::register_url_scheme(scheme, executable)
}

// ---- FlClash RS adaptation (not upstream) ----

/// The Run value name; the installed FlClash keeps `FlClash`.
pub const ID: &str = "FlClashRS";
pub const DISPLAY_NAME: &str = "FlClash RS";
