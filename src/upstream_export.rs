//! FlClash `providers/actions/backup.dart:_createArchive` and
//! `common/backup.dart:writeBackupArchive` in reverse of
//! [super::upstream_backup]: a ZIP of `config.json`, a v26 drift database
//! `database.sqlite` and the files the rows name at their data-directory
//! paths, which upstream FlClash v0.9.5 restores as its own backup.
//!
//! The schema is `lib/database/generated/database.g.dart` at the reference
//! (every table, column, constraint and index), so drift opens it without a
//! migration. Ids are assigned afresh per table; order keys are
//! `common/indexing.dart` keys.
//!
//! Adaptations: this program's own state that upstream has no place for
//! (icon sets, request-page and dashboard preferences, the free-form app
//! override YAML beyond upstream's override pages) is left out and named in
//! the notes; machine-local values (ports, language, window, DAV account)
//! are left for upstream's defaults or current values.
use super::upstream_backup::{md5_hex, SCHEMA_VERSION};
use crate::store::{Settings, Store};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value as Json};
use serde_yaml::Value;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

/// database.g.dart's tables and indexes at schema 26.
pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS "profiles" ("id" INTEGER NOT NULL, "type" TEXT NOT NULL, "label" TEXT NOT NULL, "current_group_name" TEXT, "url" TEXT NOT NULL, "age_secret_key" TEXT, "last_update_date" INTEGER, "extend_type" TEXT NOT NULL, "script_id" INTEGER, "match_target" TEXT, "exit_targets" TEXT, "auto_update_duration_millis" INTEGER NOT NULL, "subscription_info" TEXT, "auto_update" INTEGER NOT NULL CHECK ("auto_update" IN (0, 1)), "trust_inbounds" INTEGER NOT NULL DEFAULT 0 CHECK ("trust_inbounds" IN (0, 1)), "selected_map" TEXT NOT NULL, "unfold_set" TEXT NOT NULL, "order" INTEGER, "overrides" TEXT, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "scripts" ("id" INTEGER NOT NULL, "label" TEXT NOT NULL, "last_update_time" INTEGER NOT NULL, "url" TEXT, "order" INTEGER, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "rules" ("id" INTEGER NOT NULL, "profile_id" INTEGER REFERENCES profiles (id) ON DELETE CASCADE, "rule_action" TEXT NOT NULL, "content" TEXT, "rule_target" TEXT, "rule_provider" TEXT, "sub_rule" TEXT, "no_resolve" INTEGER NOT NULL CHECK ("no_resolve" IN (0, 1)) DEFAULT 0, "src" INTEGER NOT NULL CHECK ("src" IN (0, 1)) DEFAULT 0, "order" TEXT, "custom_exit" INTEGER NOT NULL CHECK ("custom_exit" IN (0, 1)) DEFAULT 0, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "disabled_rules" ("profile_id" INTEGER NOT NULL REFERENCES profiles (id) ON DELETE CASCADE, "rule_id" INTEGER NOT NULL REFERENCES rules (id) ON DELETE CASCADE, PRIMARY KEY ("profile_id", "rule_id"));
CREATE TABLE IF NOT EXISTS "proxy_groups" ("id" INTEGER NOT NULL, "profile_id" INTEGER NOT NULL REFERENCES profiles (id) ON DELETE CASCADE, "name" TEXT NOT NULL, "type" TEXT NOT NULL, "proxies" TEXT, "use" TEXT, "definition" TEXT NOT NULL DEFAULT '{}', "order" TEXT, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "icon_records" ("url" TEXT NOT NULL, "last_accessed" INTEGER NOT NULL, PRIMARY KEY ("url"));
CREATE TABLE IF NOT EXISTS "icon_sets" ("id" INTEGER NOT NULL, "name" TEXT NOT NULL, "url" TEXT NOT NULL, "icons" TEXT NOT NULL, "last_update_time" INTEGER, "order" INTEGER, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "clash_providers" ("id" INTEGER NOT NULL, "kind" TEXT NOT NULL, "label" TEXT NOT NULL, "url" TEXT NOT NULL, "behavior" TEXT, "format" TEXT, "order" INTEGER, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "custom_proxies" ("id" INTEGER NOT NULL, "definition" TEXT NOT NULL, "order" TEXT, "empty_options" TEXT, PRIMARY KEY ("id"));
CREATE TABLE IF NOT EXISTS "proxy_dialers" ("profile_id" INTEGER NOT NULL REFERENCES profiles (id) ON DELETE CASCADE, "proxy_id" INTEGER NOT NULL REFERENCES custom_proxies (id) ON DELETE CASCADE, "target" TEXT NOT NULL, PRIMARY KEY ("profile_id", "proxy_id"));
CREATE TABLE IF NOT EXISTS "ip_qualities" ("ip" TEXT NOT NULL, "quality" TEXT NOT NULL, "checked_at" INTEGER NOT NULL, PRIMARY KEY ("ip"));
CREATE TABLE IF NOT EXISTS "mitm_modules" ("id" INTEGER NOT NULL, "name" TEXT NOT NULL, "description" TEXT NOT NULL DEFAULT '', "url" TEXT, "enabled" INTEGER NOT NULL CHECK ("enabled" IN (0, 1)) DEFAULT 1, "order" INTEGER, "arguments" TEXT NOT NULL DEFAULT '{}', "resources" TEXT NOT NULL DEFAULT '{}', "system" TEXT, "scripts" INTEGER NOT NULL DEFAULT 0, "asks_consent" INTEGER NOT NULL CHECK ("asks_consent" IN (0, 1)) DEFAULT 0, "accepted" INTEGER CHECK ("accepted" IN (0, 1)), "last_update_time" INTEGER NOT NULL, PRIMARY KEY ("id"));
CREATE INDEX idx_rule_target ON rules (rule_target);
CREATE INDEX idx_rules_profile_order ON rules (profile_id, "order");
CREATE INDEX idx_proxy_groups_profile_order ON proxy_groups (profile_id, "order");
CREATE INDEX last_accessed_url ON icon_records (last_accessed, url);
"#;

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// indexing.dart: the `index`-th key after `a0` (a0 … az, b00 … bzz, …),
/// as generateKeyBetween(previous, null) hands them out.
pub fn order_key(index: usize) -> String {
    let mut width = 1;
    let mut rest = index;
    let mut span = DIGITS.len();
    while rest >= span {
        rest -= span;
        width += 1;
        span *= DIGITS.len();
    }
    let mut digits = vec![b'0'; width];
    for slot in digits.iter_mut().rev() {
        *slot = DIGITS[rest % DIGITS.len()];
        rest /= DIGITS.len();
    }
    format!("{}{}", (b'a' + width as u8 - 1) as char, String::from_utf8(digits).unwrap())
}

fn to_json(value: &Value) -> Json {
    serde_json::to_value(value).unwrap_or(Json::Null)
}

/// Rule.toCompanion: the enum name, the content (the rule set in
/// rule_provider, none for MATCH) and the target (sub_rule for SUB-RULE).
fn insert_rule(db: &Connection, id: i64, profile: Option<i64>, rule: &crate::configuration::Rule, order: usize) -> Result<()> {
    let action = rule.action.replace('-', "_");
    let (content, provider) = match rule.action.as_str() {
        "MATCH" => (None, None),
        "RULE-SET" => (None, Some(rule.content.clone())),
        _ => (Some(rule.content.clone()).filter(|c| !c.is_empty()), None),
    };
    let (target, sub_rule) = if rule.action == "SUB-RULE" { (None, Some(rule.target.clone())) } else { (Some(rule.target.clone()), None) };
    db.execute(
        r#"INSERT INTO rules (id, profile_id, rule_action, content, rule_target, rule_provider, sub_rule, no_resolve, src, "order", custom_exit)
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"#,
        params![id, profile, action, content, target, provider, sub_rule, rule.no_resolve, rule.src, order_key(order), rule.custom_exit],
    )?;
    Ok(())
}

/// A section's override keys: its top-level keys, and the inner paths of
/// fallback-filter / sniff (DnsOverrideKey / SnifferOverrideKey paths).
fn override_section(section: &Value, nested: &str) -> (Json, Vec<String>) {
    let json = to_json(section);
    let mut keys = Vec::new();
    if let Some(map) = json.as_object() {
        for (key, value) in map {
            match value.as_object().filter(|_| key == nested) {
                Some(inner) => keys.extend(inner.keys().map(|k| format!("{key}.{k}"))),
                None => keys.push(key.clone()),
            }
        }
    }
    (json, keys)
}

/// ProxyGroup.toCompanion: the columns, and every other key as the
/// definition's options.
const GROUP_COLUMNS: [&str; 4] = ["name", "type", "proxies", "use"];

// config.g.dart decodes these as enums, while the local view also accepts
// empty strings for the initial segment, order and comparison.
fn requests_view(view: &crate::request_view::Preferences) -> Json {
    let segment = match view.segment.as_str() {
        "http" | "dns" => view.segment.as_str(),
        _ => "connections",
    };
    let mut filters = view.filters.clone();
    for filter in filters.values_mut() {
        filter.order = filter.order().into();
        for condition in &mut filter.conditions {
            if condition.matching != "equals" {
                condition.matching = "contains".into();
            }
        }
        filter.facets.retain(|facet| matches!(facet.kind.as_str(),
            "network" | "rule" | "mitm" | "app" | "proxy" | "level" | "type" | "initiator" | "cache" | "rcode"));
    }
    json!({ "segment": segment, "filters": filters })
}

/// The inverse of `upstream_backup::apply_config`: the settings upstream
/// shares with this program, in models/config.dart's names.
fn config_json(settings: &Settings, overrides: &Value, current: Option<i64>) -> Json {
    let s = settings;
    let icon = match s.proxy_icon.as_str() {
        "纯图标" => "plain",
        "隐藏" => "hidden",
        _ => "filled",
    };
    let size = |v: &str| match v {
        "宽松" => "loose",
        "紧凑" => "compact",
        _ => "standard",
    };
    let a = &s.appearance;
    let n = &s.network;
    let mut widths = Map::new();
    for (id, local) in super::upstream_backup::RECORD_TABLES {
        if let Some(columns) = s.dashboard_view.widths.get(local) {
            widths.insert(id.into(), json!(columns));
        }
    }
    let mut patch = Map::new();
    for key in ["allow-lan", "log-level", "find-process-mode", "geo-auto-update", "geo-update-interval", "geox-url"] {
        if let Some(v) = overrides.get(key) {
            patch.insert(key.into(), to_json(v));
        }
    }
    let mut general = Vec::new();
    for key in crate::override_form::GENERAL.keys {
        if let Some(v) = overrides.get(key.path) {
            patch.insert(key.path.into(), to_json(v));
            general.push(Json::String(key.path.into()));
        }
    }
    patch.insert("general-override-keys".into(), Json::Array(general));
    let (dns, dns_keys) = overrides.get("dns").map(|d| override_section(d, "fallback-filter")).unwrap_or((json!({}), Vec::new()));
    patch.insert("dns".into(), dns);
    patch.insert("dns-override-keys".into(), dns_keys.into());
    let (tun, tun_keys) = overrides.get("tun").map(|t| override_section(t, "")).unwrap_or((json!({}), Vec::new()));
    patch.insert("tun-override".into(), tun);
    patch.insert("tun-override-keys".into(), tun_keys.into());
    patch.insert("tun".into(), json!({ "stack": n.stack }));
    patch.insert("interface-name-mode".into(), n.interface_name_mode.clone().into());
    patch.insert("interface-name".into(), n.interface_name.clone().into());
    patch.insert("keep-alive-interval".into(), n.keep_alive_interval.into());
    patch.insert("keep-alive-idle".into(), n.keep_alive_idle.into());
    patch.insert("disable-keep-alive".into(), n.disable_keep_alive.into());
    patch.insert("hosts".into(), Json::Object(s.hosts.iter().map(|(k, v)| (k.clone(), Json::String(v.clone()))).collect()));
    patch.insert("global-ua".into(), s.requests.global_ua.clone().into());
    json!({
        "version": 1,
        "currentProfileId": current,
        "appSettingProps": {
            "onlyStatisticsProxy": s.only_statistics_proxy,
            "silentLaunch": s.silent_launch,
            "autoRun": s.auto_run_enabled(),
            "openLogs": s.open_logs,
            "sidebarExpanded": a.sidebar_expanded,
            "floatingNavigationBar": a.floating_bar,
            "tabAnimation": if a.tab_fade { "fade" } else { "slide" },
            "minimizeOnExit": s.close_to_tray,
            "restoreStrategy": s.restore_strategy,
            "autoCheckUpdate": s.auto_check_update,
            "updateChannel": s.update_channel,
            "developerMode": s.developer_mode,
            "trafficStatistics": s.traffic_statistics,
            "usagePeriod": s.usage_period,
            "locale": s.locale,
            "closeConnections": s.proxy_behavior.close_connections,
            "delayTestTimeout": s.proxy_behavior.delay_timeout,
            "checkCertificate": s.requests.check_certificate,
            "userAgents": s.requests.user_agents,
            "filters": s.config_resources.filters,
            "requestsView": requests_view(&s.request_view),
            "tableColumnWidths": widths,
            "serviceOrder": s.dashboard_view.service_order,
            "disabledServices": s.dashboard_view.disabled_services,
            "hideIp": s.dashboard_view.hide_ip,
            "dashboardWidgets": s.dashboard_view.cards.names(),
            "dashboardSlots": s.dashboard_view.slots.names(),
            "memoryTrend": s.dashboard_view.memory_trend,
            "statusCardStyle": if s.dashboard_view.status_classic { "classic" } else { "bloom" },
            "statusCardExitAddress": !s.dashboard_view.status_no_exit,
        },
        "themeProps": {
            "primaryColor": a.primary_color,
            "primaryColors": a.primary_colors,
            "themeMode": s.theme_mode.clone().unwrap_or_else(|| if s.dark { "dark" } else { "light" }.into()),
            "colorStyle": a.color_style.key(),
            "sidebarBlur": a.sidebar_blur,
            "pureBlack": a.pure_black,
            "filledPrefixIcons": a.filled_prefix_icons,
            "textScale": { "enable": a.text_scale_enable, "scale": a.text_scale },
            "systemFontFamily": a.font_family,
        },
        "proxiesStyleProps": {
            "type": if s.proxy_layout == "标签页" { "tab" } else { "list" },
            "sortType": match s.proxy_sort.as_str() { "延迟" => "delay", "名称" => "name", _ => "none" },
            "layout": match s.proxy_density.as_str() { "宽松" => "loose", "紧凑" => "tight", _ => "standard" },
            "iconStyle": icon,
            "cardType": size(&s.proxy_card),
            "hideTimeoutProxies": s.hide_timeouts,
        },
        "networkProps": {
            "bypassDomain": n.bypass_domain,
            "pacMode": n.pac_mode,
            "pacScript": n.pac_script,
            "bypassPrivateRoute": n.bypass_private_route,
            "systemProxy": n.system_proxy,
            "appendSystemDns": s.append_system_dns,
            "authentication": { "enable": n.authentication.enable, "username": n.authentication.username, "password": n.authentication.password },
        },
        // _$TailscaleToJson: the auth key travels in the clear, as upstream.
        "tailscale": {
            "enable": s.tailscale.enable,
            "hostname": s.tailscale.hostname,
            "authKey": s.tailscale.auth_key,
            "controlUrl": s.tailscale.control_url,
            "ephemeral": s.tailscale.ephemeral,
            "acceptRoutes": s.tailscale.accept_routes,
            "exitNode": s.tailscale.exit_node,
            "exitNodeAllowLanAccess": s.tailscale.exit_node_allow_lan_access,
            "inbound": {"tcp": s.tailscale.inbound.tcp, "udp": s.tailscale.inbound.udp},
        },
        "hotKeyActions": s.hotkeys,
        "excludeSSIDs": s.exclude_ssids,
        "patchClashConfig": Json::Object(patch),
    })
}

/// Writes an upstream-format backup to `destination` (a new file) and
/// returns what it could not carry.
pub fn export(store: &Store, settings: &Settings, destination: &Path) -> Result<Vec<String>> {
    if destination.exists() {
        bail!("备份文件已存在，请选择新文件名，避免覆盖已有备份");
    }
    let scratch = store.dir.join("tmp");
    std::fs::create_dir_all(&scratch)?;
    let db_path = scratch.join(format!(
        "upstream-export-{}.sqlite",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()
    ));
    struct Remove<'a>(&'a Path);
    impl Drop for Remove<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _remove = Remove(&db_path);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut notes = Vec::new();
    let resources = &settings.config_resources;
    let overrides = crate::tools::parse_overrides(&crate::tools::overrides(store)?)?;
    let mut current = None;
    {
        let mut db = Connection::open(&db_path)?;
        db.execute_batch(SCHEMA)?;
        db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        let tx = db.transaction()?;

        // custom_proxies: the shared nodes.
        let mut node_ids = HashMap::<String, i64>::new();
        for (index, node) in resources.local_proxies.iter().enumerate() {
            let id = index as i64 + 1;
            if let Some(name) = node["name"].as_str() {
                node_ids.insert(name.into(), id);
            }
            tx.execute(
                r#"INSERT INTO custom_proxies (id, definition, "order") VALUES (?1, ?2, ?3)"#,
                params![id, to_json(node).to_string(), order_key(index)],
            )?;
        }

        // scripts/{id}.js.
        let mut script_ids = HashMap::<&str, i64>::new();
        for (index, script) in resources.scripts.iter().enumerate() {
            let id = index as i64 + 1;
            script_ids.insert(&script.id, id);
            tx.execute(
                r#"INSERT INTO scripts (id, label, last_update_time, url, "order") VALUES (?1, ?2, ?3, ?4, ?5)"#,
                params![id, script.name, script.last_update as i64, Some(&script.url).filter(|u| !u.is_empty()), index as i64],
            )?;
            files.push((format!("scripts/{id}.js"), script.content.as_bytes().to_vec()));
        }

        // clash_providers: a local set's content at providers/rules/md5("$id@$url").
        for (index, set) in resources.rule_providers.iter().enumerate() {
            let id = index as i64 + 1;
            tx.execute(
                r#"INSERT INTO clash_providers (id, kind, label, url, behavior, format, "order") VALUES (?1, 'rule', ?2, ?3, ?4, ?5, ?6)"#,
                params![id, set.label, set.url, set.behavior, set.format, index as i64],
            )?;
            if !set.is_remote() {
                if let Ok(bytes) = std::fs::read(set.path(&store.dir)) {
                    files.push((format!("providers/rules/{}", md5_hex(format!("{id}@{}", set.url).as_bytes())), bytes));
                }
            }
        }

        // rules: the global ones first, then each profile's.
        let mut rule_id = 0i64;
        let mut global_ids = HashMap::<&str, i64>::new();
        for (index, rule) in resources.rules.iter().enumerate() {
            rule_id += 1;
            global_ids.insert(&rule.id, rule_id);
            insert_rule(&tx, rule_id, None, rule, index)?;
        }

        let mut group_id = 0i64;
        let mut lost_keys = 0usize;
        let mut lost_rules = 0usize;
        for (index, profile) in store.profiles()?.iter().enumerate() {
            let id = index as i64 + 1;
            if profile.id == settings.active_profile {
                current = Some(id);
            }
            let raw = crate::profile_ops::raw(store, &profile.id)?;
            let kind = if profile.custom {
                "custom"
            } else if profile.source.is_empty() {
                "file"
            } else {
                "url"
            };
            let extension = &profile.extension;
            tx.execute(
                r#"INSERT INTO profiles (id, type, label, current_group_name, url, age_secret_key, last_update_date, extend_type, script_id, match_target,
                     exit_targets, auto_update_duration_millis, subscription_info, auto_update, selected_map, unfold_set, "order", overrides, trust_inbounds)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"#,
                params![
                    id,
                    kind,
                    profile.name,
                    Some(&profile.current_group_name).filter(|g| !g.is_empty()),
                    if kind == "url" { profile.source.as_str() } else { "" },
                    Some(&profile.age_secret_key).filter(|k| !k.is_empty()),
                    profile.last_update.map(|s| s as i64),
                    extension.mode,
                    script_ids.get(extension.script_id.as_str()),
                    serde_json::to_string(&extension.exit_targets)?,
                    (profile.update_minutes as i64).saturating_mul(60_000),
                    profile.subscription.as_ref().map(serde_json::to_string).transpose()?,
                    profile.auto_update && kind == "url",
                    serde_json::to_string(&profile.selected_map)?,
                    serde_json::to_string(&profile.unfold_set)?,
                    index as i64,
                    Option::<String>::None,
                    profile.trust_inbounds && kind == "url",
                ],
            )?;
            let mut profile_overrides = Map::new();
            if profile.custom {
                let y = crate::store::validate_profile(&raw)?;
                for (key, value) in y.as_mapping().into_iter().flatten() {
                    let key = key.as_str().unwrap_or_default();
                    match key {
                        "proxy-groups" => {
                            for (position, group) in value.as_sequence().into_iter().flatten().enumerate() {
                                group_id += 1;
                                let text = |k: &str| group.get(k).map(to_json);
                                let options: Map<String, Json> = to_json(group)
                                    .as_object()
                                    .into_iter()
                                    .flatten()
                                    .filter(|(k, _)| !GROUP_COLUMNS.contains(&k.as_str()))
                                    .map(|(k, v)| (k.clone(), v.clone()))
                                    .collect();
                                tx.execute(
                                    r#"INSERT INTO proxy_groups (id, profile_id, name, type, proxies, use, definition, "order") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"#,
                                    params![
                                        group_id,
                                        id,
                                        group["name"].as_str().unwrap_or_default(),
                                        group["type"].as_str().unwrap_or("select"),
                                        text("proxies").map(|v| v.to_string()),
                                        text("use").map(|v| v.to_string()),
                                        Json::Object(options).to_string(),
                                        order_key(position),
                                    ],
                                )?;
                            }
                        }
                        "rules" => {
                            for (position, line) in value.as_sequence().into_iter().flatten().enumerate() {
                                match line.as_str().map(crate::configuration::Rule::parse) {
                                    Some(Ok(rule)) => {
                                        rule_id += 1;
                                        insert_rule(&tx, rule_id, Some(id), &rule, position)?;
                                    }
                                    _ => lost_rules += 1,
                                }
                            }
                        }
                        "dns" | "ntp" | "sniffer" | "tun" => {
                            let (section, keys) = override_section(value, if key == "dns" { "fallback-filter" } else { "sniff" });
                            profile_overrides.insert(key.into(), section);
                            profile_overrides.insert(format!("{key}-override-keys"), keys.into());
                        }
                        "proxy-providers" => {
                            profile_overrides.insert(key.into(), to_json(value));
                        }
                        "proxies" if value.as_sequence().is_none_or(|s| s.is_empty()) => {}
                        _ => lost_keys += 1,
                    }
                }
                for (node, target) in &profile.proxy_dialers {
                    if let Some(proxy) = node_ids.get(node) {
                        tx.execute("INSERT INTO proxy_dialers (profile_id, proxy_id, target) VALUES (?1, ?2, ?3)", params![id, proxy, target])?;
                    }
                }
            } else {
                // create_backup's sanitising: no controller or secret travels.
                let mut y = crate::store::validate_profile(&raw)?;
                if let Some(map) = y.as_mapping_mut() {
                    for key in ["secret", "external-controller", "external-controller-tls", "external-controller-unix", "external-controller-pipe"] {
                        map.remove(Value::String(key.into()));
                    }
                }
                files.push((format!("profiles/{id}.yaml"), serde_yaml::to_string(&y)?.into_bytes()));
                for (position, rule) in profile.extension.rules.iter().enumerate() {
                    rule_id += 1;
                    insert_rule(&tx, rule_id, Some(id), rule, position)?;
                }
            }
            // ProfileOverrides.tailscaleDialerProxy, for both kinds.
            if let Some(proxy) = &profile.tailscale_dialer_proxy {
                profile_overrides.insert("tailscale-dialer-proxy".into(), proxy.clone().into());
            }
            if !profile_overrides.is_empty() {
                tx.execute("UPDATE profiles SET overrides = ?1 WHERE id = ?2", params![Json::Object(profile_overrides).to_string(), id])?;
            }
            for global in &extension.disabled_global {
                if let Some(rule) = global_ids.get(global.as_str()) {
                    tx.execute("INSERT OR IGNORE INTO disabled_rules (profile_id, rule_id) VALUES (?1, ?2)", params![id, rule])?;
                }
            }
        }
        if lost_rules > 0 {
            notes.push(format!("{lost_rules} 条自定义配置规则无法识别，未导出"));
        }
        if lost_keys > 0 {
            notes.push(format!("自定义配置中 {lost_keys} 项原版没有对应的设置，未导出"));
        }

        // mitm_modules with a local module's text and attachments.
        if let Some(saved) = crate::mitm::backup::capture(&store.dir, crate::tools::MAX_ARCHIVE as usize / 2)? {
            for (index, module) in saved.modules.iter().enumerate() {
                let updated = chrono::DateTime::parse_from_rfc3339(&module.last_update_time).map(|t| t.timestamp()).unwrap_or(0);
                tx.execute(
                    r#"INSERT INTO mitm_modules (id, name, description, url, enabled, "order", arguments, resources, system, scripts, asks_consent, accepted, last_update_time)
                       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"#,
                    params![
                        module.id,
                        module.name,
                        module.description,
                        module.url,
                        module.enabled,
                        index as i64,
                        serde_json::to_string(&module.arguments)?,
                        serde_json::to_string(&module.resources)?,
                        module.system,
                        module.scripts as i64,
                        module.asks_consent,
                        module.accepted,
                        updated,
                    ],
                )?;
                if let Some(body) = saved.bodies.get(&module.id.to_string()) {
                    files.push((format!("mitm/modules/{}.txt", module.id), body.clone().into_bytes()));
                }
            }
            for (name, encoded) in &saved.attachments {
                files.push((format!("mitm/resources/{name}"), crate::mitm::base64::decode(encoded)));
            }
        }
        tx.commit()?;
    }
    let mut config = config_json(settings, &overrides, current);
    // Config.davProps, its password masked as common.dart does.
    if let Some(dav) = &settings.dav {
        config["davProps"] = json!({
            "uri": dav.uri,
            "user": dav.user,
            "password": crate::webdav::encode_password(&dav.password),
            "fileName": dav.file_name,
        });
    }
    let leftover = overrides
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(k, _)| k.as_str())
        .filter(|k| {
            !["allow-lan", "log-level", "find-process-mode", "geo-auto-update", "geo-update-interval", "geox-url", "dns", "tun"].contains(k)
                && !crate::override_form::GENERAL.keys.iter().any(|key| key.path == *k)
        })
        .count();
    if leftover > 0 {
        notes.push(format!("全局覆写中 {leftover} 项原版没有对应的设置，未导出"));
    }
    if !crate::icon_sets::IconSets::load(&store.dir).sets.is_empty() {
        notes.push("图标集不随原版备份导出".into());
    }

    if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(destination)?;
    let result = (|| -> Result<()> {
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("config.json", options)?;
        zip.write_all(serde_json::to_string(&config)?.as_bytes())?;
        zip.start_file("database.sqlite", options)?;
        zip.write_all(&std::fs::read(&db_path).context("无法读取导出的数据库")?)?;
        for (name, bytes) in &files {
            zip.start_file(name.as_str(), options)?;
            zip.write_all(bytes)?;
        }
        zip.finish()?.sync_all()?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(destination);
        return Err(error);
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::Rule;
    use std::io::Read;

    #[test]
    fn order_keys_follow_indexing_dart() {
        assert_eq!(order_key(0), "a0");
        assert_eq!(order_key(61), "az");
        assert_eq!(order_key(62), "b00");
        assert_eq!(order_key(63), "b01");
        assert!((0..5000).map(order_key).collect::<Vec<_>>().windows(2).all(|w| w[0] < w[1]));
    }

    /// A store with what an upstream backup carries, exported and read back
    /// by the upstream restore path.
    #[test]
    fn request_export_uses_valid_upstream_enums_for_local_defaults() {
        let view = serde_json::from_value(json!({"filters":{"connections":{
            "conditions":[{"field":"host","value":"example.invalid"}],
            "facets":[{"kind":"unknown","value":"unused"}]
        }}})).unwrap();
        let exported = requests_view(&view);
        assert_eq!(exported["segment"], "connections");
        let filter = &exported["filters"]["connections"];
        assert_eq!(filter["order"], "time");
        assert_eq!(filter["conditions"][0]["match"], "contains");
        assert_eq!(filter["facets"], json!([]));
    }

    #[test]
    fn exports_what_the_upstream_restore_reads_back() {
        let source = crate::profile_ops::tests::Fixture::new();
        let store = &source.0;
        let mut settings = Settings::default();
        settings.appearance.sidebar_blur = true;
        settings.appearance.filled_prefix_icons = true;
        settings.dashboard_view.widths.entry("live".into()).or_default().insert("target".into(), 144.5);
        settings.dashboard_view.widths.entry("logs".into()).or_default().insert("level".into(), 80.0);
        settings.request_view.segment = "http".into();
        settings.request_view.style = "表格".into();
        settings.request_view.filters = serde_json::from_value(json!({
            "connections":{"order":"total","conditions":[{"field":"host","value":"example.invalid","match":"equals"}]},
            "dns":{"order":"time","facets":[{"kind":"type","value":"AAAA"}]}
        })).unwrap();
        settings.dav = Some(crate::webdav::Dav { uri: "https://dav.invalid/x".into(), user: "me".into(), password: "fixture-pass".into(), file_name: "b.zip".into() });
        let resources = &mut settings.config_resources;
        resources.local_proxies.push(std::sync::Arc::new(
            serde_yaml::from_str("{name: node-a, type: ss, server: a.invalid, port: 443, cipher: aes-128-gcm, password: fixture}").unwrap(),
        ));
        resources.scripts.push(crate::configuration::Script {
            id: "s1".into(),
            name: "tweak".into(),
            content: std::sync::Arc::new("function main(config) { return config }".into()),
            last_update: 1_700_000_000,
            ..Default::default()
        });
        let global = Rule::parse("DOMAIN-SUFFIX,global.invalid,DIRECT").unwrap();
        resources.rules.push(global.clone());
        let set = crate::rule_sets::RuleProvider {
            id: "set1".into(),
            label: "ads".into(),
            url: String::new(),
            behavior: "domain".into(),
            format: "text".into(),
            last_update: 0,
        };
        std::fs::create_dir_all(set.path(&store.dir).parent().unwrap()).unwrap();
        std::fs::write(set.path(&store.dir), "example.invalid\n").unwrap();
        resources.rule_providers.push(set);
        resources.filters.push(crate::filters::Filter { label: "HK only".into(), regex: "港".into() });

        let mut sub = crate::store::Profile { id: "100".into(), name: "Sub".into(), source: "https://sub.invalid/a".into(), ..Default::default() };
        sub.extension.script_id = "s1".into();
        sub.extension.rules.push(Rule::parse("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve").unwrap());
        sub.extension.disabled_global.insert(global.id.clone());
        sub.extension.exit_targets.insert("AI".into(), "Proxy".into());
        sub.extension.sync_mode();
        sub.selected_map.insert("Proxy".into(), "HK".into());
        let mut mine = crate::store::Profile { id: "200".into(), name: "Mine".into(), custom: true, ..Default::default() };
        mine.proxy_dialers.insert("node-a".into(), "Chain".into());
        mine.tailscale_dialer_proxy = Some("Chain".into());
        std::fs::write(
            store.dir.join("profiles/100.yaml"),
            "proxies: [{name: HK, type: direct}]\nproxy-groups: [{name: Proxy, type: select, proxies: [HK]}]\nrules: ['MATCH,Proxy']\nsecret: never-export\n",
        )
        .unwrap();
        std::fs::write(
            store.dir.join("profiles/200.yaml"),
            "proxies: []\nproxy-groups:\n- {name: Main, type: select, proxies: [node-a, Chain], default-selected: node-a}\n- {name: Chain, type: url-test, proxies: [DIRECT], tolerance: 50}\nrules: ['RULE-SET,ads,Main', 'MATCH,Main']\ndns: {nameserver: [223.5.5.5], fallback-filter: {geoip: false}}\n",
        )
        .unwrap();
        store.write("profiles.json", &serde_json::to_vec(&vec![sub, mine]).unwrap()).unwrap();
        settings.active_profile = "200".into();
        settings.theme_mode = Some("dark".into());
        settings.dark = true;
        settings.proxy_layout = "标签页".into();
        settings.dashboard_view.cards = crate::dashboard_list::Cards::read(&Some(vec!["memoryInfo".into(), "currentOutbound".into()]));
        settings.hosts = vec![("a.invalid".into(), "1.2.3.4".into())];
        settings.network.stack = "gvisor".into();
        settings.tailscale = crate::tailscale::Tailscale {
            enable: true,
            hostname: "desk".into(),
            auth_key: "tskey-fixture".into(),
            exit_node: "100.64.0.9".into(),
            inbound: crate::tailscale::Inbound { tcp: vec![22], udp: vec![53] },
            ..Default::default()
        };
        crate::tools::save_overrides(store, "allow-lan: true\nipv6: true\ndns: {nameserver: [1.1.1.1]}\ntun: {mtu: 1500}\nfoo: 1\n").unwrap();
        let attachment = b"console.log(1)".to_vec();
        let attachment_name = crate::mitm::modules::resource_name("a.js", &attachment);
        let module = crate::mitm::modules::Module {
            id: 7,
            name: "Local".into(),
            resources: [("a.js".to_string(), attachment_name.clone())].into(),
            last_update_time: "2023-11-14T22:13:20+00:00".into(),
            ..Default::default()
        };
        let saved = crate::mitm::backup::Saved {
            modules: vec![module],
            bodies: [("7".to_string(), "#!name=Local\n[MITM]\nhostname = %APPEND% a.invalid\n".to_string())].into(),
            attachments: [(attachment_name.clone(), crate::mitm::base64::encode(&attachment))].into(),
        };
        saved.install(&store.dir, false).unwrap().commit();

        let archive = store.dir.join("upstream-export.zip");
        let notes = export(store, &settings, &archive).unwrap();
        assert_eq!(notes, ["全局覆写中 1 项原版没有对应的设置，未导出"]);
        assert!(export(store, &settings, &archive).is_err(), "an existing file is never overwritten");
        assert!(!store.dir.join("tmp").read_dir().unwrap().any(|_| true), "the database copy is removed");
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
        let mut database = Vec::new();
        zip.by_name("database.sqlite").unwrap().read_to_end(&mut database).unwrap();
        assert_eq!(i32::from_be_bytes(database[60..64].try_into().unwrap()), 26);
        let mut profile_file = String::new();
        zip.by_name("profiles/1.yaml").unwrap().read_to_string(&mut profile_file).unwrap();
        assert!(!profile_file.contains("never-export"));
        let check = store.dir.join("check.sqlite");
        std::fs::write(&check, &database).unwrap();
        {
            let db = Connection::open(&check).unwrap();
            let tables: i64 = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0)).unwrap();
            assert_eq!(tables, 12);
            let action: String = db.query_row("SELECT rule_action FROM rules WHERE profile_id IS NULL", [], |r| r.get(0)).unwrap();
            assert_eq!(action, "DOMAIN_SUFFIX");
            let (kind, extend): (String, String) = db.query_row("SELECT type, extend_type FROM profiles WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert_eq!((kind.as_str(), extend.as_str()), ("url", "script"));
        }
        let mut config = String::new();
        zip.by_name("config.json").unwrap().read_to_string(&mut config).unwrap();
        let config: Json = serde_json::from_str(&config).unwrap();
        assert_eq!(config["currentProfileId"], 2);
        let app = &config["appSettingProps"];
        assert_eq!(app["tableColumnWidths"], json!({"dashboard.connections":{"target":144.5},"logs":{"level":80.0}}));
        assert_eq!(app["requestsView"]["segment"], "http");
        assert_eq!(app["requestsView"]["filters"]["connections"]["conditions"][0]["match"], "equals");
        assert!(app["requestsView"].get("style").is_none());
        assert_eq!(config["patchClashConfig"]["general-override-keys"], json!(["ipv6"]));
        drop(zip);

        let target = crate::profile_ops::tests::Fixture::new();
        let mut restored = Settings::default();
        let (count, notes) = crate::tools::restore_backup_with_notes(&target.0, &mut restored, &archive, Default::default()).unwrap();
        assert_eq!(count, 2);
        assert!(notes.is_empty(), "{notes:?}");
        assert!(restored.appearance.sidebar_blur);
        assert!(restored.appearance.filled_prefix_icons);
        assert_eq!(restored.dashboard_view.widths, settings.dashboard_view.widths);
        assert_eq!(restored.request_view.segment, settings.request_view.segment);
        assert_eq!(restored.request_view.filters, settings.request_view.filters);
        assert_eq!(restored.dashboard_view.cards, settings.dashboard_view.cards);
        assert_eq!(restored.dav, settings.dav, "davProps travel with the masked password");
        let profiles = target.0.profiles().unwrap();
        let sub = profiles.iter().find(|p| p.name == "Sub").unwrap();
        let mine = profiles.iter().find(|p| p.name == "Mine").unwrap();
        assert_eq!(restored.active_profile, mine.id);
        assert_eq!(sub.source, "https://sub.invalid/a");
        assert_eq!(sub.selected_map["Proxy"], "HK");
        assert_eq!(sub.extension.exit_targets["AI"], "Proxy");
        assert_eq!(sub.extension.rules[0].raw(), "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve");
        let r = &restored.config_resources;
        assert_eq!(r.scripts[0].content.as_str(), "function main(config) { return config }");
        assert_eq!(r.scripts.len(), 1, "{:?}", r.scripts.iter().map(|s| (&s.id, &s.name)).collect::<Vec<_>>());
        assert_eq!(sub.extension.script_id, r.scripts[0].id);
        assert!(sub.extension.disabled_global.contains(&r.rules[0].id));
        assert_eq!(r.rules[0].raw(), "DOMAIN-SUFFIX,global.invalid,DIRECT");
        assert_eq!(std::fs::read_to_string(r.rule_providers[0].path(&target.0.dir)).unwrap(), "example.invalid\n");
        assert!(r.filters.iter().any(|f| f.label == "HK only"));
        assert_eq!(mine.proxy_dialers["node-a"], "Chain");
        let y: Value = serde_yaml::from_slice(&crate::profile_ops::raw(&target.0, &mine.id).unwrap()).unwrap();
        assert_eq!(y["proxy-groups"][0]["default-selected"], "node-a");
        assert_eq!(y["proxy-groups"][1]["tolerance"], 50);
        assert_eq!(y["rules"][0], "RULE-SET,ads,Main");
        assert_eq!(y["dns"]["nameserver"][0], "223.5.5.5");
        assert_eq!(y["dns"]["fallback-filter"]["geoip"], false);
        assert_eq!(restored.theme_mode.as_deref(), Some("dark"));
        assert_eq!(restored.proxy_layout, "标签页");
        assert_eq!(restored.hosts, settings.hosts);
        assert_eq!(restored.network.stack, "gvisor");
        // Exported as upstream; a restore keeps this device's own inbound ports.
        assert_eq!(restored.tailscale, crate::tailscale::Tailscale { inbound: Default::default(), ..settings.tailscale.clone() });
        assert_eq!(mine.tailscale_dialer_proxy.as_deref(), Some("Chain"));
        assert_eq!(sub.tailscale_dialer_proxy, None);
        let overrides: Value = serde_yaml::from_str(&crate::tools::overrides(&target.0).unwrap()).unwrap();
        assert_eq!(overrides["allow-lan"], true);
        assert_eq!(overrides["ipv6"], true);
        assert_eq!(overrides["dns"]["nameserver"][0], "1.1.1.1");
        assert_eq!(overrides["tun"]["mtu"], 1500);
        let modules = crate::mitm::modules::Repository::new(&target.0.dir).unwrap().list().unwrap();
        assert_eq!(modules.len(), 1);
        let text = std::fs::read_to_string(target.0.dir.join("mitm/modules").join(modules[0].filename())).unwrap();
        assert!(text.contains("a.invalid"));
        assert_eq!(std::fs::read(target.0.dir.join("mitm/resources").join(&attachment_name)).unwrap(), attachment);
    }
}
