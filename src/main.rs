#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod capture_overview;
mod core_capabilities;
mod developer;
mod startup_error;
mod external_editor;
mod app_update;
mod installed;
mod update_ui;
mod i18n;
mod app_icon;
mod theme_color;
mod theme_sketch;
mod banners;
mod bootstrap;
mod config_script;
mod configuration;
mod config_references;
mod config_proxy_references;
mod config_dependencies;
#[cfg(test)]
mod configuration_tests;
mod configuration_ui;
mod credentials;
mod custom_import;
mod custom_profiles;
mod dashboard;
mod dashboard_cards;
mod dashboard_list;
mod dashboard_ui;
mod delay;
mod concord_core;
mod concord_host;
mod concord_ipc;
mod event_core;
mod field_list;
mod filters;
mod circle_flags;
mod exit_flag;
mod spring;
mod usage_bars;
mod key_focus;
mod loading;
mod flag_assets;
mod flags;
mod connection_detail;
mod connection_filter;
mod connection_log;
mod connection_owner;
mod history;
mod ports;
mod helper_client;
mod hosts_ui;
mod http_prefs;
mod hotkeys;
mod log_ui;
mod logs;
mod memory_trend;
mod motion;
mod form_rows;
mod mitm;
mod mitm_ui;
mod mitm_detail_ui;
mod module_reader;
mod mitm_hosts_ui;
mod app_links;
mod disclaimer;
mod launch_policy;
mod link_import;
mod resources;
mod source_restrict;
mod network;
mod network_error;
mod network_watch;
mod on_demand;
mod on_demand_ui;
mod appearance;
mod backdrop;
mod group_icons;
mod icon_picker;
mod icon_sets;
mod mitm_find_ui;
mod platform;
mod preview;
mod profile_ops;
mod proxies;
mod proxy_dialers;
mod proxy_form;
mod provider_form;
mod group_form;
mod rule_form;
mod override_form;
mod proxy_link;
mod proxy_schema;
mod tailscale;
mod usage;
mod usage_ui;
mod fonts;
mod launch;
mod system_proxy;
mod tray;
mod request_ui;
mod connections_ui;
mod dns_section;
mod dns_ui;
mod http_ui;
mod request_view;
mod requests;
mod ip_quality;
mod probes;
mod routed_probe;
mod service_probe;
mod rule_sets;
mod resource_downloads;
mod selection;
mod store;
mod subscriptions;
mod tools;
mod webdav;
mod ui_models;
mod worker;

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use worker::Command;
pub use flclash_ui::*;

fn rebuild_proxy_view(window: &AppWindow) {
    if window.get_page() != 1 && !window.get_proxy_picker_open() {
        return;
    }
    layout_proxy_rows(window, window.get_proxy_groups().iter().collect());
}
fn layout_proxy_rows(window: &AppWindow, groups: Vec<GroupRow>) {
    let width = window.get_proxy_width().max(1.0);
    let density = window.get_proxy_density();
    let size = window.get_proxy_card();
    let style = window.get_proxy_layout();
    let cols = proxies::columns(width, density.as_str());
    let nodes: Vec<_> = window.get_nodes().iter().collect();
    window.set_node_columns(cols as i32);
    window.set_proxy_node_extent(proxies::extent(size.as_str()));
    window.set_proxy_tab_height(
        nodes.len().div_ceil(cols).max(1) as f32 * proxies::extent(size.as_str()),
    );
    let (groups, height) = proxies::position_groups(
        groups,
        width,
        style.as_str(),
        density.as_str(),
        size.as_str(),
    );
    window.set_proxy_group_columns(proxies::group_columns(width, style.as_str()) as i32);
    window.set_proxy_list_height(height);
    let selected = window.get_selected_group();
    window.set_selected_group_index(
        groups.iter().position(|g| g.name == selected).unwrap_or(0) as i32
    );
    window.set_selected_selectable(
        groups
            .iter()
            .find(|g| g.name == selected)
            .is_some_and(|g| g.selectable),
    );
    let target = if style == "标签页" {
        nodes
            .iter()
            .position(|n| n.selected)
            .map(|i| (i / cols) as f32 * proxies::extent(size.as_str()))
    } else {
        groups.iter().find(|g| g.name == selected).and_then(|g| {
            g.nodes.iter().position(|n| n.selected).map(|i| {
                g.top
                    + 68.0
                    + (i / g.columns.max(1) as usize) as f32 * proxies::extent(size.as_str())
            })
        })
    };
    window.set_proxy_target_y(target.unwrap_or(-1.0));
    let current = window.get_proxy_groups();
    let updated = ui_models::sync(&current, groups);
    if updated != current {
        window.set_proxy_groups(updated);
    }
}

fn apply_proxy_groups(window: &AppWindow, groups: Vec<proxies::Group>) {
    let current = window.get_proxy_groups();
    let rows = groups
        .into_iter()
        .map(|g| {
            let previous = current.iter().find(|row| row.name == g.name);
            let folding = motion::enabled() && !g.expanded && previous.as_ref().is_some_and(|row| row.expanded);
            let nodes = if folding { previous.as_ref().unwrap().nodes.clone() } else { ui_models::sync(
                &previous
                    .as_ref()
                    .map(|row| row.nodes.clone())
                    .unwrap_or_default(),
                g.nodes,
            ) };
            GroupRow {
                name: g.name.into(),
                kind: g.kind.into(),
                now: g.now.into(),
                initial: g.initial.into(),
                icon: g.icon.into(),
                count: g.count,
                expanded: g.expanded,
                selectable: g.selectable,
                nodes,
                ..previous.unwrap_or_default()
            }
        })
        .collect();
    layout_proxy_rows(window, rows);
}

/// ExternalEdit: pages hand drafts to another program; its saves come back
/// as the global's key / text on the UI thread.
fn install_external_editor(window: &AppWindow, data: &std::path::Path) {
    external_editor::clear(data);
    let weak = window.as_weak();
    external_editor::install(move |key, text| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak.upgrade() {
                let edit = w.global::<ExternalEdit>();
                edit.set_key(key.into());
                edit.set_text(text.into());
                edit.set_revision(edit.get_revision().wrapping_add(1));
            }
        });
    });
    let edit = window.global::<ExternalEdit>();
    let weak = window.as_weak();
    let data = data.to_path_buf();
    edit.on_open(move |key, extension, text| {
        let Some(w) = weak.upgrade() else { return };
        let editor = w.global::<ExternalEdit>().get_editor();
        let opened = external_editor::start(&data, &key, &extension, &text)
            .and_then(|path| external_editor::launch(&editor, &path));
        if let Err(error) = opened {
            banners::show(&format!("{error:#}"), banners::Level::Error);
        }
    });
    edit.on_stop(|key| external_editor::stop(&key));
}
fn send(tx: &mpsc::SyncSender<Command>, command: Command, window: &slint::Weak<AppWindow>) {
    if let Err(error) = tx.try_send(command) {
        if window.upgrade().is_some() {
            banners::show(&format!("操作队列忙，请稍后重试：{error}"), banners::Level::Error);
        }
    }
}
/// user_agents.dart's InputDialog validator over the listed agents.
pub(crate) fn install_ua_check(window: &AppWindow) {
    let ua_weak = window.as_weak();
    window.on_ua_check(move |value, old| {
        let Some(window) = ua_weak.upgrade() else { return SharedString::new() };
        let requests = http_prefs::Requests {
            user_agents: window.get_ua_entries().iter().map(|e| e.to_string()).collect(),
            ..Default::default()
        };
        match requests.checked(&value, (!old.is_empty()).then_some(old.as_str())) {
            Ok(_) => SharedString::new(),
            Err(error) => error.to_string().into(),
        }
    });
}

/// ConfigTextItem's validator: the field's own edit on a scratch copy.
pub(crate) fn install_general_input_check(window: &AppWindow) {
    // WebDAVForm's validators: the first field at fault.
    window.on_dav_check(|uri, user, password| webdav::Dav::issue(&uri, &user, &password).map(|i| i.1).unwrap_or_default().into());
    window.on_resource_default(|id| id.strip_prefix("geo:").and_then(resources::geo).map_or("", |g| g.url).into());
    window.on_general_input_check(|key, value| match network::Network::default().edit(&key, &value) {
        _ if key == "geo-interval" => resources::interval_issue(&value).unwrap_or_default().into(),
        _ if key.starts_with("geo-url:") => resources::geo_url_issue(&value).unwrap_or_default().into(),
        _ if key == "dav-file" => webdav::Dav::file_name_issue(&value).unwrap_or_default().into(),
        // tailscale.dart _ServerOrName: empty keeps the default.
        _ if key == "tailscale-hostname" => {
            let text = value.trim();
            if text.is_empty() || tailscale::valid_host(text) { SharedString::new() } else { "请输入域名或 IP 地址".into() }
        }
        _ if key == "tailscale-control-url" => {
            let text = value.trim();
            if text.is_empty() || tailscale::valid_control_url(text) { SharedString::new() } else { "控制服务器必须为URL".into() }
        }
        _ if key == "tailscale-auth-key" => SharedString::new(),
        _ if key == "tailscale-inbound-tcp" || key == "tailscale-inbound-udp" => {
            tailscale::inbound_issue(key.ends_with("udp"), &value).unwrap_or_default().into()
        }
        _ if key == "controller-secret" => {
            if value.trim().chars().count() > network::PASSWORD_MAX {
                format!("外部控制器密钥最多 {} 个字符", network::PASSWORD_MAX).into()
            } else {
                SharedString::new()
            }
        }
        Ok(_) => SharedString::new(),
        Err(error) => error.to_string().into(),
    });
}

/// _PortFormState._issues: the first field at fault and its message.
pub(crate) fn install_port_check(window: &AppWindow) {
    let weak = window.as_weak();
    window.on_port_check(move |m, h, s, r, t| {
        let controller = weak.upgrade().and_then(|w| u16::try_from(w.get_port_controller()).ok()).filter(|p| *p > 0);
        ports::issue(&[m.as_str(), h.as_str(), s.as_str(), r.as_str(), t.as_str()], controller).map(|i| i.1).unwrap_or_default().into()
    });
    let weak = window.as_weak();
    window.on_port_check_index(move |m, h, s, r, t| {
        let controller = weak.upgrade().and_then(|w| u16::try_from(w.get_port_controller()).ok()).filter(|p| *p > 0);
        ports::issue(&[m.as_str(), h.as_str(), s.as_str(), r.as_str(), t.as_str()], controller).map_or(-1, |i| i.0 as i32)
    });
}

