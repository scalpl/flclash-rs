//! FlClash `common/backup.dart` (readBackupArchive, BackupEntries) and
//! `providers/actions/backup.dart` (applyRestore): an upstream backup is a
//! ZIP of `config.json`, the drift database snapshot `database.sqlite` and
//! the files it names at their data-directory paths. This reads one into
//! this program's own [super::Backup], so the usual restore (validation,
//! fresh IDs, renames, rollback) applies to it.
//!
//! Covered: profiles (subscription / file YAML, custom profiles rebuilt from
//! proxy_groups / rules / proxy_dialers / overrides), shared nodes
//! (custom_proxies), global and added rules with the disabled ones, scripts
//! and app-level rule sets, MITM modules with their local text and
//! attachments, and config.json's app settings ([apply_config]). Left out and
//! reported: a local mrs rule set (binary, no source) and a subscription
//! profile's own DNS overrides.
use super::{Backup, SavedProfile};
use anyhow::{bail, Context, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value as Json;
use serde_yaml::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;

/// database.dart schemaVersion of the reference (v0.9.5).
pub const SCHEMA_VERSION: i32 = 26;
/// migration.dart Migration.currentVersion.
const CONFIG_VERSION: i64 = 1;
const ENTRY_LIMIT: u64 = 16 * 1024 * 1024;

pub fn is_upstream<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>) -> bool {
    archive.by_name("config.json").is_ok()
}

