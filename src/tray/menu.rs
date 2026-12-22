//! FlClash v0.9.6 `lib/common/tray.dart` AppTray for Windows: the menu,
//! the status icon and the tooltip, and `lib/common/keyboard.dart`
//! ShortcutLabels for the shortcut column.
use super::{TrayContent, TrayImage, TrayItem, TrayItemKind};
use crate::hotkeys::{Action as HotAction, Binding, Modifier};
use std::path::{Path, PathBuf};

/// constant.dart appName.
const APP_NAME: &str = "FlClash";

/// What the menu shows (TrayState).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub is_start: bool,
    /// tray.dart: a suspended run shows the stopped icon.
    pub suspended: bool,
    /// The saved TUN setting, which the menu item checks.
    pub tun: bool,
    /// tray.dart (8817fa5): the icon follows the running TUN.
    pub tun_active: bool,
    pub system_proxy: bool,
    pub mode: String,
    pub auto_launch: bool,
    pub hotkeys: Vec<Binding>,
    /// The interface language, so switching it rebuilds the menu.
    pub locale: &'static str,
}

/// What a picked item asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Show,
    ToggleRunning,
    Mode(&'static str),
    Tun,
    SystemProxy,
    AutoLaunch,
    CopyEnv,
    Exit,
}

const SHOW: u32 = 1;
const TOGGLE: u32 = 2;
const RULE: u32 = 3;
const GLOBAL: u32 = 4;
const DIRECT: u32 = 5;
const TUN: u32 = 6;
const PROXY: u32 = 7;
const AUTO_LAUNCH: u32 = 8;
const COPY_ENV: u32 = 9;
const EXIT: u32 = 10;

pub fn pick(id: u32) -> Option<Pick> {
    Some(match id {
        SHOW => Pick::Show,
        TOGGLE => Pick::ToggleRunning,
        RULE => Pick::Mode("rule"),
        GLOBAL => Pick::Mode("global"),
        DIRECT => Pick::Mode("direct"),
        TUN => Pick::Tun,
        PROXY => Pick::SystemProxy,
        AUTO_LAUNCH => Pick::AutoLaunch,
        COPY_ENV => Pick::CopyEnv,
        EXIT => Pick::Exit,
        _ => return None,
    })
}

/// assets/images/tray/windows/status_{1..4}.ico, written beside the data
/// so LoadImageW can read them from a path, as upstream's runner does.
const ICONS: [&[u8]; 4] = [
    include_bytes!("../../ui/tray/status_1.ico"),
    include_bytes!("../../ui/tray/status_2.ico"),
    include_bytes!("../../ui/tray/status_3.ico"),
    include_bytes!("../../ui/tray/status_4.ico"),
];

pub fn install_icons(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = dir.join("tray");
    std::fs::create_dir_all(&dir)?;
    for (index, bytes) in ICONS.iter().enumerate() {
        let path = dir.join(format!("status_{}.ico", index + 1));
        if std::fs::read(&path).ok().as_deref() != Some(*bytes) {
            std::fs::write(&path, bytes)?;
        }
    }
    Ok(dir)
}

/// getTrayIcon on Windows (never a template, safe mode not built here).
pub fn icon_status(state: &State) -> u8 {
    match (state.is_start && !state.suspended, state.tun_active) {
        (false, _) => 1,
        (true, false) => 2,
        (true, true) => 3,
    }
}

pub fn content(state: &State, icons: &Path) -> TrayContent {
    TrayContent {
        id: APP_NAME.into(),
        image: TrayImage {
            path: icons.join(format!("status_{}.ico", icon_status(state))).to_string_lossy().into_owned(),
        },
        tool_tip: APP_NAME.into(),
        title: String::new(),
        menu: build(state),
    }
}

fn item(id: u32, kind: TrayItemKind, label: &str, detail: Option<String>, checked: bool) -> TrayItem {
    TrayItem { id, kind, label: crate::i18n::t(label).into_owned(), detail, enabled: true, checked, items: Vec::new() }
}