/// tailscale.dart: the settings page from the saved settings and the core's status.
fn set_tailnet(window: &AppWindow, settings: &tailscale::Tailscale, view: &worker::Tailnet) {
    window.set_tailnet_enable(settings.enable);
    window.set_tailnet_hostname(settings.hostname.as_str().into());
    window.set_tailnet_default_hostname(tailscale::device_hostname().into());
    window.set_tailnet_control_url(settings.control_url.as_str().into());
    window.set_tailnet_auth_key(settings.auth_key.as_str().into());
    window.set_tailnet_auth_set(!settings.auth_key.is_empty());
    window.set_tailnet_inbound_tcp(tailscale::join_ports(&settings.inbound.tcp).into());
    window.set_tailnet_inbound_udp(tailscale::join_ports(&settings.inbound.udp).into());
    window.set_tailnet_ephemeral(settings.ephemeral);
    window.set_tailnet_accept_routes(settings.accept_routes);
    window.set_tailnet_exit_lan(settings.exit_node_allow_lan_access);
    window.set_tailnet_saved_exit(settings.exit_node.as_str().into());
    window.set_tailnet_phase(view.phase.id().into());
    window.set_tailnet_phase_label(view.phase.label().into());
    window.set_tailnet_concord(view.concord);
    window.set_tailnet_signing_in(view.signing_in);
    window.set_tailnet_error(view.error.as_str().into());
    let status = view.status.clone().unwrap_or_default();
    // _runningNode.retiresKey: the key is set and the node is not ephemeral.
    window.set_tailnet_auth_retires(!settings.auth_key.is_empty() && !settings.ephemeral);
    window.set_tailnet_login_url(status.login_url.as_str().into());
    window.set_tailnet_login_error(status.login_error.as_str().into());
    if view.error.is_empty() && !status.error.is_empty() {
        window.set_tailnet_error(status.error.as_str().into());
    }
    window.set_tailnet_name(status.name.as_str().into());
    window.set_tailnet_own_name(status.own_display_name().into());
    // _Summary: each address, copied on a tap upstream, labelled by family.
    let addrs: Vec<ItemRow> = status
        .own_addrs
        .iter()
        .map(|a| ItemRow { id: a.into(), title: a.into(), detail: if a.contains(':') { "IPv6" } else { "IPv4" }.into(), tail: SharedString::new() })
        .collect();
    if window.get_tailnet_own_addrs().iter().ne(addrs.iter().cloned()) {
        window.set_tailnet_own_addrs(model(addrs));
    }
    window.set_tailnet_online(status.online as i32);
    window.set_tailnet_peers(status.peers as i32);
    // tailscale_status.dart: what the status view shows once connected.
    window.set_tailnet_watch_failed(!view.error.is_empty());
    window.set_tailnet_stopped(status.state == "stopped");
    let (received, sent) = status.traffic();
    window.set_tailnet_received(api::bytes(received).into());
    window.set_tailnet_sent(api::bytes(sent).into());
    let exits = status.exit_choices(&settings.exit_node);
    let options: Vec<ItemRow> =
        exits.options.iter().map(|(id, label)| ItemRow { id: id.into(), title: label.into(), detail: SharedString::new(), tail: SharedString::new() }).collect();
    if window.get_tailnet_exit_options().iter().ne(options.iter().cloned()) {
        window.set_tailnet_exit_options(model(options));
    }
    window.set_tailnet_exit_current(exits.current.as_deref().unwrap_or("?").into());
    window.set_tailnet_exit_label(exits.current_label.as_str().into());
    window.set_tailnet_exit_mismatch(exits.mismatch);
    window.set_tailnet_exit_none(exits.none);
    window.set_tailnet_exit_busy(view.exit_pending.is_some() || exits.none && exits.current.as_deref() == Some(""));
    window.set_tailnet_exit_pending(
        view.exit_pending.as_deref().map(|name| if name.is_empty() { "不使用" } else { name }).unwrap_or_default().into(),
    );
    window.set_tailnet_exit_id(status.exit_node.as_str().into());
    // MeshStatus.exitPeer: the peer whose id is the exit node.
    let exit_peer = status.peer_list.iter().find(|p| !status.exit_node.is_empty() && p.id == status.exit_node).map(|p| status.name_of(p)).unwrap_or("");
    window.set_tailnet_exit_peer(exit_peer.into());
    let (online, offline) = status.devices();
    let device = |peer: &&tailscale::Peer| ItemRow {
        id: peer.id.as_str().into(),
        title: status.name_of(peer).into(),
        detail: peer.addrs.first().map(String::as_str).unwrap_or_default().into(),
        tail: status.badge(peer).map(|(text, _)| text).unwrap_or_default().into(),
    };
    for (rows, current, set) in [
        (online.iter().map(device).collect::<Vec<_>>(), window.get_tailnet_online_devices(), AppWindow::set_tailnet_online_devices as fn(&AppWindow, ModelRc<ItemRow>)),
        (offline.iter().map(device).collect(), window.get_tailnet_offline_devices(), AppWindow::set_tailnet_offline_devices),
    ] {
        if current.iter().ne(rows.iter().cloned()) {
            set(window, model(rows));
        }
    }
    // _PeerSheet: the open device, looked up again on each status.
    let peer = view.peer.as_ref().and_then(|id| status.peer_list.iter().find(|p| p.id == *id));
    window.set_tailnet_peer_gone(view.peer.is_some() && peer.is_none());
    window.set_tailnet_peer_name(peer.map(|p| status.name_of(p)).unwrap_or_default().into());
    let rows: Vec<ItemRow> = peer
        .map(|p| status.details(p))
        .unwrap_or_default()
        .into_iter()
        .map(|(title, value, copy)| ItemRow { id: if copy { "copy" } else { "" }.into(), title: title.into(), detail: value.into(), tail: SharedString::new() })
        .collect();
    if window.get_tailnet_peer_rows().iter().ne(rows.iter().cloned()) {
        window.set_tailnet_peer_rows(model(rows));
    }
    let address = peer.filter(|p| p.online).and_then(|p| p.addrs.first()).cloned().unwrap_or_default();
    let ping = view.ping.as_ref().filter(|(a, _)| *a == address);
    window.set_tailnet_peer_ping_address(address.as_str().into());
    window.set_tailnet_peer_pinging(ping.is_some_and(|(_, label)| label.is_none()));
    window.set_tailnet_peer_ping_label(ping.and_then(|(_, label)| label.as_deref()).unwrap_or_default().into());
    let (profile, proxy) = view.profile.clone().unwrap_or_default();
    let proxy = proxy.unwrap_or_default();
    window.set_tailnet_proxy_missing(!proxy.is_empty() && !view.targets.iter().any(|(_, name, _)| *name == proxy));
    window.set_tailnet_profile(profile.into());
    window.set_tailnet_proxy(proxy.into());
    let rows: Vec<ItemRow> = view
        .targets
        .iter()
        .map(|(section, name, kind)| ItemRow { id: name.into(), title: name.into(), detail: kind.into(), tail: section.into() })
        .collect();
    if window.get_tailnet_targets().iter().ne(rows.iter().cloned()) {
        window.set_tailnet_targets(model(rows));
    }
}

pub(crate) fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}
/// The tray's last menu state and what its start / stop item needs.
#[derive(Default)]
struct TrayShared {
    icons: Option<std::path::PathBuf>,
    state: Option<tray::menu::State>,
    owned_core: bool,
    retry_after: Option<std::time::Instant>,
    last_error: Option<String>,
}

impl TrayShared {
    // Only cache an accepted menu. The native tray handles Explorer restarts
    // itself; retries here cover icon installation and initial show errors.
    fn refresh(
        &mut self,
        state: tray::menu::State,
        dir: &std::path::Path,
        now: std::time::Instant,
        show: impl FnOnce(tray::TrayContent) -> Result<Option<String>, String>,
    ) -> Option<String> {
        if self.state.as_ref() == Some(&state) || self.retry_after.is_some_and(|until| now < until) {
            return None;
        }
        let result = (|| {
            let icons = match &self.icons {
                Some(path) => path,
                None => self.icons.insert(tray::menu::install_icons(dir).map_err(|e| format!("安装托盘图标失败：{e}"))?),
            };
            show(tray::menu::content(&state, icons))
        })();
        let error = match result {
            Ok(warning) => {
                self.state = Some(state);
                self.retry_after = None;
                warning.map(|detail| format!("托盘图标缺失：{detail}"))
            }
            Err(detail) => {
                self.icons = None;
                self.retry_after = Some(now + std::time::Duration::from_secs(5));
                Some(format!("托盘操作失败：{detail}"))
            }
        };
        if self.last_error == error {
            return None;
        }
        self.last_error = error.clone();
        error
    }
}