fn entry<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, name: &str) -> Result<Option<Vec<u8>>> {
    let Ok(file) = archive.by_name(name) else { return Ok(None) };
    let mut bytes = Vec::new();
    file.take(ENTRY_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > ENTRY_LIMIT {
        bail!("备份中的 {name} 超过 16 MiB");
    }
    Ok(Some(bytes))
}

/// The snapshot, opened read-only from a temporary copy that goes away with it.
struct Snapshot {
    connection: Option<Connection>,
    path: std::path::PathBuf,
}
impl Drop for Snapshot {
    fn drop(&mut self) {
        drop(self.connection.take());
        let _ = std::fs::remove_file(&self.path);
    }
}
impl Snapshot {
    fn db(&self) -> &Connection {
        self.connection.as_ref().unwrap()
    }
}

/// `order` is a nullable text (or integer) sort key; rows without one go last.
fn ordered(table: &str, columns: &str, filter: &str) -> String {
    format!("SELECT {columns} FROM {table} {filter} ORDER BY \"order\" IS NULL, \"order\", id")
}

fn json_or<T: serde::de::DeserializeOwned + Default>(text: Option<String>) -> T {
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn to_yaml(value: &Json) -> Value {
    serde_yaml::to_value(value).unwrap_or(Value::Null)
}

struct RuleRow {
    id: i64,
    profile: Option<i64>,
    action: String,
    content: Option<String>,
    target: Option<String>,
    provider: Option<String>,
    sub_rule: Option<String>,
    no_resolve: bool,
    src: bool,
    custom_exit: bool,
}
impl RuleRow {
    /// Rule.rawValue: the enum name with `_` as `-`, the content (the rule
    /// set for RULE-SET, none for MATCH), the target (the sub-rule for
    /// SUB-RULE) and src / no-resolve where the type takes them.
    fn raw_value(&self) -> String {
        let action = self.action.replace('_', "-");
        let content = match action.as_str() {
            "MATCH" => None,
            "RULE-SET" => self.provider.clone(),
            _ => self.content.clone(),
        };
        let target = if action == "SUB-RULE" { self.sub_rule.clone() } else { self.target.clone() };
        let params = matches!(action.as_str(), "GEOIP" | "IP-ASN" | "IP-CIDR" | "IP-CIDR6" | "IP-SUFFIX" | "RULE-SET");
        let mut parts = vec![action];
        parts.extend(content.filter(|c| !c.is_empty()));
        parts.extend(target.filter(|t| !t.is_empty()));
        if params {
            if self.src {
                parts.push("src".into());
            }
            if self.no_resolve {
                parts.push("no-resolve".into());
            }
        }
        parts.join(",")
    }
    fn rule(&self) -> Option<crate::configuration::Rule> {
        let mut rule = crate::configuration::Rule::parse(&self.raw_value()).ok()?;
        rule.id = format!("u{}", self.id);
        rule.custom_exit = self.custom_exit;
        Some(rule)
    }
}

/// ProxyGroupExt.definition, from the columns and the stored options.
fn group_definition(name: &str, kind: &str, proxies: Vec<String>, uses: Vec<String>, options: &serde_json::Map<String, Json>) -> Value {
    let text = |k: &str| options.get(k).and_then(Json::as_str).filter(|s| !s.is_empty()).map(|s| Json::String(s.into()));
    let any = |k: &str| options.get(k).filter(|v| !v.is_null()).cloned();
    let include = |k: &str| options.get(k).or_else(|| options.get("include-all")).and_then(Json::as_bool) == Some(true);
    let mut out = serde_json::Map::new();
    out.insert("name".into(), name.into());
    out.insert("type".into(), kind.into());
    if !proxies.is_empty() {
        out.insert("proxies".into(), proxies.clone().into());
    }
    if !uses.is_empty() {
        out.insert("use".into(), uses.clone().into());
        // effectiveUsePosition: only positions before the end of the list.
        if let Some(Json::Object(positions)) = options.get("use-position") {
            let kept: serde_json::Map<String, Json> = uses
                .iter()
                .filter_map(|u| {
                    let p = positions.get(u)?.as_i64()?;
                    (p < proxies.len() as i64).then(|| (u.clone(), Json::from(p.max(0))))
                })
                .collect();
            if !kept.is_empty() {
                out.insert("use-position".into(), Json::Object(kept));
            }
        }
    }
    for key in ["url", "empty-fallback", "filter", "exclude-filter", "exclude-type", "expected-status", "icon"] {
        if let Some(v) = text(key) {
            out.insert(key.into(), v);
        }
    }
    for key in ["interval", "timeout", "max-failed-times", "lazy", "disable-udp", "hidden"] {
        if let Some(v) = any(key) {
            out.insert(key.into(), v);
        }
    }
    for key in ["include-all-proxies", "include-all-providers"] {
        if include(key) {
            out.insert(key.into(), true.into());
        }
    }
    match kind {
        "url-test" | "smart" => {
            if let Some(v) = any("tolerance") {
                out.insert("tolerance".into(), v);
            }
            if let Some(v) = text("policy-priority").filter(|_| kind == "smart") {
                out.insert("policy-priority".into(), v);
            }
        }
        "select" => {
            if let Some(v) = text("default-selected") {
                out.insert("default-selected".into(), v);
            }
        }
        "load-balance" => {
            let strategy = options.get("strategy").and_then(Json::as_str);
            if let Some(s) = strategy {
                out.insert("strategy".into(), s.into());
            }
            if strategy != Some("round-robin") {
                if let Some(v) = text("hash-key") {
                    out.insert("hash-key".into(), v);
                }
            }
        }
        _ => {}
    }
    to_yaml(&Json::Object(out))
}

/// ProfileOverrides: a section keeps only the paths its override keys name
/// (`fallback-filter.geoip`, `sniff.TLS`, …).
fn overridden(section: &Json, keys: &Json) -> Option<Value> {
    let mut out = serde_json::Map::new();
    for path in keys.as_array().into_iter().flatten().filter_map(Json::as_str) {
        let mut parts = path.splitn(2, '.');
        let head = parts.next().unwrap_or_default();
        let Some(value) = section.get(head) else { continue };
        match parts.next() {
            None => {
                out.insert(head.into(), value.clone());
            }
            Some(tail) => {
                if let Some(inner) = value.get(tail) {
                    let entry = out.entry(head.to_string()).or_insert_with(|| Json::Object(Default::default()));
                    if let Some(map) = entry.as_object_mut() {
                        map.insert(tail.into(), inner.clone());
                    }
                }
            }
        }
    }
    (!out.is_empty()).then(|| to_yaml(&Json::Object(out)))
}

/// ProxyProviderOptions without nulls, empty texts and memberLayout.
fn provider_options(value: &Json) -> Value {
    fn clean(value: &Json) -> Option<Json> {
        match value {
            Json::Null => None,
            Json::String(s) if s.is_empty() => None,
            Json::Object(map) => {
                let kept: serde_json::Map<_, _> = map
                    .iter()
                    .filter(|(k, _)| k.as_str() != "memberLayout")
                    .filter_map(|(k, v)| Some((k.clone(), clean(v)?)))
                    .collect();
                (!kept.is_empty()).then_some(Json::Object(kept))
            }
            other => Some(other.clone()),
        }
    }
    to_yaml(&clean(value).unwrap_or(Json::Object(Default::default())))
}

pub fn convert<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    settings: &crate::store::Settings,
    overrides: String,
    scratch: &std::path::Path,
) -> Result<(Backup, Vec<String>)> {
    let mut config: Json = serde_json::from_slice(&entry(archive, "config.json")?.context("缺少 config.json")?)
        .context("原版备份的 config.json 损坏")?;
    if !config.is_object() {
        bail!("原版备份的 config.json 损坏");
    }
    match config.get("version") {
        None => bail!("这是原版旧版本（数据库之前）的备份，请先在原版中恢复并重新备份"),
        Some(v) => match v.as_i64() {
            Some(v) if v > CONFIG_VERSION => bail!("备份来自更新版本的原版 FlClash，暂不支持"),
            Some(0) => bail!("这是原版旧版本（数据库之前）的备份，请先在原版中恢复并重新备份"),
            Some(_) => {}
            None => bail!("原版备份的 config.json 损坏"),
        },
    }
    let database = entry(archive, "database.sqlite")?.context("原版备份缺少 database.sqlite")?;
    if database.len() < 100 || !database.starts_with(b"SQLite format 3\0") {
        bail!("原版备份的数据库损坏");
    }
    // _readSchemaVersion: user_version is the big-endian integer at byte 60.
    let schema = i32::from_be_bytes(database[60..64].try_into()?);
    if schema > SCHEMA_VERSION {
        bail!("备份来自更新版本的原版 FlClash（数据库版本 {schema}），暂不支持");
    }
    if schema < SCHEMA_VERSION {
        bail!("备份来自较旧的原版 FlClash（数据库版本 {schema}），请先在原版 v0.9.5 中恢复并重新备份");
    }
    std::fs::create_dir_all(scratch)?;
    let path = scratch.join(format!(
        "upstream-restore-{}.sqlite",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()
    ));
    std::fs::write(&path, &database)?;
    let snapshot = Snapshot {
        connection: Some(Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).context("无法打开原版备份数据库")?),
        path,
    };
    let db = snapshot.db();
    let mut notes = Vec::new();

    // custom_proxies: the shared nodes.
    let mut node_names = HashMap::<i64, String>::new();
    let mut local_proxies = Vec::new();
    {
        let mut stmt = db.prepare(&ordered("custom_proxies", "id, definition", ""))?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, definition) = row?;
            let Ok(Json::Object(map)) = serde_json::from_str::<Json>(&definition) else { continue };
            let Some(name) = map.get("name").and_then(Json::as_str).filter(|n| !n.is_empty()).map(str::to_owned) else { continue };
            node_names.insert(id, name);
            local_proxies.push(std::sync::Arc::new(to_yaml(&Json::Object(map))));
        }
    }

    // scripts and their files. Ids are per table upstream, and the restore
    // maps scripts and rules through one table, so each kind has its prefix.
    let mut scripts = Vec::new();
    {
        let mut stmt = db.prepare(&ordered("scripts", "id, label, last_update_time, url", ""))?;
        let rows: Vec<(i64, String, i64, Option<String>)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, label, updated, url) in rows {
            let content = entry(archive, &format!("scripts/{id}.js"))?.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            scripts.push(crate::configuration::Script {
                id: format!("us{id}"),
                name: label,
                url: url.unwrap_or_default(),
                content: std::sync::Arc::new(content),
                last_update: updated.max(0) as u64,
            });
        }
    }

    // clash_providers: the app-level rule sets; a local one's content is
    // providers/rules/md5("$id@$url").
    let mut rule_providers = Vec::new();
    let mut rule_set_contents = Vec::new();
    {
        let mut stmt = db.prepare(&ordered("clash_providers", "id, label, url, behavior, format", "WHERE kind = 'rule'"))?;
        let rows: Vec<(i64, String, String, Option<String>, Option<String>)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, label, url, behavior, format) in rows {
            let set = crate::rule_sets::RuleProvider {
                id: format!("up{id}"),
                label,
                url: url.clone(),
                behavior: behavior.unwrap_or_else(|| "classical".into()),
                format: format.unwrap_or_else(|| "yaml".into()),
                last_update: 0,
            };
            if url.is_empty() {
                let name = format!("providers/rules/{}", md5_hex(format!("{id}@{url}").as_bytes()));
                match entry(archive, &name)? {
                    Some(bytes) if set.format != "mrs" => rule_set_contents.push((set.id.clone(), String::from_utf8_lossy(&bytes).into_owned())),
                    Some(_) => {
                        notes.push(format!("本地 mrs 规则集合“{}”没有源文本，未恢复", set.label));
                        continue;
                    }
                    None => {}
                }
            }
            rule_providers.push(set);
        }
    }

    // rules: global (no profile), added (subscription / file) or a custom
    // profile's own.
    let mut rules = Vec::<RuleRow>::new();
    {
        let mut stmt = db.prepare(&ordered(
            "rules",
            "id, profile_id, rule_action, content, rule_target, rule_provider, sub_rule, no_resolve, src, custom_exit",
            "",
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok(RuleRow {
                id: r.get(0)?,
                profile: r.get(1)?,
                action: r.get(2)?,
                content: r.get(3)?,
                target: r.get(4)?,
                provider: r.get(5)?,
                sub_rule: r.get(6)?,
                no_resolve: r.get(7)?,
                src: r.get(8)?,
                custom_exit: r.get(9)?,
            })
        })?;
        for row in rows {
            rules.push(row?);
        }
    }
    let mut global_rules = Vec::new();
    let mut skipped_rules = 0;
    for row in rules.iter().filter(|r| r.profile.is_none()) {
        match row.rule() {
            Some(rule) => global_rules.push(rule),
            None => skipped_rules += 1,
        }
    }
    let global_ids: HashSet<String> = global_rules.iter().map(|r| r.id.clone()).collect();
    let mut disabled = HashMap::<i64, HashSet<String>>::new();
    {
        let mut stmt = db.prepare("SELECT profile_id, rule_id FROM disabled_rules")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (profile, rule) = row?;
            let id = format!("u{rule}");
            if global_ids.contains(&id) {
                disabled.entry(profile).or_default().insert(id);
            }
        }
    }

    // proxy_groups of custom profiles.
    let mut groups = HashMap::<i64, Vec<Value>>::new();
    {
        let mut stmt = db.prepare(&ordered("proxy_groups", "id, profile_id, name, type, proxies, use, definition", ""))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        for row in rows {
            let (profile, name, kind, proxies, uses, definition) = row?;
            let options: serde_json::Map<String, Json> = json_or(definition);
            groups
                .entry(profile)
                .or_default()
                .push(group_definition(&name, &kind, json_or(proxies), json_or(uses), &options));
        }
    }

    // proxy_dialers: a custom profile's dialer for each shared node.
    let mut dialers = HashMap::<i64, HashMap<String, String>>::new();
    {
        let mut stmt = db.prepare("SELECT profile_id, proxy_id, target FROM proxy_dialers")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
            let (profile, proxy, target) = row?;
            if let Some(name) = node_names.get(&proxy) {
                dialers.entry(profile).or_default().insert(name.clone(), target);
            }
        }
    }

    // profiles.
    let mut profiles = Vec::new();
    // profiles.dart trustInbounds, a column backups before v0.9.6 lack.
    let trusted: std::collections::HashSet<i64> = db
        .prepare("SELECT id FROM profiles WHERE trust_inbounds = 1")
        .and_then(|mut stmt| stmt.query_map([], |r| r.get(0))?.collect())
        .unwrap_or_default();
    {
        let mut stmt = db.prepare(&ordered(
            "profiles",
            "id, type, label, current_group_name, url, age_secret_key, last_update_date, script_id, exit_targets, auto_update_duration_millis, subscription_info, auto_update, selected_map, unfold_set, overrides",
            "",
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, bool>(11)?,
                r.get::<_, Option<String>>(12)?,
                r.get::<_, Option<String>>(13)?,
                r.get::<_, Option<String>>(14)?,
            ))
        })?;
        for row in rows {
            let (id, kind, label, current, url, age, updated, script, exits, interval, info, auto, selected, unfold, profile_overrides) = row?;
            let custom = kind == "custom";
            let overrides: Json = profile_overrides.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Json::Null);
            let mut extension = crate::configuration::Extension {
                script_id: script.map(|s| format!("us{s}")).unwrap_or_default(),
                exit_targets: json_or::<BTreeMap<String, String>>(exits),
                disabled_global: disabled.remove(&id).unwrap_or_default(),
                merged: true,
                ..Default::default()
            };
            let yaml = if custom {
                let mut y = serde_yaml::Mapping::new();
                y.insert("proxies".into(), Value::Sequence(Vec::new()));
                y.insert("proxy-groups".into(), Value::Sequence(groups.remove(&id).unwrap_or_default()));
                let own: Vec<Value> = rules.iter().filter(|r| r.profile == Some(id)).map(|r| Value::String(r.raw_value())).collect();
                y.insert("rules".into(), Value::Sequence(own));
                for (section, keys) in [("dns", "dns-override-keys"), ("ntp", "ntp-override-keys"), ("sniffer", "sniffer-override-keys"), ("tun", "tun-override-keys")] {
                    if let Some(value) = overrides.get(section).zip(overrides.get(keys)).and_then(|(s, k)| overridden(s, k)) {
                        y.insert(section.into(), value);
                    }
                }
                if let Some(Json::Object(options)) = overrides.get("proxy-providers") {
                    let mut providers = serde_yaml::Mapping::new();
                    for (name, value) in options {
                        providers.insert(name.as_str().into(), provider_options(value));
                    }
                    if !providers.is_empty() {
                        y.insert("proxy-providers".into(), Value::Mapping(providers));
                    }
                }
                serde_yaml::to_string(&Value::Mapping(y))?
            } else {
                extension.rules = rules.iter().filter(|r| r.profile == Some(id)).filter_map(RuleRow::rule).collect();
                // state/profile.dart profileOverrides: a subscription or file
                // profile runs with the app's overrides, never its own row's,
                // so those are left behind as upstream would ignore them.
                match entry(archive, &format!("profiles/{id}.yaml"))? {
                    Some(bytes) => String::from_utf8(bytes).context("原版备份中的配置不是 UTF-8")?,
                    None => {
                        notes.push(format!("配置“{label}”的文件不在备份中，未恢复"));
                        continue;
                    }
                }
            };
            extension.sync_mode();
            let info: Option<crate::store::SubscriptionInfo> = info.and_then(|t| serde_json::from_str(&t).ok());
            profiles.push(SavedProfile {
                profile: crate::store::Profile {
                    age_secret_key: age.unwrap_or_default(),
                    proxy_dialers: if custom { dialers.remove(&id).unwrap_or_default() } else { Default::default() },
                    extension,
                    custom,
                    id: id.to_string(),
                    name: label,
                    source: if kind == "url" { url } else { String::new() },
                    auto_update: auto && kind == "url",
                    update_minutes: (interval / 60_000).max(1) as u64,
                    last_update: updated.map(|s| s.max(0) as u64),
                    subscription: info,
                    current_group_name: current.unwrap_or_default(),
                    selected_map: json_or(selected),
                    unfold_set: json_or(unfold),
                    // profiles.dart: the pick stays with its profile.
                    tailscale_dialer_proxy: overrides["tailscale-dialer-proxy"].as_str().map(str::to_owned),
                    trust_inbounds: kind == "url" && trusted.contains(&id),
                },
                yaml,
            });
        }
    }
    if skipped_rules > 0 {
        notes.push(format!("{skipped_rules} 条全局规则无法识别，未恢复"));
    }
    let mitm = mitm_modules(db, archive)?;
    let mut restored = settings.clone();
    let mut app_overrides = crate::tools::parse_overrides(&overrides)?;
    migrate_network_fields(&mut config);
    apply_config(&config, &mut restored, &mut app_overrides, &mut notes);
    let overrides = serde_yaml::to_string(&app_overrides)?;
    let active = config
        .get("currentProfileId")
        .and_then(Json::as_i64)
        .map(|id| id.to_string())
        .filter(|id| profiles.iter().any(|p| p.profile.id == *id))
        .unwrap_or_default();
    let backup = Backup {
        config_resources: Some(crate::configuration::Resources {
            local_proxies,
            rules: global_rules,
            scripts,
            rule_providers,
            // These are shared sets already, nothing in-profile to migrate.
            rule_sets_migrated: true,
            filters: restored.config_resources.filters.clone(),
        }),
        mitm_modules: mitm,
        rule_set_contents,
        format: "flclash-rs-config".into(),
        version: 1,
        active,
        dark: restored.dark,
        only_statistics_proxy: restored.only_statistics_proxy,
        open_logs: Some(restored.open_logs),
        theme_mode: restored.theme_mode.clone(),
        close_to_tray: restored.close_to_tray,
        auto_run: restored.auto_run,
        silent_launch: restored.silent_launch,
        request_view: Some(restored.request_view.clone()),
        dashboard_view: Some(restored.dashboard_view.clone()),
        proxy_view: Some(crate::proxies::Preferences::from_settings(&restored)),
        proxy_behavior: Some(restored.proxy_behavior.clone()),
        network: Some(restored.network.clone()),
        appearance: Some(restored.appearance.clone()),
        requests: Some(restored.requests.clone()),
        hosts: Some(restored.hosts.clone()),
        append_system_dns: Some(restored.append_system_dns),
        exclude_ssids: Some(restored.exclude_ssids.clone()),
        hotkeys: Some(restored.hotkeys.clone()),
        restore_strategy: Some(restored.restore_strategy.clone()),
        dav: config.get("davProps").and(restored.dav.clone()),
        auto_check_update: Some(restored.auto_check_update),
        update_channel: Some(restored.update_channel.clone()),
        developer_mode: Some(restored.developer_mode),
        traffic_statistics: Some(restored.traffic_statistics),
        usage_period: Some(restored.usage_period.clone()),
        tailscale: config.get("tailscale").and(Some(restored.tailscale.clone())),
        locale: Some(restored.locale.clone().unwrap_or_default()),
        overrides,
        profiles,
        ..Default::default()
    };
    Ok((backup, notes))
}