fn separator() -> TrayItem {
    item(0, TrayItemKind::Separator, "", None, false)
}

/// _buildMenu without the macOS-only rows.
pub fn build(state: &State) -> Vec<TrayItem> {
    let shortcut = |action| shortcut(&state.hotkeys, action);
    let check = TrayItemKind::Checkbox;
    let mut menu = vec![
        item(SHOW, TrayItemKind::Action, "显示", shortcut(HotAction::View), false),
        item(TOGGLE, check, if state.is_start { "暂停" } else { "启动" }, shortcut(HotAction::Start), false),
        separator(),
    ];
    for (id, mode, label, action) in [
        (RULE, "rule", "规则", HotAction::RuleMode),
        (GLOBAL, "global", "全局", HotAction::GlobalMode),
        (DIRECT, "direct", "直连", HotAction::DirectMode),
    ] {
        menu.push(item(id, check, label, shortcut(action), state.mode == mode));
    }
    menu.push(separator());
    if state.is_start {
        menu.push(item(TUN, check, "虚拟网卡", shortcut(HotAction::Tun), state.tun));
        menu.push(item(PROXY, check, "系统代理", shortcut(HotAction::Proxy), state.system_proxy));
        menu.push(separator());
    }
    menu.push(item(AUTO_LAUNCH, check, "自启动", None, state.auto_launch));
    menu.push(item(COPY_ENV, TrayItemKind::Action, "复制环境变量", shortcut(HotAction::CopyEnv), false));
    menu.push(separator());
    menu.push(item(EXIT, TrayItemKind::Action, "退出", shortcut(HotAction::Exit), false));
    menu
}

fn shortcut(bindings: &[Binding], action: HotAction) -> Option<String> {
    bindings.iter().find(|b| b.action == action && b.valid()).map(shortcut_text)
}

/// ShortcutLabels.text on Windows: modifiers in their fixed order, then the
/// key, joined by `+`.
pub fn shortcut_text(binding: &Binding) -> String {
    let mut parts: Vec<String> = [Modifier::Fn, Modifier::CapsLock, Modifier::Control, Modifier::Alt, Modifier::Shift, Modifier::Meta]
        .into_iter()
        .filter(|m| binding.modifiers.contains(m))
        .map(|m| m.label().to_owned())
        .collect();
    parts.push(key_label(binding.key));
    parts.join("+")
}