#[cfg(test)]
#[test]
fn tray_retries_failed_installs_and_shows_without_spamming_or_caching_failures() {
    let fixture = crate::profile_ops::tests::Fixture::new();
    let dir = &fixture.0.dir;
    let mut tray = TrayShared::default();
    let state = tray::menu::State { locale: "zh-CN", ..Default::default() };
    let start = std::time::Instant::now();
    let at = |seconds| start + std::time::Duration::from_secs(seconds);
    let blocked = dir.join("file");
    std::fs::write(&blocked, b"not a directory").unwrap();
    assert!(tray.refresh(state.clone(), &blocked, start, |_| unreachable!()).is_some());
    assert!(tray.state.is_none());
    let fail = |_| Err("missing icon".into());
    assert!(tray.refresh(state.clone(), dir, at(1), |_| unreachable!()).is_none());
    assert!(tray.refresh(state.clone(), dir, at(5), fail).unwrap().contains("missing icon"));
    assert!(tray.refresh(state.clone(), dir, at(10), fail).is_none());
    assert!(tray.state.is_none());
    assert!(tray.refresh(state.clone(), dir, at(15), |_| Ok(None)).is_none());
    assert_eq!(tray.state.as_ref(), Some(&state));
    assert!(tray.refresh(state.clone(), dir, at(16), |_| unreachable!()).is_none());
    let started = tray::menu::State { is_start: true, ..state.clone() };
    assert!(tray.refresh(started.clone(), dir, at(17), fail).is_some());
    assert_eq!(tray.state.as_ref(), Some(&state));
    assert!(tray.refresh(started.clone(), dir, at(22), |_| Ok(Some("image".into()))).is_some());
    assert_eq!(tray.state, Some(started));
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        if !std::env::args().any(|arg| arg.starts_with("--") && arg != "--background") {
            let detail = startup_error::detail(error.as_ref());
            if startup_error::show(&detail).is_err() {
                platform::show_error(&detail);
            }
        }
        std::process::exit(1);
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "--render-language-preview") {
        return preview::render_language(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-backup-preview") {
        return preview::render_backup(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-mitm-modules-preview") {
        return preview::render_mitm_modules(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args
        .get(1)
        .is_some_and(|a| a == "--render-mitm-export-preview")
    {
        return preview::render_mitm_exports(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args
        .get(1)
        .is_some_and(|a| a == "--render-configuration-preview")
    {
        return preview::render_configuration(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-usage-preview") {
        return preview::render_usage(std::path::Path::new(args.get(2).ok_or("missing output directory")?));
    }
    if args.get(1).is_some_and(|a| a == "--render-tailscale-preview") {
        return preview::render_tailscale(std::path::Path::new(args.get(2).ok_or("missing output directory")?));
    }
    if args.get(1).is_some_and(|a| a == "--render-general-preview") {
        return preview::render_general(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-navigation-preview") {
        return preview::render_navigation(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-focus-preview") {
        return preview::render_focus(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-sheets-preview") {
        return preview::render_sheets(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-banners-preview") {
        return preview::render_banners(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-cards-preview") {
        return preview::render_cards(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-dashboard-preview") {
        return preview::render_dashboard(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-theme-preview") {
        return preview::render_theme(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-connections-scroll-preview") {
        return preview::render_connections_scroll(std::path::Path::new(args.get(2).map_or(std::ffi::OsStr::new("previews"), |s| s.as_os_str())));
    }
    if args.get(1).is_some_and(|a| a == "--render-connections-preview") {
        return preview::render_connections(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args.get(1).is_some_and(|a| a == "--render-request-preview") {
        return preview::render_requests(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args
        .get(1)
        .is_some_and(|a| a == "--render-proxy-regression")
    {
        return preview::render_proxy_regression(std::path::Path::new(
            args.get(2).ok_or("missing output directory")?,
        ));
    }
    if args
        .get(1)
        .is_some_and(|arg| arg == "--render-layout-preview")
    {
        return preview::render_layout(
            std::path::Path::new(args.get(2).ok_or("missing output directory")?),
            std::path::Path::new(args.get(3).ok_or("missing source YAML")?),
        );
    }
    if args.get(1).is_some_and(|arg| arg == "--render-preview") {
        let dir = args
            .get(2)
            .ok_or("--render-preview requires an output directory")?;
        return preview::render(std::path::Path::new(dir));
    }
    // inno_setup.iss ClearStaleProxy: nothing else of the program starts.
    if args.get(1).is_some_and(|arg| arg == "--clear-stale-proxy") {
        system_proxy::clear_stale();
        return Ok(());
    }
    let store = store::Store::new()?;
    let mut settings = store.settings()?;
    http_prefs::install(&settings.requests);
    bootstrap::repair_reserved_ports(&store, &mut settings)?;
    if let Err(error) = platform::restore_legacy_proxy(&store.dir) {
        eprintln!("恢复旧版系统代理记录失败：{error:#}");
    }
    // One-time move of in-profile rule-providers to the shared sets.
    rule_sets::migrate(&store, &mut settings)?;
    // v0.9.4 schema 24: each profile runs its script and added rules together.
    configuration::migrate_extend_modes(&store, &settings.config_resources)?;
    // v0.9.4 v25: MATCH placeholders in the global rules become custom exits.
    if configuration::migrate_global_exits(&mut settings.config_resources) {
        store.save_settings(&settings)?;
    }
    if args.get(1).is_some_and(|arg| arg == "--initialize") {
        println!(
            "{}",
            serde_json::to_string_pretty(&bootstrap::initialize(&store, &mut settings)?)?
        );
        return Ok(());
    }
    if args.get(1).is_some_and(|arg| arg == "--verify-core") {
        println!(
            "{}",
            serde_json::to_string_pretty(&bootstrap::verify(&store, &settings)?)?
        );
        return Ok(());
    }
    let verify_session = args.iter().any(|arg| arg == "--verify-session");
    // A link this launch carries goes to whichever instance owns the folder.
    let links = app_links::launch_links(args.iter().skip(1).cloned());
    if !verify_session && !links.is_empty() {
        app_links::forward(&store.dir, &links)?;
    }
    let links_dir = store.dir.clone();
    let instance = if verify_session {
        platform::Instance::acquire_for_check(&store.dir)?
    } else {
        platform::Instance::acquire(&store.dir)?
    };
    let Some(instance) = instance else {
        if verify_session {
            return Err("已有客户端在运行，请先退出后执行后台自检".into());
        }
        return Ok(());
    };
    let smoke = args.iter().any(|arg| arg == "--smoke-test");
    let background = verify_session
        || args.iter().any(|arg| arg == "--background")
        || (!smoke && settings.silent_launch);
    let saw_connection = Rc::new(Cell::new(false));
    let saw_events = Rc::new(Cell::new(false));
    let expect_events = settings.event_core;
    let window = AppWindow::new()?;
    let mut shown_locale = apply_locale(&window, settings.locale.as_deref());
    i18n::install(&window);
    update_ui::install(&window);
    window.set_update_replaceable(app_update::replaceable());
    install_external_editor(&window, &store.dir);
    // developer.dart 清除数据: confirmed in the page, done once the worker
    // and any core it owns have stopped, then the program stays closed.
    let data_dir = store.dir.clone();
    let clear_data = std::rc::Rc::new(std::cell::Cell::new(false));
    {
        let clear_data = clear_data.clone();
        window.on_clear_data(move || {
            clear_data.set(true);
            let _ = slint::quit_event_loop();
        });
    }
    let _mitm_find_controller = mitm_find_ui::Controller::install(&window);
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    flags::install(&window);
    disclaimer::install(&window);
    mitm_hosts_ui::install(&window);
    hosts_ui::install(&window);
    group_icons::install(&window, store.dir.clone());
    group_icons::arm_window(group_icons::shared(&store.dir));
    let icon_picker = icon_picker::install(&window);
    let mut icon_sets_seen: Option<(u64, Vec<String>)> = None;
    if !settings.active_profile.is_empty() {
        window.set_busy(true);
    }
    let weak = window.as_weak();
    window.on_proxy_metrics_changed(move || {
        if let Some(window) = weak.upgrade() {
            rebuild_proxy_view(&window);
        }
    });
    window.set_endpoint(settings.endpoint.clone().into());
    window.set_secret(settings.secret.clone().into());
    window.set_core_path(settings.core_path.clone().into());
    window.set_dark(settings.dark);
    window.set_close_to_tray(settings.close_to_tray);
    window.set_local_ip(platform::local_ip().into());
    window.set_override_text(tools::overrides(&store)?.into());
    if !verify_session && !smoke && !disclaimer::accepted(&settings) {
        apply_appearance(&window, &settings.appearance);
        if !disclaimer::request(&window)? {
            return Ok(());
        }
        settings.accepted_disclaimer = disclaimer::VERSION;
        store.save_settings(&settings)?;
    }
    if !verify_session && !smoke {
        std::thread::spawn(app_links::register);
    }
    let (command_tx, command_rx) = mpsc::sync_channel(32);
    let (snapshot_tx, snapshot_rx) = mpsc::sync_channel(4);
    let hotkey_tx = command_tx.clone();
    let hotkey_weak = window.as_weak();
    let hotkey_controller = hotkeys::ui::install(
        &window,
        settings.hotkeys.clone(),
        !verify_session && !smoke,
        move |action, binding| {
            let command = if let Some(binding) = binding {
                Command::Tool(
                    "hotkey-save".into(),
                    vec![serde_json::to_string(&binding).expect("binding serialization")],
                )
            } else {
                Command::Tool("hotkey-remove".into(), vec![action.id().to_string()])
            };
            send(&hotkey_tx, command, &hotkey_weak);
        },
    );
    let tx = command_tx.clone();
    let weak = window.as_weak();
    let log_controller = log_ui::install(
        &window,
        command_tx.clone(),
        settings.dashboard_view.widths.get("logs").cloned().unwrap_or_default(),
    );
    window.set_request_table_style(settings.request_view.table());
    let request_controller = request_ui::install(
        &window,
        settings.request_view.clone(),
        move |effect| match effect {
            request_ui::Effect::Navigate(page) => send(&tx, Command::Navigate(page), &weak),
            request_ui::Effect::Save(prefs) => {
                if let Ok(json) = serde_json::to_string(&prefs) {
                    send(
                        &tx,
                        Command::Tool("request-preferences".into(), vec![json]),
                        &weak,
                    );
                }
            }
            request_ui::Effect::Copy(text) => {
                banners::copy(&text, banners::Level::Info);
            }
            request_ui::Effect::Close(id) => send(&tx, Command::Close(id), &weak),
            request_ui::Effect::CloseAll => send(&tx, Command::Action("close-all".into()), &weak),
        },
    );

    let tx = command_tx.clone();
    let weak = window.as_weak();
    let dashboard_controller =
        dashboard_ui::install(&window, settings.dashboard_view.clone(), move |prefs| {
            if let Ok(json) = serde_json::to_string(&prefs) {
                send(
                    &tx,
                    Command::Tool("dashboard-preferences".into(), vec![json]),
                    &weak,
                );
            }
        });
    let visible = Rc::new(Cell::new(!background));
    let quit = Arc::new(AtomicBool::new(false));
    let worker_quit = quit.clone();
    let tray_dir = store.dir.clone();
    configuration_ui::install_rule_search(&window);
    // connectivity_manager.dart: each settled network change wakes the
    // worker, with the default uplink for application.dart's report.
    let network_tx = command_tx.clone();
    network_watch::listen(move |state| {
        let _ = network_tx.try_send(Command::Tool("on-demand-network".into(), state.uplink.into_iter().collect()));
    });
    on_demand_ui::install(&window);
    let cards_tx = command_tx.clone();
    let cards_weak = window.as_weak();
    dashboard_cards::install(&window, move |action, args| send(&cards_tx, Command::Tool(action.into(), args), &cards_weak));
    let list_tx = command_tx.clone();
    let list_weak = window.as_weak();
    banners::install(&window);
    window.global::<Sheets>().on_animated(|| true);
    motion::install(&window, true);
    loading::install(&window);
    key_focus::install(&window);
    dashboard_list::apply_slots(&window, &settings.dashboard_view.slots);
    dashboard_list::install(&window, &settings.dashboard_view.cards, move |cards| {
        send(&list_tx, Command::Tool("dashboard-cards".into(), cards), &list_weak)
    });
    let join = std::thread::Builder::new()
        .name("mihomo-controller".into())
        .spawn(move || worker::run(store, settings, command_rx, snapshot_tx, worker_quit))?;
    // bootstrap.dart autoCheckUpdate: once at startup, when the switch is on.
    if !smoke {
        let _ = command_tx.try_send(Command::Tool("update-check".into(), vec!["auto".into()]));
    }
    // v0.9.6 tray (rust_api tray/windows.rs + common/tray.dart): the menu
    // is rebuilt from each snapshot; signals come back on the tray thread
    // and are taken here on the UI thread.
    let tray_shared = Rc::new(std::cell::RefCell::new(TrayShared::default()));
    let tray_timer = slint::Timer::default();
    if !smoke {
        let (signal_tx, signal_rx) = std::sync::mpsc::channel();
        tray::listen(signal_tx);
        let weak = window.as_weak();
        let tx = command_tx.clone();
        let visible = visible.clone();
        let shared = tray_shared.clone();
        tray_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(50), move || {
            while let Ok(signal) = signal_rx.try_recv() {
                let open = || {
                    if let Some(window) = weak.upgrade() {
                        visible.set(true);
                        window.window().set_minimized(false);
                        let _ = window.show();
                        backdrop::sync(&window);
                        send(&tx, Command::Visible(true), &weak);
                    }
                };
                match signal.kind {
                    tray::TraySignalKind::IconActivated => open(),
                    tray::TraySignalKind::MenuRequested => {
                        tray::open_menu();
                    }
                    tray::TraySignalKind::ItemSelected => {
                        let shared = shared.borrow();
                        match tray::menu::pick(signal.item_id) {
                            Some(tray::menu::Pick::Show) => open(),
                            // commonAction.toggleRunning: this client's core
                            // stops; an external one is only disconnected.
                            Some(tray::menu::Pick::ToggleRunning) => {
                                let action = if shared.owned_core {
                                    "stop"
                                } else if shared.state.as_ref().is_some_and(|s| s.is_start) {
                                    "disconnect"
                                } else {
                                    "start"
                                };
                                send(&tx, Command::Action(action.into()), &weak);
                            }
                            Some(tray::menu::Pick::Mode(mode)) => send(&tx, Command::Mode(mode.into()), &weak),
                            Some(tray::menu::Pick::Tun) => send(&tx, Command::Action("tun".into()), &weak),
                            Some(tray::menu::Pick::SystemProxy) => send(&tx, Command::Action("system-proxy".into()), &weak),
                            Some(tray::menu::Pick::AutoLaunch) => {
                                let enabled = shared.state.as_ref().is_some_and(|s| s.auto_launch);
                                send(&tx, Command::Tool("auto-launch".into(), vec![(!enabled).to_string()]), &weak);
                            }
                            Some(tray::menu::Pick::CopyEnv) => send(&tx, Command::Action("hotkey-copy-env".into()), &weak),
                            Some(tray::menu::Pick::Exit) => {
                                let _ = slint::quit_event_loop();
                            }
                            None => {}
                        }
                    }
                }
            }
        });
    }
    let weak = window.as_weak();
    let tx = command_tx.clone();
    let tray_close = tray_shared.clone();
    let visible_close = visible.clone();
    let hotkey_close = hotkey_controller.clone();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            if window.get_hotkey_recording() {
                hotkey_close.borrow_mut().close(&window);
            }
            if window.get_close_to_tray() && !smoke {
                if tray_close.borrow().state.is_none() {
                    // Keep the taskbar entry reachable if the tray never started.
                    window.window().set_minimized(true);
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                visible_close.set(false);
                send(&tx, Command::Visible(false), &weak);
            } else {
                let _ = slint::quit_event_loop();
            }
        }
        slint::CloseRequestResponse::HideWindow
    });
    if background {
        send(&command_tx, Command::Visible(false), &window.as_weak());
    }

    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_connect_core(move |endpoint, secret, core_path, dark| {
        send(
            &tx,
            Command::Connect(store::Settings {
                endpoint: endpoint.into(),
                secret: secret.into(),
                core_path: core_path.into(),
                dark,
                ..Default::default()
            }),
            &weak,
        );
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    // requests.dart: the connections segment's filters, selection and rows.
    let connections = Rc::new(std::cell::RefCell::new(connections_ui::Controller::new()));
    connections.borrow_mut().restore(&request_controller.borrow().filters_of("connections"));
    window.set_request_segment_kept(request_controller.borrow().state.prefs.segment.as_str().into());
    {
        let tx = command_tx.clone();
        let weak = window.as_weak();
        let c = connections.clone();
        let requests = request_controller.clone();
        window.on_conn_event(move |kind, a, b| {
            let Some(w) = weak.upgrade() else { return };
            let sink = |effect| match effect {
                connections_ui::Effect::Copy(text) => {
                    banners::copy(&text, banners::Level::Info);
                }
                connections_ui::Effect::Close(id) => send(&tx, Command::Close(id), &weak),
            };
            if kind == "overview-sort" {
                capture_overview::rank_by_traffic(a == "traffic");
                if let Ok(c) = c.try_borrow() {
                    capture_overview::render(&w, &|host| c.host_picked(host));
                }
                return;
            }
            if let Ok(mut c) = c.try_borrow_mut() {
                if kind == "open" {
                    // The dashboard's feeds open on the status their count is of.
                    c.open_on(connection_filter::Status::from_key(&a).unwrap_or_default());
                    c.event(&w, "select", &b, "", &sink);
                } else {
                    c.event(&w, &kind, &a, &b, &sink);
                }
                // requests_memory.dart rememberFilters.
                if let Some((previous, next)) = c.take_change() {
                    if let Ok(mut r) = requests.try_borrow_mut() {
                        r.remember("connections", &previous, &next);
                    }
                }
                if kind == "overview-host" {
                    capture_overview::render(&w, &|host| c.host_picked(host));
                }
            }
        });
    }
    // dns_queries.dart: the DNS segment's filters, selection and rows.
    let dns_segment = Rc::new(std::cell::RefCell::new(dns_ui::Controller::new()));
    dns_segment.borrow_mut().restore(&request_controller.borrow().filters_of("dns"));
    {
        let tx = command_tx.clone();
        let weak = window.as_weak();
        let d = dns_segment.clone();
        let c = connections.clone();
        let requests = request_controller.clone();
        window.on_dns_event(move |kind, a, b| {
            let Some(w) = weak.upgrade() else { return };
            let open = std::cell::RefCell::new(None);
            let sink = |effect| match effect {
                dns_ui::Effect::Copy(text) => {
                    banners::copy(&text, banners::Level::Info);
                }
                dns_ui::Effect::OpenConnection(id) => *open.borrow_mut() = Some(id),
            };
            if kind == "overview-sort" {
                capture_overview::rank_by_traffic(a == "traffic");
            }
            if let Ok(mut d) = d.try_borrow_mut() {
                d.event(&w, &kind, &a, &b, &sink);
                if let Some((previous, next)) = d.take_change() {
                    if let Ok(mut r) = requests.try_borrow_mut() {
                        r.remember("dns", &previous, &next);
                    }
                }
                if kind.starts_with("overview-") {
                    capture_overview::render(&w, &|host| d.host_picked(host));
                }
            }
            // _openConnection: the connections segment, with it selected.
            if let Some(id) = open.into_inner() {
                w.set_page(3);
                w.invoke_navigate(3);
                if let Ok(mut c) = c.try_borrow_mut() {
                    c.event(&w, "select", &id, "", &|_| {});
                }
                send(&tx, Command::Navigate(3), &weak);
            }
        });
    }
    // http_requests.dart: the HTTP segment's filters and rows; a request opens
    // beside the list or in the MITM detail sheet.
    let http_segment = Rc::new(std::cell::RefCell::new(http_ui::Controller::new()));
    http_segment.borrow_mut().restore(&request_controller.borrow().filters_of("http"));
    {
        let weak = window.as_weak();
        let h = http_segment.clone();
        let requests = request_controller.clone();
        window.on_http_event(move |kind, a, b| {
            let Some(w) = weak.upgrade() else { return };
            if kind == "select" {
                let url = h.borrow().url(&a);
                if let Some(url) = url {
                    w.invoke_mitm_detail_open(a, url.into());
                }
                return;
            }
            if kind == "overview-sort" {
                capture_overview::rank_by_traffic(a == "traffic");
            }
            if let Ok(mut h) = h.try_borrow_mut() {
                h.event(&w, &kind, &a, &b);
                if let Some((previous, next)) = h.take_change() {
                    if let Ok(mut r) = requests.try_borrow_mut() {
                        r.remember("http", &previous, &next);
                    }
                }
                if kind.starts_with("overview-") {
                    capture_overview::render(&w, &|host| h.host_picked(host));
                }
            }
        });
    }
    {
        let requests = request_controller.clone();
        window.on_request_segment(move |segment| {
            if let Ok(mut r) = requests.try_borrow_mut() {
                r.remember_segment(&segment);
            }
        });
    }
    let request_nav = request_controller.clone();
    let log_nav = log_controller.clone();
    let (entry_connections, entry_dns, entry_http) = (connections.clone(), dns_segment.clone(), http_segment.clone());
    let left_page = std::cell::Cell::new(0);
    window.on_navigate(move |page| {
        let mut page = page;
        if let Some(window) = weak.upgrade() {
            // A requests page opened afresh starts from the filters as last
            // left; a dashboard entry then puts its own over them.
            let requests_page = |p: i32| matches!(p, 3 | 15 | 16 | 24);
            if requests_page(page) && !requests_page(left_page.get()) {
                if let Ok(r) = request_nav.try_borrow() {
                    if let Ok(mut c) = entry_connections.try_borrow_mut() {
                        c.restore(&r.filters_of("connections"));
                    }
                    if let Ok(mut d) = entry_dns.try_borrow_mut() {
                        d.restore(&r.filters_of("dns"));
                    }
                    if let Ok(mut h) = entry_http.try_borrow_mut() {
                        h.restore(&r.filters_of("http"));
                    }
                }
            }
            left_page.set(page);
            if window.get_proxy_picker_open() {
                window.invoke_close_proxy_picker();
            }
            // The list style folds the running and recent feeds into one
            // connections list; the table style keeps both.
            if page == 15 && !window.get_request_table_style() {
                page = 3;
            }
            page = request_nav.borrow_mut().navigate(&window, page);
            log_nav.borrow_mut().navigate(&window, page);
            window.set_page(page);
            if page == 1 {
                rebuild_proxy_view(&window);
            }
            window.set_search(if page == 1 {
                window.get_proxy_page_query()
            } else {
                "".into()
            });
            window.set_history_paused(false);
            window.set_history_filter("全部".into());
        }
        send(&tx, Command::Navigate(page), &weak);
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_action(move |action| {
        if action == "clear-recent" || action == "clear-dns" {
            if let Some(window) = weak.upgrade() {
                window.set_history_paused(false);
            }
        }
        if action == "theme" {
            if let Some(window) = weak.upgrade() {
                send(&tx, Command::Theme(window.get_dark()), &weak);
            }
        } else if action == "close-mode" {
            if let Some(window) = weak.upgrade() {
                send(&tx, Command::CloseToTray(window.get_close_to_tray()), &weak);
            }
        } else if action == "clear-error" {
            send(&tx, Command::ClearError, &weak);
        } else {
            send(&tx, Command::Action(action.into()), &weak);
        }
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_set_mode(move |mode| send(&tx, Command::Mode(mode.into()), &weak));
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_group_changed(move |group| send(&tx, Command::Group(group.into()), &weak));
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_proxy_picker_changed(move |open, group, query| {
        if let Some(window) = weak.upgrade() {
            rebuild_proxy_view(&window);
        }
        send(
            &tx,
            Command::ProxyPicker(open, group.into(), query.into()),
            &weak,
        );
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_choose_node(move |name| send(&tx, Command::Choose(name.into()), &weak));
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_test_node(move |group, name| {
        send(
            &tx,
            Command::Tool("node-test".into(), vec![group.into(), name.into()]),
            &weak,
        )
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_import_profile(move |name, source, key| {
        send(&tx, Command::Import(name.into(), source.into(), key.into()), &weak)
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_import_links(move |text| send(&tx, Command::ImportLinks(text.into()), &weak));
    window.on_import_link_issue(|link| link_import::link_issue(&link).into());
    // The native pickers run here; a picture is read off the event loop.
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_add_profile_from(move |source| {
        let picture = source == "qr";
        let chosen = if picture { platform::choose_qr_picture() } else { platform::choose_profile_import() };
        let path = match chosen {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                if let Some(w) = weak.upgrade() {
                    banners::show(&error.to_string(), banners::Level::Error);
                }
                return;
            }
        };
        if !picture {
            send(&tx, Command::Import(String::new(), path, String::new()), &weak);
            return;
        }
        let (tx, weak) = (tx.clone(), weak.clone());
        std::thread::spawn(move || {
            let found = app_links::read_picture(std::path::Path::new(&path));
            let _ = weak.upgrade_in_event_loop(move |w| match found {
                Ok(link) => send(&tx, Command::Import(String::new(), link, String::new()), &w.as_weak()),
                Err(error) => banners::show(&error.to_string(), banners::Level::Error),
            });
        });
    });
    // application.dart _initLink: one question at a time, in the order they came.
    let offers = Rc::new(std::cell::RefCell::new(std::collections::VecDeque::<String>::new()));
    if !verify_session && !smoke {
        offers.borrow_mut().extend(app_links::take(&links_dir));
    }
    let (tx, weak, waiting) = (command_tx.clone(), window.as_weak(), offers.clone());
    window.on_link_answered(move |accepted| {
        let url = waiting.borrow_mut().pop_front();
        let Some(w) = weak.upgrade() else { return };
        if let Some(url) = url.filter(|_| accepted) {
            w.set_page(2);
            w.invoke_navigate(2);
            send(&tx, Command::Import(String::new(), url, String::new()), &weak);
        }
    });
    // NamedUrlForm's batch: its error, then what it would add.
    let weak = window.as_weak();
    window.on_import_links_check(move |text, attempted| {
        let held = weak
            .upgrade()
            .map(|w| w.get_profiles().iter().map(|p| p.source.to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        link_import_check(&text, attempted, &held)
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_profile_action(move |id, action| {
        // custom.dart title menu: renameProfile from the editor, which
        // keeps the profile's other values.
        if let Some(name) = action.strip_prefix("rename:") {
            if let Some(p) = weak.upgrade().and_then(|w| w.get_profiles().iter().find(|p| p.id == id)) {
                send(
                    &tx,
                    Command::SaveProfile(id.into(), name.into(), p.source.into(), false, p.interval.into(), String::new(), None, None),
                    &weak,
                );
            }
            return;
        }
        if action == "extend" {
            send(
                &tx,
                Command::Configuration("open".into(), vec![id.into()]),
                &weak,
            );
            return;
        }
        if let Some(w) = weak.upgrade() {
            let profile = w.get_profiles().iter().find(|p| p.id == id);
            if matches!(action.as_str(), "copy" | "qr" | "export") {
                let Some(profile) = profile else {
                    banners::show("配置不存在", banners::Level::Error);
                    return;
                };
                match action.as_str() {
                    "copy" => {
                        if profile.remote {
                            banners::copy(&profile.source, banners::Level::Success);
                        }
                    }
                    "qr" => {
                        if profile.remote {
                            w.set_profile_document_title(profile.name);
                            match profile_ops::qr_image(&profile.source) {
                                Ok(image) => {
                                    w.set_profile_qr(image);
                                    w.set_profile_qr_error("".into());
                                }
                                Err(error) => {
                                    w.set_profile_qr(slint::Image::default());
                                    w.set_profile_qr_error(error.to_string().into());
                                }
                            }
                            w.invoke_show_profile_qr();
                        }
                    }
                    "export" => match platform::choose_profile_export(&profile.name) {
                        Ok(Some(path)) => send(
                            &tx,
                            Command::Tool("profile-export".into(), vec![id.into(), path]),
                            &weak,
                        ),
                        Ok(None) => {}
                        Err(error) => banners::show(&error.to_string(), banners::Level::Error),
                    },
                    _ => {}
                }
                return;
            }
        }
        send(&tx, Command::Profile(id.into(), action.into()), &weak)
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_close_connection(move |id| send(&tx, Command::Close(id.into()), &weak));
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.global::<ProxyCommands>().on_import_node({
        let tx = command_tx.clone();
        let weak = window.as_weak();
        move |name| {
            send(
                &tx,
                Command::Configuration("node-import".into(), vec![name.into()]),
                &weak,
            )
        }
    });
    window.on_configuration_action({
        let tx = command_tx.clone();
        let weak = window.as_weak();
        move |action, a, b, c, d| {
            // The native picker runs here; the worker only reads the chosen path.
            let a = if action == "script-import-file" || action == "custom-import-file" || action == "rule-set-import-file" || action == "icon-set-import-file" {
                let chosen = if action == "script-import-file" {
                    platform::choose_script_import()
                } else if action == "custom-import-file" {
                    platform::choose_custom_import()
                } else if action == "icon-set-import-file" {
                    platform::choose_icon_set_import()
                } else {
                    platform::choose_rule_set_import()
                };
                match chosen {
                    Ok(Some(path)) => path.into(),
                    Ok(None) => return,
                    Err(error) => {
                        if let Some(w) = weak.upgrade() {
                            banners::show(&error.to_string(), banners::Level::Error);
                        }
                        return;
                    }
                }
            } else {
                a
            };
            send(
                &tx,
                Command::Configuration(action.into(), vec![a.into(), b.into(), c.into(), d.into()]),
                &weak,
            )
        }
    });
    window.on_configuration_script_save({
        let tx = command_tx.clone();
        let weak = window.as_weak();
        move |a, b, c, d, e| {
            send(
                &tx,
                Command::Configuration(
                    "script-save".into(),
                    vec![a.into(), b.into(), c.into(), d.into(), e.into()],
                ),
                &weak,
            )
        }
    });
    configuration_ui::install_provider_form(&window);
    let group_form = configuration_ui::install_group_form(&window, icon_picker.clone(), {
        let tx = command_tx.clone();
        let weak = window.as_weak();
        move |ticket, [filter, exclude]| {
            send(&tx, Command::Configuration("group-filters-validate".into(), vec![ticket, filter, exclude]), &weak)
        }
    });
    configuration_ui::install_rule_form(&window);
    configuration_ui::install_override_form(&window);
    let proxy_form = configuration_ui::install_proxy_form(&window, {
        let tx = command_tx.clone();
        let weak = window.as_weak();
        move |ticket, code| {
            send(&tx, Command::Configuration("proxy-validate".into(), vec![ticket, code]), &weak)
        }
    });
    let mut proxy_core_revision = 0;
    window.on_save_profile_file(move |id, text| {
        send(&tx, Command::SaveProfileFile(id.into(), text.into()), &weak)
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_stage_profile_file(move |id, text| {
        send(&tx, Command::StageProfileFile(id.into(), text.into()), &weak)
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_choose_profile_file(move |id| {
        if let Some(w) = weak.upgrade() {
            match platform::choose_profile_file() {
                Ok(Some(path)) => send(&tx, Command::LoadProfileFile(id.into(), path), &weak),
                Ok(None) => {}
                Err(error) => banners::show(&error.to_string(), banners::Level::Error),
            }
        }
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_search_changed(move |search| {
        if let Some(window) = weak.upgrade() {
            if window.get_page() == 1 || window.get_proxy_picker_open() {
                window.set_proxy_scroll_y(0.0);
            }
            if window.get_page() == 1 && !window.get_proxy_picker_open() {
                window.set_proxy_page_query(search.clone());
            }
        }
        send(&tx, Command::Search(search.into()), &weak);
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    {
        let (tx, weak) = (tx.clone(), weak.clone());
        let usage = window.global::<Usage>();
        usage.on_ring(|value, on, off| update_ui::percent_ring(value, on, off));
        usage_bars::install(&window);
        usage.on_action(move |key, value| send(&tx, Command::Tool("usage".into(), vec![key.into(), value.into()]), &weak));
    }
    window.on_tool_action(move |action, a, b, c, d| {
        // app_manager.dart _editProfile: the ignored-inbounds banner opens
        // the active profile's form.
        if action == "edit-active-profile" {
            if let Some(window) = weak.upgrade() {
                if let Some(row) = window.get_profiles().iter().find(|p| p.active && !p.custom) {
                    window.invoke_edit_profile_form(row);
                }
            }
            return;
        }
        // tailscale_status.dart: Copy link.
        if action == "copy" {
            banners::copy(&a, banners::Level::Success);
            return;
        }
        if action == "module-import-file" || action == "module-attach" {
            if let Some(window) = weak.upgrade() {
                match platform::choose_mitm_file(action == "module-attach") {
                    Ok(Some(path)) => send(
                        &tx,
                        Command::Tool(action.clone().into(), if action == "module-attach" {
                            vec![a.into(), path]
                        } else {
                            vec![path]
                        }),
                        &weak,
                    ),
                    Ok(None) => {}
                    Err(error) => banners::show(&error.to_string(), banners::Level::Error),
                }
            }
            return;
        }
        if action == "choose-external-editor" {
            if let Some(window) = weak.upgrade() {
                match platform::choose_editor() {
                    Ok(Some(path)) => send(&tx, Command::Tool("external-editor".into(), vec![path]), &weak),
                    Ok(None) => {}
                    Err(error) => banners::show(&error.to_string(), banners::Level::Error),
                }
            }
            return;
        }
        if action == "mitm-export-ca" {
            if let Some(window) = weak.upgrade() {
                match platform::choose_ca_export() {
                    Ok(Some(path)) => send(&tx, Command::Tool(action.into(), vec![path]), &weak),
                    Ok(None) => {}
                    Err(error) => banners::show(&error.to_string(), banners::Level::Error),
                }
            }
            return;
        }
        if action == "mitm-export" {
            if let Some(window) = weak.upgrade() {
                match platform::choose_mitm_export(&mitm::export::har_name(&a, &c)) {
                    Ok(Some(path)) => send(
                        &tx,
                        Command::Tool(action.into(), vec![a.into(), path]),
                        &weak,
                    ),
                    Ok(None) => {}
                    Err(error) => banners::show(&error.to_string(), banners::Level::Error),
                }
            }
            return;
        }
        // _backupOnLocal: the save dialog, then the backup; _restoreOnLocal:
        // the picked RestoreOption, then the open dialog.
        if action == "choose-backup" {
            if let Some(window) = weak.upgrade() {
                let save = a == "save";
                match platform::choose_backup(save) {
                    Ok(Some(path)) => {
                        let command = if save {
                            Command::Tool(b.into(), vec![path, String::new(), String::new(), String::new()])
                        } else {
                            Command::Tool("restore".into(), vec![path, b.into(), String::new(), String::new()])
                        };
                        send(&tx, command, &weak);
                    }
                    Ok(None) => {}
                    Err(error) => banners::show(&error.to_string(), banners::Level::Error),
                }
            }
            return;
        }
        send(
            &tx,
            Command::Tool(action.into(), vec![a.into(), b.into(), c.into(), d.into()]),
            &weak,
        );
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_save_profile(move |id, name, source, auto, minutes, age_key, has_file, file, trust| {
        send(
            &tx,
            Command::SaveProfile(
                id.into(),
                name.into(),
                source.into(),
                auto,
                minutes.into(),
                age_key.into(),
                has_file.then(|| file.into()),
                Some(trust),
            ),
            &weak,
        )
    });
    let tx = command_tx.clone();
    let weak = window.as_weak();
    window.on_submit_age_key(move |id, key| send(&tx, Command::AgeKey(id.into(), key.into()), &weak));
    let tx = command_tx.clone();
    let weak = window.as_weak();
    install_theme_picker(&window);
    // font_family.dart: the installed fonts, read once when the picker opens.
    let fonts_weak = window.as_weak();
    window.on_load_fonts(move || {
        if let Some(window) = fonts_weak.upgrade() {
            if window.get_font_families().row_count() == 0 {
                window.set_font_families(model(platform::system_font_families().into_iter().map(SharedString::from).collect()));
            }
        }
    });
    install_ua_check(&window);
    install_general_input_check(&window);
    install_port_check(&window);
    window.on_save_general(move |allow_lan, log, process| {
        let json = serde_json::json!({"allow-lan": allow_lan,
            "log-level": log.as_str(), "find-process-mode": process.as_str()});
        send(&tx, Command::Tool("save-general".into(), vec![json.to_string()]), &weak);
    });

    let weak = window.as_weak();
    let tx = command_tx.clone();
    let tray_update = tray_shared.clone();
    let mut settings_revision = 0;
    let weak_order = window.as_weak();
    window.on_profile_order_move(move |from, to| {
        if let Some(w) = weak_order.upgrade() {
            let mut rows: Vec<_> = w.get_reorder_profiles().iter().collect();
            if from >= 0 && to >= 0 && (from as usize) < rows.len() && (to as usize) < rows.len() {
                let p = rows.remove(from as usize);
                rows.insert(to as usize, p);
                w.set_reorder_profiles(model(rows));
            }
        }
    });
    let tx_order = command_tx.clone();
    let weak_order = window.as_weak();
    window.on_profile_order_save(move || {
        if let Some(w) = weak_order.upgrade() {
            let ids = w
                .get_reorder_profiles()
                .iter()
                .map(|p| p.id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            send(
                &tx_order,
                Command::Tool("profile-order".into(), vec![ids]),
                &weak_order,
            );
        }
    });
    let mut profile_saved = 0;
    let mut file_saved = 0;
    let mut file_staged = 0;
    let mut configuration_open = 0;
    let mut configuration_saved = 0;
    let mut configuration_revision = u64::MAX;
    let mut configuration_view = 0;
    let mut configuration_delete_revision = 0;
    let mut custom_import_revision = 0;
    let mut configuration_updating = Vec::new();
    // A rename from the editor's title menu shows at once in its title.
    let mut configuration_name = String::new();
    let mut rule_set_rows: Vec<ConfigurationRuleSetRow> = Vec::new();
    let mut rule_set_reply_revision = 0;
    let mut document_revision = 0;
    let mut age_request_revision = 0;
    let mut backup_alert_seen = 0u64;
    let mut update_seen = 0u64;
    let mut clipboard_revision = 0;
    let mut mitm_revision = u64::MAX;
    let mut mitm_module_revision = u64::MAX;
    let mut mitm_detail: Option<std::sync::Arc<mitm::detail::Detail>> = None;
    let mut module_exits: Option<std::sync::Arc<configuration::ModuleExits>> = None;
    let mut mitm_body_sequence = 0;
    let hotkey_poll = hotkey_controller.clone();
    let observed_connection = saw_connection.clone();
    let observed_events = saw_events.clone();
    let trend = std::cell::RefCell::new(memory_trend::Animator::default());
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let actions = hotkey_poll.borrow().events();
        for action in actions {
            match hotkeys::effect(action, &window.get_mode()) {
                hotkeys::Effect::View => {
                    let show = !visible.get() || tray_update.borrow().state.is_none();
                    visible.set(show);
                    if show {
                        window.window().set_minimized(false);
                        let _ = window.show();
                        backdrop::sync(&window);
                    } else {
                        let _ = window.hide();
                    }
                    send(&tx, Command::Visible(show), &weak);
                }
                hotkeys::Effect::Exit => {
                    let _ = slint::quit_event_loop();
                }
                hotkeys::Effect::Mode(mode) => send(&tx, Command::Mode(mode.into()), &weak),
                hotkeys::Effect::Worker(action) => send(&tx, Command::Action(action.into()), &weak),
            }
        }
        let mut show = instance.show_requested();
        if show {
            offers.borrow_mut().extend(app_links::take(&links_dir));
        }
        // A tick after the window shows, since a hidden one opens no dialog.
        let offer = offers.borrow().front().cloned();
        if let Some(url) = offer {
            if !visible.get() {
                show = true;
            } else if !window.invoke_link_offered() {
                window.invoke_offer_link(url.into());
            }
        }
        if show {
            visible.set(true);
            window.window().set_minimized(false);
            let _ = window.show();
            backdrop::sync(&window);
            send(&tx, Command::Visible(true), &weak);
        }
        let latest = snapshot_rx.try_iter().last();
        // Use the existing UI clock. Once the transition ends, idle ticks
        // neither allocate a path nor write to Slint.
        let now = std::time::Instant::now();
        let animate = motion::enabled() && visible.get() && window.get_page() == 0;
        let frame = match &latest {
            Some(s) => trend.borrow_mut().sync(s.memory_plot.as_ref(), now, animate),
            None => trend.borrow_mut().tick(now, animate).map(Some),
        };
        if let Some(frame) = frame {
            dashboard_cards::draw_trend(&window, frame.as_ref());
        }
        if let Some(s) = latest {
            dashboard_cards::apply_live(&window, &s);
            if s.clipboard_revision != clipboard_revision {
                clipboard_revision = s.clipboard_revision;
                if let Err(error) = platform::copy_text(&s.clipboard_text) {
                    send(
                        &tx,
                        Command::Tool(
                            "client-error".into(),
                            vec![format!("复制环境变量失败：{error}")],
                        ),
                        &weak,
                    );
                }
            }
            if s.connected {
                observed_connection.set(true);
                if s.event_source {
                    observed_events.set(true);
                }
            }
            {
                let mut shared = tray_update.borrow_mut();
                shared.owned_core = s.owned_core;
                let state = tray::menu::State {
                    is_start: s.connected,
                    suspended: s.on_demand.suspended,
                    tun: s.tun,
                    tun_active: s.tun_active,
                    system_proxy: s.system_proxy,
                    mode: s.mode.clone(),
                    auto_launch: s.settings.auto_launch,
                    hotkeys: s.settings.hotkeys.clone(),
                    locale: i18n::resolve(s.settings.locale.as_deref()),
                };
                if !smoke && !verify_session {
                    if state.locale != shown_locale {
                        i18n::select(state.locale);
                    }
                    if let Some(message) = shared.refresh(state, &tray_dir, now, tray::show) {
                        let unavailable = shared.state.is_none();
                        drop(shared);
                        if unavailable && !visible.get() && window.show().is_ok() {
                            backdrop::sync(&window);
                            visible.set(true);
                            send(&tx, Command::Visible(true), &weak);
                        }
                        send(&tx, Command::Tool("tray-error".into(), vec![message]), &weak);
                    }
                }
            }
            if s.settings_revision != settings_revision {
                settings_revision = s.settings_revision;
                let faded = old_colours(&window, s.settings.dark, &s.settings.appearance);
                hotkey_poll
                    .borrow_mut()
                    .update(&window, s.settings.hotkeys.clone());
                request_controller
                    .borrow_mut()
                    .preferences(&window, s.settings.request_view.clone());
                dashboard_controller
                    .borrow_mut()
                    .preferences(&window, s.settings.dashboard_view.clone());
                log_controller.borrow_mut().apply_widths(&window, s.settings.dashboard_view.widths.get("logs"));
                dashboard_list::apply(&window, &s.settings.dashboard_view.cards);
                dashboard_list::apply_slots(&window, &s.settings.dashboard_view.slots);
                window.set_endpoint(s.settings.endpoint.as_str().into());
                window.set_secret(s.settings.secret.as_str().into());
                window.set_core_path(s.settings.core_path.into());
                window.set_close_to_tray(s.settings.close_to_tray);
                window.set_auto_run(s.settings.auto_run.unwrap_or(true));
                window.set_silent_launch(s.settings.silent_launch);
                window.set_auto_launch(s.settings.auto_launch);
                window.set_auto_close_connections(s.settings.proxy_behavior.close_connections);
                window.set_delay_timeout(
                    format!("{} ms", s.settings.proxy_behavior.delay_timeout).into(),
                );
                window.set_dark(s.settings.dark);
                window.set_only_statistics_proxy(s.settings.only_statistics_proxy);
                window
                    .global::<ExternalEdit>()
                    .set_editor(s.settings.external_editor.as_str().into());
                let entries = s.settings.requests.entries();
                if window.get_ua_entries().iter().map(|e| e.to_string()).ne(entries.iter().cloned()) {
                    window.set_ua_entries(model(entries.into_iter().map(SharedString::from).collect()));
                }
                window.set_ua_selected(s.settings.requests.global_ua.clone().unwrap_or_default().into());
                window.set_check_certificate(s.settings.requests.check_certificate);
                window.set_open_logs(s.settings.open_logs);
                window.set_mitm_enabled(s.settings.mitm.enable);
                window.set_controller_cors(s.settings.external_controller_cors);
                window.set_traffic_statistics(s.settings.traffic_statistics);
                window.set_mitm_hosts(s.settings.mitm.hostname.join("\n").into());
                mitm_hosts_ui::set_lines(&window, &s.settings.mitm.hostname);
                window.set_mitm_capture(s.settings.mitm.capture);
                window.set_mitm_skip_verify(s.settings.mitm.skip_server_cert_verify);
                window.set_mitm_quic_block(s.settings.mitm.auto_quic_block);
                window.set_mitm_h2(s.settings.mitm.h2);
                window.set_mitm_decrypt_untrusted(s.settings.mitm.decrypt_untrusted);
                // mitm.dart: the limit among the options, sorted in if new.
                let entries = s.settings.mitm.capture_limit(mitm::Platform::Desktop);
                let mut options = mitm::capture_options(mitm::Platform::Desktop).to_vec();
                if !options.contains(&entries) {
                    options.push(entries);
                    options.sort_unstable();
                }
                window.set_mitm_capture_entries(entries.to_string().into());
                window.set_mitm_capture_options(std::rc::Rc::new(slint::VecModel::from(
                    options.iter().map(|o| slint::SharedString::from(o.to_string())).collect::<Vec<_>>(),
                )).into());
                window.set_theme_mode(
                    match s.settings.theme_mode.as_deref() {
                        Some("system") => "跟随系统",
                        Some("dark") => "深色",
                        Some("light") => "浅色",
                        _ => {
                            if s.settings.dark {
                                "深色"
                            } else {
                                "浅色"
                            }
                        }
                    }
                    .into(),
                );
                window.set_event_core(s.settings.event_core);
                window.set_proxy_layout(s.settings.proxy_layout.into());
                window.set_proxy_sort(s.settings.proxy_sort.into());
                window.set_proxy_density(s.settings.proxy_density.into());
                window.set_proxy_card(s.settings.proxy_card.into());
                window.set_proxy_icon(s.settings.proxy_icon.into());
                window.set_hide_timeouts(s.settings.hide_timeouts);
                window.set_override_text(s.override_text.into());
                apply_appearance(&window, &s.settings.appearance);
                backdrop::sync(&window);
                if let Some(picture) = faded {
                    fade_colours(&window, picture);
                }
                let net = &s.settings.network;
                window.set_net_bypass(net.bypass_domain.join("\n").into());
                window.set_net_pac_mode(net.pac_mode);
                window.set_net_pac_script(net.pac_script.as_str().into());
                window.set_net_bypass_private(net.bypass_private_route);
                window.set_net_stack(net.stack.clone().into());
                window.set_net_interface_mode(
                    crate::network::INTERFACE_NAME_MODES
                        .iter()
                        .find(|(m, _)| *m == net.interface_name_mode)
                        .map_or("清空", |(_, l)| l)
                        .into(),
                );
                window.set_net_interface_name(net.interface_name.clone().into());
                window.set_net_disable_keep_alive(net.disable_keep_alive);
                window.set_net_keep_alive_idle(net.keep_alive_idle.to_string().into());
                window.set_net_keep_alive_interval(net.keep_alive_interval.to_string().into());
                window.set_allow_lan(s.general["allow-lan"].as_bool().unwrap_or(false));
                window.set_log_level(s.general["log-level"].as_str().unwrap_or("info").into());
                let general: serde_yaml::Value = serde_yaml::to_value(&s.general).unwrap_or_default();
                window.set_find_process_mode(crate::tools::find_process_mode(&general).into());
                let (geo, hours) = crate::tools::geo_update(&general);
                window.set_geo_auto_update(geo);
                window.set_geo_update_interval(hours.to_string().into());
            }
            // These change on their own, with no setting changed.
            set_tailnet(&window, &s.settings.tailscale, &s.tailnet);
            window.set_controller_cors_supported(s.settings.event_core && s.tailnet.concord);
            usage_ui::apply(&window, s.usage.as_ref(), s.tailnet.concord);
            usage_ui::apply_recent(&window, s.usage_recent.as_ref());
            if mitm_revision != s.mitm_revision {
                mitm_revision = s.mitm_revision;
                window.set_mitm_rows(ui_models::sync(&window.get_mitm_rows(), s.mitm_rows));
                mitm_ui::detail_session(&window,&s.mitm_detail_id);
                let same = match (&mitm_detail, &s.mitm_detail) {
                    (Some(old), Some(new)) => std::sync::Arc::ptr_eq(old, new),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    window.set_mitm_detail(s.mitm_detail.as_deref().map(mitm_detail_ui::view).unwrap_or_default());
                }
                window.set_mitm_detail_exists(s.mitm_detail.is_some());
                mitm_detail = s.mitm_detail;
                mitm_detail_ui::related(&window, s.mitm_detail_connection.as_ref());
                window.set_mitm_detail_url(s.mitm_menu.url.into());
                if window.get_mitm_detail_id().as_str() != s.mitm_detail_id {
                    window.set_mitm_detail_tab(0);
                }
                window.set_mitm_detail_id(s.mitm_detail_id.into());
                window.set_mitm_can_response(s.mitm_menu.response);
                window.set_mitm_can_body(s.mitm_menu.body);
                window.set_mitm_can_map_local(s.mitm_menu.map_local);
            }
            if mitm_module_revision != s.mitm_modules.revision
                || module_exits.as_ref().map(std::sync::Arc::as_ptr) != s.module_exits.as_ref().map(std::sync::Arc::as_ptr)
            {
                module_exits = s.module_exits;
                let exits = s.mitm_modules.content.as_ref().map(|c| c.exits.as_slice()).unwrap_or_default();
                configuration_ui::accept_module_exits(&window, exits, module_exits.as_deref());
            }
            mitm_hosts_ui::set_read(&window, &s.mitm_hosts);
            if mitm_module_revision != s.mitm_modules.revision {
                mitm_module_revision = s.mitm_modules.revision;
                mitm_ui::accept(&window, &s.mitm_modules);
            }
            let body_sequence = s.mitm_body_view.as_ref().map(|view| view.sequence).unwrap_or(0);
            if body_sequence != mitm_body_sequence {
                mitm_body_sequence = body_sequence;
                let accepted=s.mitm_body_view.as_ref().is_none_or(|view| window.invoke_mitm_body_eligible(view.ticket.clone().into()));
                if accepted {
                    mitm_ui::body(&window, s.mitm_body_view.as_deref());
                    if s.mitm_body_view.is_some() {
                        window.invoke_mitm_body_enter();
                        window.set_page(21);
                        window.invoke_navigate(21);
                    }
                } else if let Some(view)=&s.mitm_body_view {
                    send(&tx,Command::Tool("mitm-body-discard".into(),vec![view.ticket.clone()]),&weak);
                }
            }
            window.set_configuration_importing(s.custom_import_busy);
            *proxy_form.taken.borrow_mut() = s.configuration_taken_names.clone();
            if window.get_configuration_group_context().as_str() != s.configuration_group_context {
                window.set_configuration_group_context(s.configuration_group_context.as_str().into());
            }
            if proxy_core_revision != s.proxy_core_revision {
                proxy_core_revision = s.proxy_core_revision;
                proxy_form.accept(&window, &s.proxy_core_reply);
                group_form.accept(&window, &s.proxy_core_reply);
            }
            if custom_import_revision != s.custom_import_revision {
                custom_import_revision = s.custom_import_revision;
                if let [kind, message, nonce] = s.custom_import_prompt.as_slice() {
                    window.invoke_configuration_import_prompt(
                        kind.as_str().into(),
                        message.as_str().into(),
                        nonce.as_str().into(),
                    );
                }
            }
            if configuration_delete_revision != s.configuration_delete_revision {
                configuration_delete_revision = s.configuration_delete_revision;
                if let [profile, section, key, token, ticket, message] = s.configuration_delete.as_slice() {
                    window.invoke_configuration_delete_ready(profile.as_str().into(), section.as_str().into(), key.as_str().into(), token.as_str().into(), ticket.as_str().into(), message.as_str().into());
                }
            }
            if rule_set_rows != s.rule_set_rows {
                rule_set_rows = s.rule_set_rows.clone();
                window.set_configuration_rule_sets(ui_models::sync(&window.get_configuration_rule_sets(), s.rule_set_rows.clone()));
            }
            if rule_set_reply_revision != s.rule_set_reply_revision {
                rule_set_reply_revision = s.rule_set_reply_revision;
                let reply: Vec<slint::SharedString> = s.rule_set_reply.iter().map(|v| v.as_str().into()).collect();
                window.invoke_configuration_rule_set_reply(slint::ModelRc::new(slint::VecModel::from(reply)));
            }
            if configuration_revision != s.settings_revision
                || configuration_view != s.configuration_view
                || s.configuration_open != configuration_open
                || s.configuration_saved != configuration_saved
                || configuration_updating != s.script_updating
                || s.configuration_profile.as_ref().is_some_and(|p| p.name != configuration_name)
            {
                configuration_name = s.configuration_profile.as_ref().map(|p| p.name.clone()).unwrap_or_default();
                configuration_revision = s.settings_revision;
                configuration_view = s.configuration_view;
                window.set_configuration_custom_section(s.configuration_custom_section.into());
                window.set_configuration_custom_token(s.configuration_custom_token.into());
                window.set_configuration_custom_overview(s.configuration_custom_overview);
                window.set_configuration_custom_rows(ui_models::sync(
                    &window.get_configuration_custom_rows(),
                    s.configuration_custom_rows,
                ));
                configuration_updating = s.script_updating.clone();
                configuration_ui::accept(
                    &window,
                    s.configuration_profile.as_ref(),
                    &s.settings.config_resources,
                    s.configuration_targets,
                    &s.script_updating,
                );
                configuration_ui::accept_exits(
                    &window,
                    s.configuration_profile.as_ref(),
                    &s.settings.config_resources,
                    &s.configuration_exits,
                );
            }
            if s.configuration_open != configuration_open {
                configuration_open = s.configuration_open;
                window.invoke_show_configuration();
            }
            if s.configuration_saved != configuration_saved {
                configuration_saved = s.configuration_saved;
                window.invoke_configuration_saved();
            }
            if s.age_request_revision != age_request_revision {
                age_request_revision = s.age_request_revision;
                window.set_age_request_id(s.age_request_id.as_str().into());
                window.set_age_request_name(s.age_request_name.as_str().into());
                window.invoke_show_profile_age_key();
            }
            if s.document_revision != document_revision {
                document_revision = s.document_revision;
                if s.document_file_load {
                    // A late response must not reopen an editor the user already closed.
                    if window.get_file_edit_id().as_str() == s.document_edit_id {
                        window.set_file_edit_text(s.document.as_str().into());
                    }
                } else {
                    window.set_profile_document_title(s.document_title.into());
                    window.set_profile_document(s.document.as_str().into());
                    if s.document_edit_id.is_empty() {
                        window.invoke_show_profile_document();
                    } else {
                        // edit.dart _editProfileFile: reopening shows the staged text.
                        let text = if window.get_file_staged_id().as_str() == s.document_edit_id {
                            window.get_file_staged_text()
                        } else {
                            s.document.as_str().into()
                        };
                        window.set_file_edit_id(s.document_edit_id.into());
                        window.set_file_edit_text(text.clone());
                        window.set_file_edit_original(text);
                        window.invoke_show_profile_file();
                    }
                }
            }
            if s.file_saved != file_saved {
                file_saved = s.file_saved;
                window.invoke_profile_file_saved();
            }
            if s.file_staged != file_staged {
                file_staged = s.file_staged;
                window.invoke_profile_file_staged();
            }
            window.set_importing(s.importing);
            if s.profile_saved != profile_saved {
                profile_saved = s.profile_saved;
                window.invoke_profile_editor_done();
            }
            window.set_needs_setup(s.settings.active_profile.is_empty());
            window.set_error_message(s.error_message.into());
            banners::accept(&s.notices, || window.invoke_error_answered());
            window.set_connected(s.connected);
            window.set_busy(s.busy);
            window.set_loading_tag(s.loading.into());
            window.set_updating_all(s.updating_all);
            let [scripts, rule_sets, icon_sets] = s.resources_loading;
            window.set_scripts_loading(scripts);
            window.set_rule_sets_loading(rule_sets);
            window.set_icon_sets_loading(icon_sets);
            window.set_owned_core(s.owned_core);
            window.set_core_starting(s.core_starting);
            window.set_core_stop_reason(s.core_stop_reason.as_str().into());
            // mitmModulesToAgree: modules an update turned off awaiting an answer.
            let awaiting: Vec<slint::SharedString> = s.mitm_modules.modules.iter().filter(|m| m.awaits_consent()).map(|m| m.name.as_str().into()).collect();
            if slint::Model::iter(&window.get_mitm_awaiting()).ne(awaiting.iter().cloned()) {
                window.set_mitm_awaiting(slint::ModelRc::new(slint::VecModel::from(awaiting)));
            }
            // mitmTakeoverProvider: only while MITM applies the modules.
            let takeover = if s.settings.mitm.enable { s.mitm_modules.takeover.clone() } else { Default::default() };
            let bypass = takeover.module_of(crate::mitm::network::Key::BypassDomain).map(|m| format!("已被模块 {m} 覆盖")).unwrap_or_default();
            if window.get_net_bypass_takeover() != bypass.as_str() {
                window.set_net_bypass_takeover(bypass.into());
            }
            hosts_ui::set_entries(&window, &s.settings.hosts, &takeover.hosts);
            window.set_append_system_dns(s.settings.append_system_dns);
            on_demand_ui::set(&window, &s.settings.exclude_ssids, &s.on_demand);
            // PortItem: only the owned core's ports are this app's to set.
            window.set_port_mixed(s.settings.managed_port.map_or(0, i32::from));
            let ports = s.settings.inbound_ports;
            window.set_port_others(model(vec![ports.http as i32, ports.socks as i32, ports.redir as i32, ports.tproxy as i32]));
            window.set_port_controller(url::Url::parse(&s.settings.endpoint).ok().and_then(|u| u.port_or_known_default()).map_or(0, i32::from));
            let auth = &s.settings.network.authentication;
            window.set_auth_enabled(auth.enable);
            window.set_external_controller(s.settings.external_controller);
            window.set_controller_secret(if s.settings.external_controller { s.settings.secret.as_str().into() } else { SharedString::new() });
            window.set_auth_username(auth.username.as_str().into());
            let dav = s.settings.dav.as_ref();
            window.set_dav_bound(dav.is_some());
            window.set_dav_saved_url(dav.map_or("", |d| d.uri.as_str()).into());
            window.set_dav_saved_user(dav.map_or("", |d| d.user.as_str()).into());
            window.set_dav_saved_password(dav.map_or("", |d| d.password.as_str()).into());
            window.set_dav_file(dav.map_or("", |d| d.file_name.as_str()).into());
            window.set_restore_strategy(s.settings.restore_strategy.as_str().into());
            window.set_auto_check_update(s.settings.auto_check_update);
            window.set_developer_mode(s.settings.developer_mode);
            window.set_update_channel(s.settings.update_channel.as_str().into());
            window.set_locale(s.settings.locale.as_deref().unwrap_or("").into());
            if shown_locale != i18n::resolve(s.settings.locale.as_deref()) {
                shown_locale = apply_locale(&window, s.settings.locale.as_deref());
            }
            window.set_auth_password(auth.password.as_str().into());
            configuration_ui::set_takeover(&window, takeover);
            let dns = if window.get_page() != 16 || !window.get_history_paused() {
                Some(s.dashboard_dns)
            } else {
                None
            };
            dashboard_controller.borrow_mut().accept(
                &window,
                s.dashboard_live,
                s.dashboard_recent,
                dns,
            );
            request_controller
                .borrow_mut()
                .accept(&window, s.request_page, s.request_records);
            window.set_conn_active_count(s.active_connections as i32);
            capture_overview::accept(s.capture_overview);
            if matches!(window.get_page(), 3 | 15) {
                if let Ok(mut c) = connections.try_borrow_mut() {
                    c.accept(&window, s.connection_log, s.connection_context);
                    capture_overview::render(&window, &|host| c.host_picked(host));
                }
            } else if window.get_page() == 24 {
                // The segment leaves for connections once capture stops.
                if !(window.get_mitm_enabled() && window.get_mitm_capture()) {
                    window.set_page(3);
                    window.invoke_navigate(3);
                } else if let Ok(mut h) = http_segment.try_borrow_mut() {
                    h.no_host = s.mitm_capture_no_host;
                    let read = s.http_exchanges.is_some();
                    h.accept(&window, s.http_exchanges);
                    // HttpSegmentController.poll: a request no longer listed
                    // leaves the pane.
                    if read && window.get_http_pane_shown() && h.url(&window.get_mitm_sheet_id()).is_none() {
                        window.invoke_mitm_detail_close();
                    }
                    capture_overview::render(&window, &|host| h.host_picked(host));
                }
            } else if window.get_page() == 16 {
                if let Ok(mut d) = dns_segment.try_borrow_mut() {
                    d.accept(&window, s.dns_queries, s.connection_log, s.connection_context);
                    capture_overview::render(&window, &|host| d.host_picked(host));
                }
            }
            window.set_event_source(s.event_source);
            window.set_event_dropped(s.events_dropped.to_string().into());
            window.set_recent_count(s.request_total.to_string().into());
            window.set_dns_count(s.dns_total.to_string().into());
            if !window.get_history_paused() {
                window.set_history_rows(ModelRc::new(VecModel::from(s.history_rows)));
            }
            window.set_history_detail(s.history_detail.into());
            window.set_dav_connected(s.dav_connected);
            window.set_update_checking(s.update.checking);
            if s.update.quit {
                let _ = slint::quit_event_loop();
            }
            match &s.update.download {
                Some(d) => {
                    window.set_update_download(if d.ready.is_some() { "ready" } else { "downloading" }.into());
                    window.set_update_download_tag(d.tag.as_str().into());
                    window.set_update_percent(if d.total > 0 { (d.received * 100 / d.total) as i32 } else { -1 });
                    window.set_update_received(api::bytes(d.received).into());
                    window.set_update_total(api::bytes(d.total).into());
                }
                None => window.set_update_download("".into()),
            }
            if s.update.revision != update_seen {
                update_seen = s.update.revision;
                window.set_update_kind(s.update.kind.into());
                window.set_update_user(s.update.user);
                window.set_update_tag(s.update.tag.into());
                window.set_update_text(s.update.text.into());
                window.invoke_show_update_dialog("result".into());
            }
            if s.backup_alert.0 != backup_alert_seen {
                backup_alert_seen = s.backup_alert.0;
                window.set_backup_alert_title(s.backup_alert.1.into());
                window.set_backup_alert_message(s.backup_alert.2.into());
                window.invoke_show_backup_popup("alert".into());
            }
            window.set_mitm_fingerprint(s.mitm_fingerprint.into());
            window.set_mitm_ca_path(s.mitm_ca_path.into());
            window.set_mitm_trusted(s.mitm_trusted);
            window.set_mitm_by_core(s.mitm_by_core);
            window.set_mitm_subject(s.mitm_subject.into());
            window.set_mitm_not_after(s.mitm_not_after.into());
            window.set_mitm_capture_footer(s.mitm_capture_footer.into());
            window.set_mitm_capture_limit_desc(s.mitm_capture_limit_desc.into());
            if window.get_page() == 12 {
                window.set_resource_busy(s.resources.iter().any(|r| r.updating));
                window.set_resource_rows(ui_models::sync(&window.get_resource_rows(), s.resources));
            }
            window.set_version(s.version.into());
            let show_proxies = proxies::show_in_navigation(
                &s.mode,
                !s.profiles.is_empty(),
                s.groups_ready.then_some(s.groups.len()),
            );
            window.set_nav_has_proxies(show_proxies);
            // shownPageLabelOf falls back to the dashboard if a tab vanishes.
            if !show_proxies && window.get_page() == 1 && s.request_page == 1 {
                window.invoke_navigate(0);
            }
            window.set_mode(s.mode.into());
            window.set_tun(s.tun);
            window.global::<GroupIcons>().set_revision(s.icon_revision as i32);
            if icon_sets_seen.as_ref() != Some(&(s.icon_sets_revision, s.icon_set_updating.clone())) {
                icon_sets_seen = Some((s.icon_sets_revision, s.icon_set_updating.clone()));
                icon_picker::accept(&window, &icon_picker, s.icon_sets.clone(), &s.icon_set_updating);
            }
            window.set_system_proxy(s.system_proxy);
            window.set_download(s.download.into());
            window.set_upload(s.upload.into());
            window.set_total(s.total.into());
            window.set_connection_count(s.count.into());
            window.set_active_profile(s.active_profile.into());
            if !visible.get() {
                window.set_records(model(Vec::new()));
                window.set_group_summary(model(Vec::new()));
                // Keep the native log model while hidden: a paused reader must
                // retain its viewport and already-built variable-height rows.
                dashboard_cards::set_samples(&window.global::<Dash>(), &[], &[]);
                return;
            }
            window.set_traffic_bars(model(s.bars));
            if ((window.get_page() == 1 && s.request_page == 1)
                || (window.get_proxy_picker_open() && s.request_page == window.get_page()))
                && s.proxy_picker == window.get_proxy_picker_open()
            {
                let current_groups = window.get_groups();
                let updated_groups = ui_models::sync(
                    &current_groups,
                    s.proxy_groups.iter().map(|g| SharedString::from(g.name.as_str())).collect(),
                );
                if updated_groups != current_groups {
                    window.set_groups(updated_groups);
                }
                window.set_group_testing(s.group_testing);
                window.set_selected_group(s.selected_group.into());
                let current_nodes = window.get_nodes();
                let updated_nodes = ui_models::sync(&current_nodes, s.nodes);
                if updated_nodes != current_nodes {
                    window.set_nodes(updated_nodes);
                }
                apply_proxy_groups(&window, s.proxy_groups);
                window.set_locate_nonce(s.locate_nonce);
            }
            let current_profiles = window.get_profiles();
            let profiles = ui_models::sync(&current_profiles, s.profiles);
            if profiles != current_profiles {
                window.set_profiles(profiles);
            }
            window.set_records(model(s.records));
            if s.request_page == 5 {
                log_controller
                    .borrow_mut()
                    .accept_snapshot(&window, s.log_reset, s.log_entries);
            }
            window.set_group_summary(ui_models::sync(
                &window.get_group_summary(),
                s.group_summary,
            ));
            window.set_group_timeouts(s.group_timeouts as i32);
            window.set_proxy_port(s.proxy_port.into());
            window.set_uptime(s.uptime.into());
        }
    });

    let smoke_timer = Timer::default();
    if std::env::args().any(|arg| arg == "--smoke-test") {
        smoke_timer.start(TimerMode::SingleShot, Duration::from_secs(3), || {
            let _ = slint::quit_event_loop();
        });
    }
    if verify_session {
        // Startup includes control-plane timeouts and core initialization. A fixed
        // seven-second exit can stop the observer before the worker is ready.
        let started = std::time::Instant::now();
        let connected = saw_connection.clone();
        let events = saw_events.clone();
        smoke_timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let ready = connected.get() && (!expect_events || events.get());
            if (ready && started.elapsed() >= Duration::from_secs(5))
                || started.elapsed() >= Duration::from_secs(25)
            {
                let _ = slint::quit_event_loop();
            }
        });
    }
    if !background {
        window.show()?;
    }
    if !background { backdrop::sync(&window); }
    // Hiding the last window to the tray must not end the program: our tray
    // is not a Slint SystemTrayIcon, so nothing else would keep the loop alive.
    // Every way out (tray Exit, a close without the tray, the hotkey, clearing
    // data, the smoke test) calls quit_event_loop itself.
    let result = slint::run_event_loop_until_quit();
    hotkey_controller.borrow_mut().shutdown(&window);
    let _ = window.hide();
    tray_timer.stop();
    tray::hide();
    timer.stop();
    // The worker restores any proxy settings it changed before shutting down.
    quit.store(true, Ordering::Relaxed);
    let _ = command_tx.try_send(Command::Shutdown);
    let _ = join.join();
    if clear_data.get() {
        if let Err(error) = developer::clear(&data_dir) {
            platform::show_error(&i18n::tf("清除数据失败：{}", &[&error]));
        }
    }
    result?;
    if verify_session {
        if !saw_connection.get() {
            return Err("后台会话没有成功连接内核".into());
        }
        if expect_events && !saw_events.get() {
            return Err("后台会话未连接原版事件内核".into());
        }
        println!(
            "{}",
            serde_json::json!({"tray_session_completed":true,"controller_connected":true,"event_core_connected":saw_events.get(),"desktop_window_shown":false,"owned_core_stopped_on_exit":true})
        );
    }
    Ok(())
}

/// theme.dart _CustomColorSheet: the previews and palette.dart's picker.
/// What the batch form shows under its field: the error, then the count.
fn link_import_check(text: &str, attempted: bool, held: &std::collections::HashSet<String>) -> slint::ModelRc<SharedString> {
    let parsed = link_import::parse(text, held);
    let tip = if text.trim().is_empty() {
        String::new()
    } else {
        format!("将添加 {} 项，跳过 {} 项已存在", parsed.entries.len(), parsed.skipped_existing)
    };
    slint::ModelRc::new(slint::VecModel::from(vec![link_import::issue(&parsed, attempted).into(), tip.into()]))
}

/// The window as it stands, for home.dart's page transition.
fn install_window_shot(window: &AppWindow) {
    let weak = window.as_weak();
    window.on_window_shot(move || {
        weak.upgrade()
            .and_then(|w| w.window().take_snapshot().ok())
            .map(slint::Image::from_rgba8)
            .unwrap_or_default()
    });
}

fn install_theme_picker(window: &AppWindow) {
    install_window_shot(window);
    let argb = |c: u32| slint::Color::from_argb_encoded(c | 0xFF00_0000);
    let hex6 = |c: u32| SharedString::from(&theme_color::hex(c)[1..]);
    window.on_theme_hex_valid(|hex| theme_color::parse_hex(&hex).is_some());
    window.on_theme_sketch(|what, hex, style, pure_black, floating| {
        let seed = theme_color::parse_hex(&hex).unwrap_or(theme_color::DEFAULT_PRIMARY_COLOR);
        let style = theme_color::ColorStyle::from_key(&style).unwrap_or_default();
        theme_sketch::svg(&what, seed, style, pure_black, floating)
            .and_then(|text| slint::Image::load_from_svg_data(text.as_bytes()).ok())
            .unwrap_or_default()
    });
    window.set_theme_grid(slint::ModelRc::new(slint::VecModel::from(
        theme_color::palette_grid()
            .into_iter()
            .map(|c| ThemeSwatch { key: hex6(c), hex: hex6(c), fill: argb(c), selected: false, light_check: theme_color::is_dark(c) })
            .collect::<Vec<_>>(),
    )));
    window.on_theme_hsv_hex(move |h, s, v| hex6(theme_color::from_hsv(h.into(), s.into(), v.into())));
    window.on_theme_hsv_color(move |h, s, v| argb(theme_color::from_hsv(h.into(), s.into(), v.into())));
    window.on_theme_hsv_of(|hex| {
        let (h, s, v) = theme_color::parse_hex(&hex).map(theme_color::hsv_of).unwrap_or((0.0, 0.0, 0.0));
        slint::ModelRc::new(slint::VecModel::from(vec![h as f32, s as f32, v as f32]))
    });
    window.on_theme_spectrum_pick(move |x, y| hex6(theme_color::spectrum_color(x.into(), y.into())));
    window.on_theme_spectrum_at(|hex| {
        let (h, l) = theme_color::parse_hex(&hex).map(theme_color::hsl_of).unwrap_or((0.0, 0.5));
        slint::ModelRc::new(slint::VecModel::from(vec![(h / 360.0) as f32, (1.0 - l) as f32]))
    });
}

/// theme.dart's pure black, font and text scale on the window.
/// _LocaleItem: show `locale` (None is 默认, the system language) in both
/// the bundled @tr text and the text Rust supplies; returns the code shown.
fn apply_locale(window: &AppWindow, locale: Option<&str>) -> &'static str {
    let code = i18n::resolve(locale);
    i18n::select(code);
    // The bundles hold only the translations; Chinese is the source text.
    if let Err(error) = slint::select_bundled_translation(if code == "zh" { "" } else { code }) {
        eprintln!("language {code}: {error}");
    }
    let global = window.global::<I18n>();
    global.set_revision(global.get_revision() + 1);
    code
}

/// ThemeCrossFade: what the window shows, when `dark` and `appearance` are
/// about to colour it anew and it is there to be seen.
fn old_colours(window: &AppWindow, dark: bool, appearance: &appearance::Appearance) -> Option<slint::Image> {
    type Scheme = (bool, bool, Option<u32>, &'static str);
    thread_local! {
        static SHOWN: std::cell::RefCell<Option<Scheme>> = const { std::cell::RefCell::new(None) };
    }
    let scheme = (dark, dark && appearance.pure_black, appearance.primary_color, appearance.color_style.key());
    let before = SHOWN.replace(Some(scheme));
    if before.is_none_or(|before| before == scheme) || !motion::enabled() || !window.window().is_visible() {
        return None;
    }
    window.window().take_snapshot().ok().map(slint::Image::from_rgba8)
}
fn fade_colours(window: &AppWindow, picture: slint::Image) {
    window.invoke_fade_from(picture);
    let weak = window.as_weak();
    slint::Timer::single_shot(Duration::from_millis(220), move || {
        if let Some(window) = weak.upgrade() {
            window.invoke_fade_done(slint::Image::default());
        }
    });
}

fn apply_appearance(window: &AppWindow, appearance: &appearance::Appearance) {
    let global = window.global::<Appearance>();
    window.set_sidebar_blur(appearance.sidebar_blur);
    global.set_pure_black(appearance.pure_black);
    global.set_filled_prefix_icons(appearance.filled_prefix_icons);
    window.set_sidebar_expanded(appearance.sidebar_expanded);
    window.set_floating_bar(appearance.floating_bar);
    window.set_tab_fade(appearance.tab_fade);
    // genColorScheme: the chosen colour, or the system's, seeds each brightness.
    let seed = appearance.seed(platform::system_accent_color());
    let argb = |c: u32| slint::Color::from_argb_encoded(c | 0xFF00_0000);
    for dark in [false, true] {
        let a = theme_color::seeded(seed, dark, appearance.color_style);
        if appearance.filled_prefix_icons {
            let colors = theme_color::glyph_fills(seed, dark, appearance.color_style, a);
            let badges = ModelRc::new(VecModel::from(colors.map(argb).to_vec()));
            if dark {
                global.set_badges_dark(badges);
            } else {
                global.set_badges_light(badges);
            }
        }
        let s = theme_color::surfaces(seed, dark, appearance.color_style, appearance.pure_black);
        if dark {
            global.set_page_dark(argb(s.page));
            global.set_card_dark(argb(s.card));
            global.set_side_dark(argb(s.side));
            global.set_border_dark(argb(s.border));
            global.set_text_dark(argb(s.text));
            global.set_muted_dark(argb(s.muted));
        } else {
            global.set_page_light(argb(s.page));
            global.set_card_light(argb(s.card));
            global.set_side_light(argb(s.side));
            global.set_border_light(argb(s.border));
            global.set_text_light(argb(s.text));
            global.set_muted_light(argb(s.muted));
        }
        if dark {
            global.set_accent_dark(argb(a.primary));
            global.set_on_accent_dark(argb(a.on_primary));
            global.set_container_dark(argb(a.primary_container));
        } else {
            global.set_accent_light(argb(a.primary));
            global.set_on_accent_light(argb(a.on_primary));
            global.set_container_light(argb(a.primary_container));
        }
    }
    window.set_theme_colors(slint::ModelRc::new(slint::VecModel::from(
        std::iter::once(None)
            .chain(appearance.primary_colors.iter().copied().map(Some))
            .map(|c| ThemeSwatch {
                key: c.map(theme_color::hex).unwrap_or_default().into(),
                hex: theme_color::hex(c.or(platform::system_accent_color()).unwrap_or(theme_color::DEFAULT_PRIMARY_COLOR))[1..].into(),
                fill: argb(c.or(platform::system_accent_color()).unwrap_or(theme_color::DEFAULT_PRIMARY_COLOR)),
                selected: c == appearance.primary_color,
                light_check: theme_color::is_dark(c.or(platform::system_accent_color()).unwrap_or(theme_color::DEFAULT_PRIMARY_COLOR)),
            })
            .collect::<Vec<_>>(),
    )));
    window.set_theme_color_style(appearance.color_style.key().into());
    window.set_theme_color_style_label(appearance.color_style.label().into());
    window.set_theme_colors_default(appearance.colors_are_default());
    window.set_theme_add_hex(theme_color::hex(seed)[1..].into());
    global.set_text_scale(appearance.effective_scale(platform::system_text_scale()) as f32);
    window.set_font_family(appearance.font_family.clone().unwrap_or_default().into());
    window.set_text_scale_custom(appearance.text_scale_enable);
    window.set_text_scale_value(appearance.text_scale as f32);
}