/// The value at `key` read as `T`, or None when it is missing or another
/// shape (decodeSalvaging keeps the rest of a section).
fn field<T: serde::de::DeserializeOwned>(section: &Json, key: &str) -> Option<T> {
    section.get(key).and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// A section's own check failing keeps what this program had.
fn checked<T>(next: T, current: &mut T, check: impl FnOnce(&T) -> Result<()>, label: &str, notes: &mut Vec<String>) {
    match check(&next) {
        Ok(()) => *current = next,
        Err(_) => notes.push(format!("原版的{label}设置无效，沿用本程序当前设置")),
    }
}

// v0.9.6 config.dart Config.strictFromJson runs _withLegacyRouteMode and
// _withLegacyTestUrl before clash_config.dart infers the override key lists.
fn migrate_network_fields(config: &mut Json) {
    if let Some(network) = config.get_mut("networkProps").and_then(Json::as_object_mut) {
        if network.contains_key("routeMode") && !network.contains_key("bypassPrivateRoute") {
            let bypass = network["routeMode"] == "bypassPrivate";
            network.insert("bypassPrivateRoute".into(), Json::Bool(bypass));
            if bypass {
                if let Some(tun) = config.pointer_mut("/patchClashConfig/tun").and_then(Json::as_object_mut) {
                    tun.insert("route-address".into(), Json::Array(Vec::new()));
                }
            }
        }
    }

    let Some(url) = config.pointer("/appSettingProps/testUrl").and_then(Json::as_str).filter(|url| !url.is_empty()) else {
        return;
    };
    let url = url.to_owned();
    if config["patchClashConfig"].is_null() {
        config["patchClashConfig"] = Json::Object(Default::default());
    }
    if let Some(patch) = config["patchClashConfig"].as_object_mut() {
        patch.entry("test-url").or_insert(Json::String(url));
    }
}

pub(super) const RECORD_TABLES: [(&str, &str); 4] = [
    ("dashboard.connections", "live"),
    ("dashboard.requests", "recent"),
    ("dashboard.dns", "dns"),
    ("logs", "logs"),
];

// v0.9.6 RequestsViewProps and TableColumnWidthsMixin. The optional Rust
// request table has separate settings and is not an upstream dashboard feed.
fn restore_record_views(app: &Json, settings: &mut crate::store::Settings, notes: &mut Vec<String>) {
    if let Some(view) = app.get("requestsView").filter(|v| v.is_object()) {
        let mut next = settings.request_view.clone();
        next.segment = view.get("segment").and_then(Json::as_str).unwrap_or("connections").into();
        let filters = view.get("filters").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| Json::Object(Default::default()));
        match serde_json::from_value(filters) {
            Ok(filters) => {
                next.filters = filters;
                checked(next, &mut settings.request_view, |p| p.validate(), "请求视图", notes);
            }
            Err(_) => notes.push("原版的请求筛选无效，沿用本程序当前设置".into()),
        }
    }

    let Some(tables) = app.get("tableColumnWidths").and_then(Json::as_object) else { return };
    let mut next = settings.dashboard_view.clone();
    next.widths.clear();
    for (id, local) in RECORD_TABLES {
        let Some(value) = tables.get(id) else { continue };
        if let Ok(widths) = serde_json::from_value(value.clone()) {
            next.widths.insert(local.into(), widths);
            if next.validate().is_ok() {
                continue;
            }
            next.widths.remove(local);
        }
        if let Some(saved) = settings.dashboard_view.widths.get(local) {
            next.widths.insert(local.into(), saved.clone());
        }
        notes.push(format!("原版的 {id} 列宽无效，沿用本程序当前设置"));
    }
    settings.dashboard_view.widths = next.widths;
}

