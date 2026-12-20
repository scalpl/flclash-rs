//! FlClash v0.9.6 `plugins/rust_api/rust/src/tray` (last changed in
//! e64db21b), reused as source: `windows.rs` is upstream's, and the types
//! below are `api/tray.rs` without the Flutter bridge. See UPSTREAM.md.
use std::sync::{mpsc, Mutex, PoisonError};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{hide, open_menu, show};
#[cfg(windows)]
pub(crate) use windows::os_build;

pub mod menu;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayItemKind {
    Action,
    Checkbox,
    Submenu,
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayItem {
    pub id: u32,
    pub kind: TrayItemKind,
    pub label: String,
    pub detail: Option<String>,
    pub enabled: bool,
    pub checked: bool,
    pub items: Vec<TrayItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayImage {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayContent {
    pub id: String,
    pub image: TrayImage,
    pub tool_tip: String,
    pub title: String,
    pub menu: Vec<TrayItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraySignalKind {
    IconActivated,
    MenuRequested,
    ItemSelected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraySignal {
    pub kind: TraySignalKind,
    pub item_id: u32,
}

// FlClash RS adaptation: upstream's StreamSink to Dart becomes a channel.
static SINK: Mutex<Option<mpsc::Sender<TraySignal>>> = Mutex::new(None);

pub fn listen(sink: mpsc::Sender<TraySignal>) {
    *SINK.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
}

#[cfg_attr(not(windows), allow(dead_code))]
fn emit(kind: TraySignalKind, item_id: u32) {
    if let Some(sink) = SINK.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        let _ = sink.send(TraySignal { kind, item_id });
    }
}

#[cfg(not(windows))]
pub fn show(_content: TrayContent) -> Result<Option<String>, String> {
    Err("tray unavailable on this platform".into())
}
#[cfg(not(windows))]
pub fn hide() {}
#[cfg(not(windows))]
pub fn open_menu() -> bool {
    false
}