/// ShortcutLabels.key, Windows names.
fn key_label(usage: u32) -> String {
    let named = match usage {
        0x0007_0028 | 0x0007_0058 => "Enter",
        0x0007_0029 => "Esc",
        0x0007_002a => "Backspace",
        0x0007_004c => "Del",
        0x0007_0049 => "Ins",
        0x0007_002b => "Tab",
        0x0007_002c => "Space",
        0x0007_0039 => "Caps Lock",
        0x0007_004a => "Home",
        0x0007_004d => "End",
        0x0007_004b => "PgUp",
        0x0007_004e => "PgDn",
        0x0007_0046 => "PrtSc",
        0x0007_0047 => "ScrLk",
        0x0007_0048 => "Pause",
        0x0007_0053 => "NumLk",
        0x0007_0065 => "Menu",
        0x0007_0052 => "↑",
        0x0007_0051 => "↓",
        0x0007_0050 => "←",
        0x0007_004f => "→",
        0x0007_002d => "-",
        0x0007_002e => "=",
        0x0007_002f => "[",
        0x0007_0030 => "]",
        0x0007_0031 => "\\",
        0x0007_0033 => ";",
        0x0007_0034 => "'",
        0x0007_0035 => "`",
        0x0007_0036 => ",",
        0x0007_0037 => ".",
        0x0007_0038 => "/",
        0x0007_0054 => "Num /",
        0x0007_0055 => "Num *",
        0x0007_0056 => "Num -",
        0x0007_0057 => "Num +",
        0x0007_0063 => "Num .",
        0x0007_0067 => "Num =",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    match usage {
        0x0007_0004..=0x0007_001d => char::from(b'A' + (usage - 0x0007_0004) as u8).to_string(),
        0x0007_001e..=0x0007_0026 => (usage - 0x0007_001d).to_string(),
        0x0007_0027 => "0".into(),
        0x0007_003a..=0x0007_0045 => format!("F{}", usage - 0x0007_0039),
        0x0007_0068..=0x0007_0073 => format!("F{}", usage - 0x0007_005b),
        0x0007_0059..=0x0007_0061 => format!("Num {}", usage - 0x0007_0058),
        0x0007_0062 => "Num 0".into(),
        _ => crate::hotkeys::physical::name(usage),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn labels(menu: &[TrayItem]) -> Vec<&str> {
        menu.iter().map(|i| if i.kind == TrayItemKind::Separator { "-" } else { i.label.as_str() }).collect()
    }

    #[test]
    fn the_windows_menu_follows_upstream_order_and_state() {
        let stopped = State { mode: "rule".into(), ..Default::default() };
        let menu = build(&stopped);
        assert_eq!(labels(&menu), ["显示", "启动", "-", "规则", "全局", "直连", "-", "自启动", "复制环境变量", "-", "退出"]);
        assert!(menu[3].checked && !menu[4].checked);
        assert_eq!(icon_status(&stopped), 1);
        let running = State { is_start: true, tun: true, system_proxy: true, mode: "global".into(), auto_launch: true, ..Default::default() };
        let menu = build(&running);
        assert_eq!(labels(&menu), ["显示", "暂停", "-", "规则", "全局", "直连", "-", "虚拟网卡", "系统代理", "-", "自启动", "复制环境变量", "-", "退出"]);
        assert!(menu[4].checked && menu[7].checked && menu[8].checked && menu[10].checked);
        // tray.dart (8817fa5): the check is the saved setting, the icon the running TUN.
        assert_eq!(icon_status(&running), 2);
        assert_eq!(icon_status(&State { tun_active: true, ..running.clone() }), 3);
        assert_eq!(icon_status(&State { is_start: true, ..Default::default() }), 2);
        for item in menu.iter().filter(|i| i.kind != TrayItemKind::Separator) {
            assert!(pick(item.id).is_some(), "{}", item.label);
        }
    }

    #[test]
    fn shortcuts_read_as_upstream_labels() {
        let binding = Binding { action: HotAction::View, key: 0x0007_0016, modifiers: BTreeSet::from([Modifier::Shift, Modifier::Control, Modifier::Alt]) };
        assert_eq!(shortcut_text(&binding), "Ctrl+Alt+Shift+S");
        assert_eq!(key_label(0x0007_003b), "F2");
        assert_eq!(key_label(0x0007_001e), "1");
        assert_eq!(key_label(0x0007_0050), "←");
        let menu = build(&State { hotkeys: vec![binding], ..Default::default() });
        assert_eq!(menu[0].detail.as_deref(), Some("Ctrl+Alt+Shift+S"));
        assert_eq!(menu[1].detail, None);
    }

    #[test]
    fn icons_are_written_once_beside_the_data() {
        let dir = std::env::temp_dir().join(format!("flclash-tray-{}", std::process::id()));
        let icons = install_icons(&dir).unwrap();
        let content = content(&State::default(), &icons);
        assert!(content.image.path.ends_with("status_1.ico"));
        assert_eq!(std::fs::read(&content.image.path).unwrap(), ICONS[0]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Puts the real icon in the notification area for a moment; run with
/// FLCLASH_TRAY_TEST=1 so ordinary runs leave the taskbar alone.
#[cfg(all(test, windows))]
#[test]
fn the_icon_loads_and_shows_in_the_notification_area() {
    if std::env::var_os("FLCLASH_TRAY_TEST").is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("flclash-tray-live-{}", std::process::id()));
    let icons = install_icons(&dir).unwrap();
    for state in [State::default(), State { is_start: true, tun: true, tun_active: true, ..Default::default() }] {
        assert_eq!(super::show(content(&state, &icons)), Ok(None), "status {}", icon_status(&state));
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    super::hide();
    let _ = std::fs::remove_dir_all(dir);
}