/// applyRestore's writeConfig: config.json's settings over this program's,
/// each section salvaged on its own. The app overrides (`overrides.yaml`)
/// take patchClashConfig's always-written keys and its DNS / 虚拟网卡 /
/// 内核 override pages; other content there is kept.
///
/// Left as they are here: the window, DAV account (as upstream
/// keeps the current one when the backup has none), Android-only VPN and
/// access-control props, auto launch, the outbound mode, ports, the
/// external controller and MITM switches, which are machine-local or live
/// state in this program.
fn apply_config(config: &Json, settings: &mut crate::store::Settings, overrides: &mut Value, notes: &mut Vec<String>) {
    let empty = Json::Object(Default::default());
    let app = config.get("appSettingProps").filter(|v| v.is_object()).unwrap_or(&empty);
    restore_record_views(app, settings, notes);
    // config.dart Tailscale; its auth key is kept here under DPAPI.
    if let Some(ts) = config.get("tailscale").filter(|v| v.is_object()) {
        if let Ok(mut read) = serde_json::from_value::<crate::tailscale::Tailscale>(ts.clone()) {
            read.auth_key = ts["authKey"].as_str().unwrap_or_default().to_owned();
            // backup.dart (e143ebd): another device's inbound ports grant nothing on this one.
            read.inbound = std::mem::take(&mut settings.tailscale.inbound);
            settings.tailscale = read;
        }
    }
    if let Some(v) = field(app, "onlyStatisticsProxy") {
        settings.only_statistics_proxy = v;
    }
    if let Some(v) = field(app, "serviceOrder") {
        settings.dashboard_view.service_order = v;
    }
    if let Some(v) = field(app, "disabledServices") {
        settings.dashboard_view.disabled_services = v;
    }
    if let Some(v) = field(app, "dashboardWidgets") {
        settings.dashboard_view.cards = v;
    }
    if let Some(v) = field(app, "dashboardSlots") {
        settings.dashboard_view.slots = v;
    }
    if let Some(v) = field::<String>(app, "statusCardStyle") {
        settings.dashboard_view.status_classic = v == "classic";
    }
    if let Some(v) = field::<bool>(app, "statusCardExitAddress") {
        settings.dashboard_view.status_no_exit = !v;
    }
    if let Some(v) = field(app, "memoryTrend") {
        settings.dashboard_view.memory_trend = v;
    }
    if let Some(v) = field(app, "hideIp") {
        settings.dashboard_view.hide_ip = v;
    }
    if let Some(v) = field(app, "silentLaunch") {
        settings.silent_launch = v;
    }
    if let Some(v) = field::<bool>(app, "autoRun") {
        settings.auto_run = Some(v);
    }
    if let Some(v) = field(app, "openLogs") {
        settings.open_logs = v;
    }
    if let Some(v) = field(app, "minimizeOnExit") {
        settings.close_to_tray = v;
    }
    if let Some(v) = app.get("restoreStrategy").and_then(Json::as_str).filter(|s| ["compatible", "override"].contains(s)) {
        settings.restore_strategy = v.into();
    }
    if let Some(v) = field(app, "autoCheckUpdate") {
        settings.auto_check_update = v;
    }
    if let Some(v) = field(app, "developerMode") {
        settings.developer_mode = v;
    }
    if let Some(v) = field(app, "trafficStatistics") {
        settings.traffic_statistics = v;
    }
    if let Some(v) = app.get("usagePeriod").and_then(Json::as_str).filter(|s| ["day", "week", "month"].contains(s)) {
        settings.usage_period = v.into();
    }
    if let Some(v) = app.get("updateChannel").and_then(Json::as_str).filter(|s| ["stable", "pre"].contains(s)) {
        settings.update_channel = v.into();
    }
    // writeConfig replaces appSetting, locale with it; a language this build
    // does not ship yet keeps the current one.
    if let Some(v) = app.get("locale") {
        match v.as_str().map(crate::i18n::stored).unwrap_or(Some(None)) {
            Some(locale) => settings.locale = locale,
            None => notes.push(format!("原版的语言（{}）尚未移植，沿用本程序当前语言", v.as_str().unwrap_or_default())),
        }
    }
    // Config.davProps with common.dart's masked password.
    if let Some(dav) = config.get("davProps").filter(|v| v.is_object()) {
        let text = |key: &str| dav.get(key).and_then(Json::as_str).unwrap_or_default();
        let password = crate::webdav::decode_password(text("password"));
        let file_name = Some(text("fileName").trim()).filter(|f| !f.is_empty()).unwrap_or(crate::webdav::DEFAULT_FILE_NAME);
        if crate::webdav::Dav::issue(text("uri"), text("user"), &password).is_some() || crate::webdav::Dav::file_name_issue(file_name).is_some() {
            notes.push("原版的 WebDAV 账号无效，沿用本程序当前账号".into());
        } else {
            settings.dav = Some(crate::webdav::Dav { uri: text("uri").trim().into(), user: text("user").into(), password, file_name: file_name.into() });
        }
    }
    let mut behavior = settings.proxy_behavior.clone();
    if let Some(v) = field(app, "closeConnections") {
        behavior.close_connections = v;
    }
    if let Some(v) = field(app, "delayTestTimeout") {
        behavior.delay_timeout = v;
    }
    checked(behavior, &mut settings.proxy_behavior, |b| b.validate(), "延迟测试", notes);
    let mut requests = settings.requests.clone();
    if let Some(v) = field(app, "checkCertificate") {
        requests.check_certificate = v;
    }
    // _readUserAgents: an older single custom agent joins the defaults.
    if let Some(value) = app.get("userAgents") {
        if value.is_null() {
            requests.user_agents = crate::http_prefs::Requests::default().user_agents;
        } else if let Some(v) = field(app, "userAgents") {
            requests.user_agents = v;
        }
    } else if let Some(custom) = app.get("customUserAgent").and_then(Json::as_str).map(str::trim) {
        let mut defaults = crate::http_prefs::Requests::default().user_agents;
        if !custom.is_empty() && !defaults.iter().any(|ua| ua == custom) {
            defaults.push(custom.to_owned());
        }
        requests.user_agents = defaults;
    }
    let patch = config.get("patchClashConfig").filter(|v| v.is_object()).unwrap_or(&empty);
    if let Some(v) = patch.get("global-ua") {
        requests.global_ua = v.as_str().map(String::from);
    }
    checked(requests, &mut settings.requests, |r| r.validate(), "请求", notes);
    if let Some(filters) = field::<Vec<crate::filters::Filter>>(app, "filters") {
        settings.config_resources.filters = filters;
    }

    let theme = config.get("themeProps").filter(|v| v.is_object()).unwrap_or(&empty);
    if let Some(mode) = theme.get("themeMode").and_then(Json::as_str).filter(|m| ["system", "light", "dark"].contains(m)) {
        settings.theme_mode = Some(mode.into());
        settings.dark = mode == "dark";
    }
    let mut appearance = settings.appearance.clone();
    if let Some(color) = theme.get("primaryColor") {
        // Dart ints are signed; the ARGB value is the low 32 bits.
        appearance.primary_color = color.as_i64().map(|c| c as u32);
    }
    if let Some(colors) = field::<Vec<i64>>(theme, "primaryColors") {
        appearance.primary_colors = colors.into_iter().map(|c| c as u32).collect();
    }
    if let Some(style) = theme.get("colorStyle").or_else(|| theme.get("schemeVariant")).and_then(Json::as_str) {
        appearance.color_style = crate::theme_color::ColorStyle::read(style);
    }
    // config.dart _readSidebarExpanded / _readTabAnimation: a present
    // modern key wins over the legacy one even when it is null.
    if let Some(v) = app.get("sidebarExpanded").or_else(|| app.get("showLabel")) {
        let v = v.as_bool().unwrap_or(true);
        appearance.sidebar_expanded = v;
    }
    if let Some(v) = field(app, "floatingNavigationBar") {
        appearance.floating_bar = v;
    }
    if let Some(v) = app.get("tabAnimation") {
        appearance.tab_fade = v.as_str() != Some("slide");
    } else if let Some(animate) = field::<bool>(app, "isAnimateToPage") {
        appearance.tab_fade = !animate;
    }
    if let Some(v) = field(theme, "filledPrefixIcons") {
        appearance.filled_prefix_icons = v;
    }
    if let Some(v) = field(theme, "sidebarBlur") {
        appearance.sidebar_blur = v;
    }
    if let Some(v) = field(theme, "pureBlack") {
        appearance.pure_black = v;
    }
    if let Some(scale) = theme.get("textScale") {
        if let Some(v) = field(scale, "enable") {
            appearance.text_scale_enable = v;
        }
        if let Some(v) = field(scale, "scale") {
            appearance.text_scale = v;
        }
    }
    if let Some(font) = theme.get("systemFontFamily") {
        appearance.font_family = font.as_str().map(String::from);
    }
    checked(appearance, &mut settings.appearance, |a| a.validate(), "主题", notes);

    // ProxiesStyleProps, with proxiesIconStyleSafeFromJson / proxyCardTypeSafeFromJson.
    let style = config.get("proxiesStyleProps").filter(|v| v.is_object()).unwrap_or(&empty);
    let text = |key: &str| style.get(key).and_then(Json::as_str);
    if let Some(v) = text("type").and_then(|t| match t {
        "tab" => Some("标签页"),
        "list" => Some("列表"),
        _ => None,
    }) {
        settings.proxy_layout = v.into();
    }
    if let Some(v) = text("sortType").and_then(|t| match t {
        "none" => Some("默认"),
        "delay" => Some("延迟"),
        "name" => Some("名称"),
        _ => None,
    }) {
        settings.proxy_sort = v.into();
    }
    if let Some(v) = text("layout").and_then(|t| match t {
        "loose" => Some("宽松"),
        "standard" => Some("标准"),
        "tight" => Some("紧凑"),
        _ => None,
    }) {
        settings.proxy_density = v.into();
    }
    if let Some(t) = text("iconStyle") {
        settings.proxy_icon = match t {
            "plain" | "icon" => "纯图标",
            "hidden" | "none" => "隐藏",
            _ => "色块",
        }
        .into();
    }
    if let Some(t) = text("cardType") {
        settings.proxy_card = match t {
            "loose" | "expand" => "宽松",
            "compact" | "min" => "紧凑",
            _ => "标准",
        }
        .into();
    }
    if let Some(v) = field(style, "hideTimeoutProxies") {
        settings.hide_timeouts = v;
    }

    let props = config.get("networkProps").filter(|v| v.is_object()).unwrap_or(&empty);
    let mut network = settings.network.clone();
    if let Some(v) = field(props, "bypassDomain") {
        network.bypass_domain = v;
    }
    if let Some(v) = field(props, "pacMode") {
        network.pac_mode = v;
    }
    if let Some(v) = field(props, "pacScript") {
        network.pac_script = v;
    }
    if let Some(v) = field(props, "bypassPrivateRoute") {
        network.bypass_private_route = v;
    }
    if let Some(v) = field(props, "systemProxy") {
        network.system_proxy = v;
    }
    if let Some(auth) = props.get("authentication") {
        if let Some(v) = field(auth, "enable") {
            network.authentication.enable = v;
        }
        if let Some(v) = field(auth, "username") {
            network.authentication.username = v;
        }
        if let Some(v) = field(auth, "password") {
            network.authentication.password = v;
        }
    }
    if let Some(v) = patch.get("tun").and_then(|t| field(t, "stack")) {
        network.stack = v;
    }
    if let Some(v) = field(patch, "interface-name-mode") {
        network.interface_name_mode = v;
    }
    if let Some(v) = field(patch, "interface-name") {
        network.interface_name = v;
    }
    if let Some(v) = field(patch, "keep-alive-interval") {
        network.keep_alive_interval = v;
    }
    if let Some(v) = field(patch, "keep-alive-idle") {
        network.keep_alive_idle = v;
    }
    if let Some(v) = field(patch, "disable-keep-alive") {
        network.disable_keep_alive = v;
    }
    checked(network, &mut settings.network, |n| n.validate(), "网络", notes);
    if let Some(v) = field(props, "appendSystemDns") {
        settings.append_system_dns = v;
    }
    if let Some(hosts) = field::<serde_json::Map<String, Json>>(patch, "hosts") {
        let hosts: Vec<(String, String)> = hosts.into_iter().filter_map(|(k, v)| Some((k, v.as_str()?.to_string()))).collect();
        let mut current = std::mem::take(&mut settings.hosts);
        checked(hosts, &mut current, |h| crate::hosts_ui::validate(h), "Hosts", notes);
        settings.hosts = current;
    }
    if let Some(ssids) = field::<Vec<String>>(config, "excludeSSIDs") {
        let mut current = std::mem::take(&mut settings.exclude_ssids);
        checked(ssids, &mut current, |s| crate::on_demand::validate(s), "按需连接", notes);
        settings.exclude_ssids = current;
    }
    if let Some(list) = config.get("hotKeyActions").and_then(Json::as_array) {
        let bindings: Vec<crate::hotkeys::Binding> =
            list.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).filter(crate::hotkeys::Binding::valid).collect();
        let mut current = std::mem::take(&mut settings.hotkeys);
        checked(bindings, &mut current, |b| crate::hotkeys::validate(b), "快捷键", notes);
        settings.hotkeys = current;
    }

    // The app overrides.
    if !overrides.is_mapping() {
        *overrides = serde_yaml::Mapping::new().into();
    }
    let map = overrides.as_mapping_mut().unwrap();
    for key in ["allow-lan", "log-level", "find-process-mode", "geo-auto-update", "geo-update-interval", "geox-url"] {
        if let Some(value) = patch.get(key) {
            map.insert(key.into(), to_yaml(value));
        }
    }
    // _withLegacyGeneralOverrideKeys.
    let general_keys: Vec<String> = match field::<Vec<String>>(patch, "general-override-keys") {
        Some(keys) => keys,
        None => {
            let mut keys: Vec<String> = ["unified-delay", "tcp-concurrent", "ipv6"].map(String::from).to_vec();
            if patch.get("test-url").and_then(Json::as_str).is_some_and(|u| u != crate::provider_form::DEFAULT_TEST_URL) {
                keys.push("test-url".into());
            }
            keys
        }
    };
    for key in crate::override_form::GENERAL.keys {
        map.shift_remove(key.path);
        if general_keys.iter().any(|k| k == key.path) {
            if let Some(value) = patch.get(key.path) {
                map.insert(key.path.into(), to_yaml(value));
            }
        }
    }
    // _withLegacyDnsOverrideKeys: a DNS saved before the key list overrode
    // what the model held then.
    let dns_keys = match patch.get("dns-override-keys") {
        Some(keys) => keys.clone(),
        None if patch.get("dns").is_some() => Json::Array(
            [
                "enable", "listen", "use-hosts", "use-system-hosts", "ipv6", "respect-rules", "prefer-h3", "enhanced-mode", "fake-ip-range",
                "fake-ip-filter", "default-nameserver", "nameserver-policy", "nameserver", "fallback", "proxy-server-nameserver",
            ]
            .map(|k| Json::String(k.into()))
            .to_vec(),
        ),
        None => Json::Array(Vec::new()),
    };
    // DnsOverrideKey.normalProfileKeys: the app page writes only these.
    let dns_keys = Json::Array(
        dns_keys
            .as_array()
            .into_iter()
            .flatten()
            .filter(|k| k.as_str().is_some_and(|k| crate::override_form::APP_DNS.only.contains(&k)))
            .cloned()
            .collect(),
    );
    let dns = patch.get("dns").map(|d| overridden(d, &dns_keys)).unwrap_or_default();
    // _withLegacyTunOverride: the network TUN values that differ from the defaults.
    let (tun, tun_keys) = match (patch.get("tun-override"), patch.get("tun-override-keys")) {
        (tun, Some(keys)) => (tun.cloned().unwrap_or(Json::Null), keys.clone()),
        _ => match patch.get("tun").filter(|t| t.is_object()) {
            Some(tun) => {
                let mut keys = Vec::new();
                if tun.get("mtu").and_then(Json::as_i64).is_some_and(|m| m != 9000) {
                    keys.push("mtu");
                }
                if tun.get("congestion-controller").and_then(Json::as_str).is_some_and(|c| c != "cubic") {
                    keys.push("congestion-controller");
                }
                if tun.get("strict-route") == Some(&Json::Bool(true)) {
                    keys.push("strict-route");
                }
                for key in ["route-address", "route-exclude-address"] {
                    if tun.get(key).and_then(Json::as_array).is_some_and(|a| !a.is_empty()) {
                        keys.push(key);
                    }
                }
                (tun.clone(), Json::Array(keys.into_iter().map(|k| Json::String(k.into())).collect()))
            }
            None => (Json::Null, Json::Array(Vec::new())),
        },
    };
    let tun_keys = Json::Array(
        tun_keys
            .as_array()
            .into_iter()
            .flatten()
            .filter(|k| k.as_str().is_some_and(|k| crate::override_form::APP_TUN.keys.iter().any(|key| key.path == k)))
            .cloned()
            .collect(),
    );
    let tun = overridden(&tun, &tun_keys);
    for (section, value) in [("dns", dns), ("tun", tun)] {
        match value {
            Some(value) => {
                map.insert(section.into(), value);
            }
            None => {
                map.shift_remove(section);
            }
        }
    }
}

/// mitm_modules rows with their files (BackupEntries.mitmModule /
/// mitmResource): only a local module's text and attachments travel, a
/// remote one downloads again.
fn mitm_modules<R: std::io::Read + std::io::Seek>(db: &Connection, archive: &mut zip::ZipArchive<R>) -> Result<Option<crate::mitm::backup::Saved>> {
    let mut stmt = db.prepare(&ordered(
        "mitm_modules",
        "id, name, description, url, enabled, arguments, resources, system, scripts, asks_consent, accepted, last_update_time",
        "",
    ))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(crate::mitm::modules::Module {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                url: r.get::<_, Option<String>>(3)?.filter(|u| !u.is_empty()),
                enabled: r.get(4)?,
                order: None,
                arguments: json_or(r.get(5)?),
                resources: json_or(r.get(6)?),
                system: r.get(7)?,
                scripts: r.get::<_, Option<i64>>(8)?.unwrap_or(0).max(0) as usize,
                asks_consent: r.get::<_, Option<bool>>(9)?.unwrap_or(false),
                accepted: r.get(10)?,
                last_update_time: r
                    .get::<_, Option<i64>>(11)?
                    .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                    .map(|t| t.to_rfc3339())
                    .unwrap_or_default(),
                consent_settled: true,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut saved = crate::mitm::backup::Saved::default();
    for (position, mut row) in rows.into_iter().enumerate() {
        row.order = Some(position as i64);
        if row.url.is_none() {
            if let Some(bytes) = entry(archive, &format!("mitm/modules/{}.txt", row.id))? {
                saved.bodies.insert(row.id.to_string(), String::from_utf8(bytes).context("原版 MITM 模块不是 UTF-8")?);
            }
            for name in row.attachments().into_values() {
                if saved.attachments.contains_key(&name) || name.contains(['/', '\\']) {
                    continue;
                }
                if let Some(bytes) = entry(archive, &format!("mitm/resources/{name}"))? {
                    saved.attachments.insert(name, crate::mitm::base64::encode(&bytes));
                }
            }
        }
        saved.modules.push(row);
    }
    Ok(Some(saved))
}

/// RFC 1321, for ClashProvider.fileName (`'$id@$url'.toMd5()`).
pub fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4,
        11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let mut message = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in message.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    [a0, b0, c0, d0].iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_views_keep_local_table_settings_and_isolate_bad_widths() {
        use serde_json::json;
        let mut settings = crate::store::Settings::default();
        settings.request_view.style = "表格".into();
        settings.request_view.segment = "http".into();
        settings.request_view.widths.entry("live".into()).or_default().insert("time".into(), 82.0);
        settings.dashboard_view.widths.entry("logs".into()).or_default().insert("time".into(), 99.0);
        let mut notes = vec![];
        let config = json!({"appSettingProps":{
            "sidebarExpanded":true, "showLabel":false, "tabAnimation":"fade", "isAnimateToPage":true,
            "requestsView":{"segment":"bad"},
            "tableColumnWidths":{"logs":{"time":-1},"dashboard.dns":{"domain":175},"unknown":{"other":22}}
        }});
        apply_config(&config, &mut settings, &mut Value::Null, &mut notes);
        assert!(settings.appearance.sidebar_expanded && settings.appearance.tab_fade);
        assert_eq!(settings.request_view.segment, "http");
        assert_eq!(settings.dashboard_view.widths["logs"]["time"], 99.0);
        assert_eq!(settings.dashboard_view.widths["dns"]["domain"], 175.0);
        assert_eq!(settings.dashboard_view.widths.len(), 2);
        assert_eq!(notes.len(), 2);
        restore_record_views(&json!({"requestsView":{}, "tableColumnWidths":{}}), &mut settings, &mut notes);
        assert!(settings.dashboard_view.widths.is_empty());
        assert_eq!(settings.request_view.segment, "connections");
        assert!(settings.request_view.table());
        assert_eq!(settings.request_view.widths["live"]["time"], 82.0);
    }

    #[test]
    fn restore_user_agents_prefers_explicit_lists_over_legacy_values() {
        use serde_json::json;
        let restored = |app: Json| {
            let mut settings = crate::store::Settings::default();
            settings.requests.user_agents = vec!["previous".into()];
            apply_config(&json!({"appSettingProps": app}), &mut settings, &mut Value::Null, &mut vec![]);
            settings.requests.user_agents
        };
        let mut defaults = crate::http_prefs::Requests::default().user_agents;
        assert_eq!(restored(json!({"customUserAgent":"  "})), defaults);
        assert_eq!(restored(json!({"customUserAgent":" clash-verge/v2.4.2 "})), defaults);
        assert_eq!(restored(json!({"customUserAgent":"old", "userAgents":null})), defaults);
        assert!(restored(json!({"customUserAgent":"old", "userAgents":[]})).is_empty());
        defaults.push("custom".into());
        assert_eq!(restored(json!({"customUserAgent":" custom "})), defaults);
    }

    #[test]
    fn md5_matches_rfc_1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn rule_rows_read_as_upstream_raw_values() {
        let row = |action: &str, content: Option<&str>, target: Option<&str>| RuleRow {
            id: 1,
            profile: None,
            action: action.into(),
            content: content.map(Into::into),
            target: target.map(Into::into),
            provider: Some("ads".into()),
            sub_rule: Some("sub".into()),
            no_resolve: true,
            src: false,
            custom_exit: false,
        };
        assert_eq!(row("DOMAIN_SUFFIX", Some("a.com"), Some("DIRECT")).raw_value(), "DOMAIN-SUFFIX,a.com,DIRECT");
        assert_eq!(row("RULE_SET", Some("ignored"), Some("REJECT")).raw_value(), "RULE-SET,ads,REJECT,no-resolve");
        assert_eq!(row("MATCH", Some("ignored"), Some("Proxy")).raw_value(), "MATCH,Proxy");
        assert_eq!(row("SUB_RULE", Some("(NETWORK,udp)"), Some("x")).raw_value(), "SUB-RULE,(NETWORK,udp),sub");
        assert_eq!(row("DOMAIN", Some("a.com"), Some("DIRECT")).raw_value(), "DOMAIN,a.com,DIRECT");
    }

    #[test]
    fn overrides_keep_only_the_paths_their_keys_name() {
        let dns = serde_json::json!({"enable": true, "ipv6": false, "nameserver": ["1.1.1.1"], "fallback-filter": {"geoip": true, "geoip-code": "CN"}});
        let keys = serde_json::json!(["nameserver", "fallback-filter.geoip"]);
        let out = overridden(&dns, &keys).unwrap();
        assert_eq!(out["nameserver"][0], "1.1.1.1");
        assert_eq!(out["fallback-filter"]["geoip"], true);
        assert!(out.get("enable").is_none() && out["fallback-filter"].get("geoip-code").is_none());
        assert!(overridden(&dns, &serde_json::json!([])).is_none());
    }

    const UPSTREAM_CONFIG: &str = r#"{"version":1,"currentProfileId":2,
        "appSettingProps":{"onlyStatisticsProxy":true,"minimizeOnExit":false,"autoCheckUpdate":false,"updateChannel":"pre","developerMode":true,"trafficStatistics":false,"usagePeriod":"week","delayTestTimeout":2000,"userAgents":["ua-a"],
          "showLabel":false,"isAnimateToPage":true,
          "requestsView":{"segment":"dns","filters":{
            "connections":{"order":"speed","status":"active","conditions":[{"field":"host","value":"example.org","match":"equals","excludes":true}]},
            "dns":{"facets":[{"kind":"type","value":"AAAA"}]},"http":{"status":"failed"}}},
          "tableColumnWidths":{"dashboard.connections":{"target":130.5},"dashboard.requests":{"source":100},
            "dashboard.dns":{"domain":120},"logs":{"content":301}},
          "filters":[{"label":"HK only","regex":"港"}],"locale":"en"},
        "themeProps":{"themeMode":"dark","primaryColor":4278190335,"colorStyle":"monochrome","textScale":{"enable":true,"scale":1.2}},
        "proxiesStyleProps":{"type":"tab","sortType":"delay","iconStyle":"icon","cardType":"min"},
        "networkProps":{"bypassDomain":["a.invalid"],"appendSystemDns":true},
        "hotKeyActions":[{"action":"mode","key":458768,"modifiers":["control","alt"]}],
        "excludeSSIDs":["Home"],
        "davProps":{"uri":"https://dav.invalid/dav","user":"me","password":"v1.AAECAwQFBgcICQoLDA0ODw==.7YBBax_G8HsFTfZtvsUxkqh10iBV","fileName":"mine.zip"},
        "patchClashConfig":{"allow-lan":true,"log-level":"debug","hosts":{"a.invalid":"1.2.3.4"},"global-ua":"ua-b",
          "tun":{"stack":"gvisor"},"keep-alive-idle":30,
          "general-override-keys":["ipv6"],"ipv6":true,"unified-delay":false,
          "dns":{"enable":true,"nameserver":["1.1.1.1"],"nameserver-policy":{"x":"y"}},"dns-override-keys":["nameserver","nameserver-policy"],
          "tun-override":{"mtu":1500},"tun-override-keys":["mtu"]}}"#;

    /// A v26 snapshot with the tables and columns readBackupArchive reads.
    fn upstream_archive(dir: &std::path::Path) -> std::path::PathBuf {
        archive_with_config(dir, UPSTREAM_CONFIG)
    }

    fn archive_with_config(dir: &std::path::Path, config: &str) -> std::path::PathBuf {
        let db_path = dir.join("database.sqlite");
        let db = Connection::open(&db_path).unwrap();
        db.execute_batch(
            r#"
            CREATE TABLE profiles (id INTEGER PRIMARY KEY, type TEXT NOT NULL, label TEXT NOT NULL, current_group_name TEXT, url TEXT NOT NULL, age_secret_key TEXT, last_update_date INTEGER, extend_type TEXT NOT NULL, script_id INTEGER, match_target TEXT, exit_targets TEXT, auto_update_duration_millis INTEGER NOT NULL, subscription_info TEXT, auto_update INTEGER NOT NULL, selected_map TEXT NOT NULL, unfold_set TEXT NOT NULL, "order" INTEGER, overrides TEXT);
            CREATE TABLE rules (id INTEGER PRIMARY KEY, profile_id INTEGER, rule_action TEXT NOT NULL, content TEXT, rule_target TEXT, rule_provider TEXT, sub_rule TEXT, no_resolve INTEGER NOT NULL DEFAULT 0, src INTEGER NOT NULL DEFAULT 0, "order" TEXT, custom_exit INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE disabled_rules (profile_id INTEGER NOT NULL, rule_id INTEGER NOT NULL, PRIMARY KEY (profile_id, rule_id));
            CREATE TABLE proxy_groups (id INTEGER PRIMARY KEY, profile_id INTEGER NOT NULL, name TEXT NOT NULL, type TEXT NOT NULL, proxies TEXT, use TEXT, definition TEXT NOT NULL DEFAULT '{}', "order" TEXT);
            CREATE TABLE custom_proxies (id INTEGER PRIMARY KEY, definition TEXT NOT NULL, "order" TEXT, empty_options TEXT);
            CREATE TABLE proxy_dialers (profile_id INTEGER NOT NULL, proxy_id INTEGER NOT NULL, target TEXT NOT NULL, PRIMARY KEY (profile_id, proxy_id));
            CREATE TABLE scripts (id INTEGER PRIMARY KEY, label TEXT NOT NULL, last_update_time INTEGER NOT NULL, url TEXT, "order" INTEGER);
            CREATE TABLE clash_providers (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, label TEXT NOT NULL, url TEXT NOT NULL, behavior TEXT, format TEXT, "order" INTEGER);
            CREATE TABLE mitm_modules (id INTEGER PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', url TEXT, enabled INTEGER NOT NULL DEFAULT 1, "order" INTEGER, arguments TEXT NOT NULL DEFAULT '{}', resources TEXT NOT NULL DEFAULT '{}', system TEXT, scripts INTEGER NOT NULL DEFAULT 0, asks_consent INTEGER NOT NULL DEFAULT 0, accepted INTEGER, last_update_time INTEGER NOT NULL);
            INSERT INTO mitm_modules VALUES (31, 'Remote', '', 'https://module.invalid/a.sgmodule', 1, 2, '{}', '{}', NULL, 0, 0, 1, 1700000000);
            INSERT INTO profiles VALUES (1, 'url', 'Sub', 'Proxy', 'https://sub.invalid/a', NULL, 1700000000, 'script', 20, NULL, '{"AI":"Proxy"}', 86400000, '{"upload":1,"download":2,"total":3,"expire":4}', 1, '{"Proxy":"HK"}', '[]', 1, NULL);
            INSERT INTO profiles VALUES (2, 'custom', 'Mine', NULL, '', NULL, NULL, 'standard', NULL, NULL, NULL, 86400000, NULL, 0, '{}', '[]', 2,
              '{"dns":{"enable":true,"ipv6":true,"nameserver":["223.5.5.5"]},"dns-override-keys":["nameserver"],"proxy-providers":{"Sub":{"filter":"HK","memberLayout":["x"],"exclude-filter":""}}}');
            INSERT INTO custom_proxies VALUES (3, '{"name":"node-a","type":"ss","server":"a.invalid","port":443,"cipher":"aes-128-gcm","password":"fixture"}', 'a', NULL);
            INSERT INTO proxy_dialers VALUES (2, 3, 'Chain');
            INSERT INTO proxy_groups VALUES (10, 2, 'Main', 'select', '["node-a","Chain"]', '["Sub"]', '{"default-selected":"node-a","tolerance":50,"use-position":{"Sub":0}}', 'a');
            INSERT INTO proxy_groups VALUES (11, 2, 'Chain', 'url-test', '["DIRECT"]', NULL, '{"tolerance":50,"interval":300,"url":""}', 'b');
            INSERT INTO rules VALUES (20, NULL, 'DOMAIN_SUFFIX', 'global.invalid', 'DIRECT', NULL, NULL, 0, 0, 'a', 0);
            INSERT INTO rules VALUES (21, 1, 'IP_CIDR', '10.0.0.0/8', 'DIRECT', NULL, NULL, 1, 0, 'a', 0);
            INSERT INTO rules VALUES (22, 2, 'RULE_SET', NULL, 'Main', 'ads', NULL, 0, 0, 'a', 0);
            INSERT INTO rules VALUES (23, 2, 'MATCH', NULL, 'Main', NULL, NULL, 0, 0, 'b', 0);
            INSERT INTO disabled_rules VALUES (1, 20);
            INSERT INTO scripts VALUES (20, 'tweak', 1700000000, NULL, 1);
            INSERT INTO clash_providers VALUES (7, 'rule', 'ads', '', 'domain', 'text', 1);
            INSERT INTO clash_providers VALUES (8, 'proxy', 'legacy', 'https://x.invalid', NULL, NULL, 2);
            PRAGMA user_version = 26;
            "#,
        )
        .unwrap();
        let attachment = b"console.log(1)".to_vec();
        let attachment_name = crate::mitm::modules::resource_name("a.js", &attachment);
        db.execute(
            "INSERT INTO mitm_modules VALUES (30, 'Local', 'kept', NULL, 0, 1, '{}', ?1, NULL, 0, 0, NULL, 1700000000)",
            // An inline script's file is written from the module text, not backed up.
            [serde_json::json!({ "a.js": attachment_name, "inline:0123.js": crate::mitm::modules::resource_name("x.js", b"x") }).to_string()],
        )
        .unwrap();
        drop(db);
        let path = dir.join("upstream.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::FileOptions::default();
        use std::io::Write;
        let mut put = |name: &str, bytes: &[u8]| {
            zip.start_file(name, options).unwrap();
            zip.write_all(bytes).unwrap();
        };
        put("config.json", config.as_bytes());
        put("mitm/modules/30.txt", b"#!name=Local
[MITM]
hostname = %APPEND% a.invalid
");
        put(&format!("mitm/resources/{attachment_name}"), &attachment);
        put("database.sqlite", &std::fs::read(&db_path).unwrap());
        put("profiles/1.yaml", b"proxies: [{name: HK, type: direct}]\nproxy-groups: [{name: Proxy, type: select, proxies: [HK]}]\nrules: ['MATCH,Proxy']\n");
        put("scripts/20.js", b"function main(config) { return config }");
        put(&format!("providers/rules/{}", md5_hex(b"7@")), b"example.invalid\n");
        zip.finish().unwrap();
        path
    }

    #[test]
    fn restores_an_upstream_backup_through_the_usual_restore() {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let store = &fixture.0;
        let archive = upstream_archive(&store.dir);
        let mut settings = crate::store::Settings::default();
        let (count, notes) = crate::tools::restore_backup_with_notes(store, &mut settings, &archive, Default::default()).unwrap();
        assert_eq!(count, 2);
        assert!(notes.is_empty(), "{notes:?}");
        let profiles = store.profiles().unwrap();
        let sub = profiles.iter().find(|p| p.name == "Sub").unwrap();
        let mine = profiles.iter().find(|p| p.name == "Mine").unwrap();
        assert_eq!(settings.active_profile, mine.id);
        assert!(mine.custom && !sub.custom);
        assert_eq!(sub.source, "https://sub.invalid/a");
        assert_eq!(sub.update_minutes, 1440);
        assert_eq!(sub.selected_map["Proxy"], "HK");
        assert_eq!(sub.extension.exit_targets["AI"], "Proxy");
        assert_eq!(sub.extension.rules[0].content, "10.0.0.0/8");
        assert!(sub.extension.rules[0].no_resolve);
        let resources = &settings.config_resources;
        let script = &resources.scripts[0];
        assert_eq!(sub.extension.script_id, script.id);
        assert!(script.content.contains("function main"));
        let global = resources.rules.iter().find(|r| r.content == "global.invalid").unwrap();
        assert!(sub.extension.disabled_global.contains(&global.id));
        assert_eq!(resources.local_proxies[0]["name"], "node-a");
        assert_eq!(mine.proxy_dialers["node-a"], "Chain");
        let set = resources.rule_providers.iter().find(|p| p.label == "ads").unwrap();
        assert_eq!(std::fs::read_to_string(set.path(&store.dir)).unwrap(), "example.invalid\n");
        assert_eq!(resources.rule_providers.len(), 1, "a proxy-kind provider is left out, as the DAO does");
        let y: Value = serde_yaml::from_slice(&crate::profile_ops::raw(store, &mine.id).unwrap()).unwrap();
        assert_eq!(y["proxy-groups"][0]["name"], "Main");
        assert_eq!(y["proxy-groups"][0]["default-selected"], "node-a");
        assert!(y["proxy-groups"][0].get("tolerance").is_none(), "only url-test keeps a tolerance");
        assert_eq!(y["proxy-groups"][0]["use-position"]["Sub"], 0);
        assert_eq!(y["proxy-groups"][1]["tolerance"], 50);
        assert!(y["proxy-groups"][1].get("url").is_none());
        assert_eq!(y["rules"][0], "RULE-SET,ads,Main");
        assert_eq!(y["rules"][1], "MATCH,Main");
        assert_eq!(y["dns"]["nameserver"][0], "223.5.5.5");
        assert!(y["dns"].get("ipv6").is_none());
        assert_eq!(y["proxy-providers"]["Sub"]["filter"], "HK");
        assert!(y["proxy-providers"]["Sub"].get("memberLayout").is_none());
        assert!(!store.dir.join("tmp").read_dir().unwrap().any(|_| true), "the snapshot copy is removed");

        // config.json's app settings.
        assert!(settings.only_statistics_proxy && !settings.close_to_tray);
        assert_eq!(settings.proxy_behavior.delay_timeout, 2000);
        assert!(!settings.appearance.sidebar_expanded && !settings.appearance.tab_fade);
        let view = &settings.request_view;
        assert_eq!(view.segment, "dns");
        assert_eq!(view.filters["connections"].order(), "speed");
        let condition = &view.filters["connections"].conditions[0];
        assert!(condition.excludes && condition.matching == "equals" && condition.value == "example.org");
        assert_eq!(view.filters["dns"].facets[0].value, "AAAA");
        assert_eq!(view.filters["http"].status.as_deref(), Some("failed"));
        let widths = &settings.dashboard_view.widths;
        assert_eq!(widths["live"]["target"], 130.5);
        assert_eq!(widths["recent"]["source"], 100.0);
        assert_eq!(widths["dns"]["domain"], 120.0);
        assert_eq!(widths["logs"]["content"], 301.0);
        assert_eq!(settings.requests.user_agents, ["ua-a"]);
        assert_eq!(settings.requests.global_ua.as_deref(), Some("ua-b"));
        assert!(resources.filters.iter().any(|f| f.label == "HK only"));
        assert_eq!(settings.theme_mode.as_deref(), Some("dark"));
        assert!(settings.dark);
        assert_eq!(settings.appearance.primary_color, Some(0xFF00_00FF));
        assert!(settings.appearance.color_style == crate::theme_color::ColorStyle::Monochrome);
        assert!(settings.appearance.text_scale_enable && (settings.appearance.text_scale - 1.2).abs() < 1e-9);
        assert_eq!((settings.proxy_layout.as_str(), settings.proxy_sort.as_str()), ("标签页", "延迟"));
        assert_eq!((settings.proxy_icon.as_str(), settings.proxy_card.as_str()), ("纯图标", "紧凑"));
        assert_eq!(settings.network.bypass_domain, ["a.invalid"]);
        assert_eq!((settings.network.stack.as_str(), settings.network.keep_alive_idle), ("gvisor", 30));
        assert!(settings.append_system_dns);
        assert_eq!(settings.hotkeys.len(), 1);
        assert_eq!(settings.exclude_ssids, ["Home"]);
        assert!(!settings.auto_check_update && settings.update_channel == "pre");
        assert!(settings.developer_mode);
        assert!(!settings.traffic_statistics);
        assert_eq!(settings.usage_period, "week");
        assert_eq!(settings.locale.as_deref(), Some("en"));
        let dav = settings.dav.as_ref().unwrap();
        assert_eq!((dav.uri.as_str(), dav.user.as_str(), dav.password.as_str(), dav.file_name.as_str()), ("https://dav.invalid/dav", "me", "pässwörd-0123456789", "mine.zip"));
        assert_eq!(settings.hosts, [("a.invalid".to_string(), "1.2.3.4".to_string())]);
        let overrides: Value = serde_yaml::from_str(&crate::tools::overrides(store).unwrap()).unwrap();
        assert_eq!(overrides["allow-lan"], true);
        assert_eq!(overrides["log-level"], "debug");
        assert_eq!(overrides["ipv6"], true);
        assert!(overrides.get("unified-delay").is_none(), "only the general keys it names");
        assert_eq!(overrides["dns"]["nameserver"][0], "1.1.1.1");
        assert!(overrides["dns"].get("nameserver-policy").is_none(), "the app DNS page writes normal keys only");
        assert_eq!(overrides["tun"]["mtu"], 1500);

        // mitm_modules with the local module's text and attachment.
        let modules = crate::mitm::modules::Repository::new(&store.dir).unwrap().list().unwrap();
        assert_eq!(modules.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Local", "Remote"]);
        let local = &modules[0];
        assert!(!local.enabled && local.description == "kept");
        let text = std::fs::read_to_string(store.dir.join("mitm/modules").join(local.filename())).unwrap();
        assert!(text.contains("a.invalid"));
        let attachment = &local.resources["a.js"];
        assert_eq!(std::fs::read(store.dir.join("mitm/resources").join(attachment)).unwrap(), b"console.log(1)");
        assert!(modules[1].asks_consent, "a remote module not yet downloaded asks, as recheckConsent does");
    }

    #[test]
    fn legacy_network_migrates_before_override_selection_in_a_real_archive() {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let store = &fixture.0;
        let archive = archive_with_config(&store.dir, r#"{
            "version":1, "currentProfileId":2,
            "appSettingProps":{"testUrl":"https://probe.invalid/check"},
            "networkProps":{"routeMode":"bypassPrivate"},
            "patchClashConfig":{"geodata-loader":"standard","tun":{
                "route-address":["10.0.0.0/8"],"route-exclude-address":["192.0.2.0/24"],"mtu":1400}}
        }"#);
        let mut settings = crate::store::Settings::default();
        settings.network.bypass_private_route = false;
        crate::tools::restore_backup_with_notes(store, &mut settings, &archive, Default::default()).unwrap();
        assert!(settings.network.bypass_private_route);
        let saved: Value = serde_yaml::from_str(&crate::tools::overrides(store).unwrap()).unwrap();
        assert_eq!(saved["test-url"], "https://probe.invalid/check");
        assert!(saved.get("geodata-loader").is_none());
        assert!(saved["tun"].get("route-address").is_none());
        assert_eq!(saved["tun"]["route-exclude-address"][0], "192.0.2.0/24");
        assert_eq!(saved["tun"]["mtu"], 1400);
    }

    #[test]
    fn modern_network_fields_and_explicit_override_lists_win() {
        use serde_json::json;
        let mut config = json!({
            "appSettingProps":{"testUrl":"https://legacy.invalid"},
            "networkProps":{"routeMode":"bypassPrivate","bypassPrivateRoute":false},
            "patchClashConfig":{"test-url":"https://current.invalid","geodata-loader":"standard",
                "general-override-keys":["geodata-loader"],"tun-override-keys":[],
                "tun":{"route-address":["10.0.0.0/8"],"mtu":1400}}
        });
        let original = config.clone();
        migrate_network_fields(&mut config);
        assert_eq!(config, original);
        let mut settings = crate::store::Settings::default();
        let mut overrides = Value::Null;
        apply_config(&config, &mut settings, &mut overrides, &mut vec![]);
        assert!(!settings.network.bypass_private_route);
        assert!(overrides.get("test-url").is_none());
        assert_eq!(overrides["geodata-loader"], "standard");
        assert!(overrides.get("tun").is_none());
    }

    #[test]
    fn legacy_url_without_a_patch_and_non_bypass_mode() {
        use serde_json::json;
        let mut config = json!({"appSettingProps":{"testUrl":"https://probe.invalid/"}});
        migrate_network_fields(&mut config);
        assert_eq!(config["patchClashConfig"]["test-url"], "https://probe.invalid/");
        let mut other = json!({"networkProps":{"routeMode":"all"}, "appSettingProps":{"testUrl":""},
            "patchClashConfig":{"tun":{"route-address":["10.0.0.0/8"]}}});
        migrate_network_fields(&mut other);
        assert_eq!(other["networkProps"]["bypassPrivateRoute"], false);
        assert_eq!(other["patchClashConfig"]["tun"]["route-address"][0], "10.0.0.0/8");
        assert!(other["patchClashConfig"].get("test-url").is_none());
    }

    #[test]
    fn refuses_other_schema_versions_and_legacy_configs() {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let store = &fixture.0;
        let archive = upstream_archive(&store.dir);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
        let mut database = Vec::new();
        zip.by_name("database.sqlite").unwrap().read_to_end(&mut database).unwrap();
        for (version, config, message) in [
            (27i32, r#"{"version":1}"#, "更新版本"),
            (25, r#"{"version":1}"#, "较旧"),
            (26, r#"{"version":2}"#, "更新版本"),
            (26, r#"{"profiles":[]}"#, "数据库之前"),
        ] {
            let mut db = database.clone();
            db[60..64].copy_from_slice(&version.to_be_bytes());
            let path = store.dir.join(format!("case-{version}-{}.zip", config.len()));
            let mut out = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            use std::io::Write;
            out.start_file("config.json", Default::default()).unwrap();
            out.write_all(config.as_bytes()).unwrap();
            out.start_file("database.sqlite", Default::default()).unwrap();
            out.write_all(&db).unwrap();
            out.finish().unwrap();
            let mut settings = crate::store::Settings::default();
            let error = crate::tools::restore_backup(store, &mut settings, &path).unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
            assert!(store.profiles().unwrap().is_empty());
        }
    }
}
