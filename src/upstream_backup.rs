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
//! and app-level rule sets. Left out and reported: config.json app settings,
//! MITM modules, a local mrs rule set (binary, no source) and a subscription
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
        "url-test" => {
            if let Some(v) = any("tolerance") {
                out.insert("tolerance".into(), v);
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
    let config: Json = serde_json::from_slice(&entry(archive, "config.json")?.context("缺少 config.json")?)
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

    // scripts and their files.
    let mut scripts = Vec::new();
    {
        let mut stmt = db.prepare(&ordered("scripts", "id, label, last_update_time, url", ""))?;
        let rows: Vec<(i64, String, i64, Option<String>)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, label, updated, url) in rows {
            let content = entry(archive, &format!("scripts/{id}.js"))?.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            scripts.push(crate::configuration::Script {
                id: format!("u{id}"),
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
                id: format!("u{id}"),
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
    let mut own_overrides = 0;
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
                script_id: script.map(|s| format!("u{s}")).unwrap_or_default(),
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
                if ["dns-override-keys", "ntp-override-keys", "sniffer-override-keys", "tun-override-keys"]
                    .iter()
                    .any(|k| overrides.get(*k).and_then(Json::as_array).is_some_and(|a| !a.is_empty()))
                {
                    own_overrides += 1;
                }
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
                },
                yaml,
            });
        }
    }
    if skipped_rules > 0 {
        notes.push(format!("{skipped_rules} 条全局规则无法识别，未恢复"));
    }
    if own_overrides > 0 {
        notes.push(format!("{own_overrides} 个订阅 / 文件配置自带的 DNS 等覆写未恢复"));
    }
    let modules: i64 = db.query_row("SELECT COUNT(*) FROM mitm_modules", [], |r| r.get(0)).unwrap_or(0);
    if modules > 0 {
        notes.push(format!("{modules} 个 MITM 模块暂不随原版备份恢复"));
    }
    notes.push("原版的应用设置（config.json）未恢复，沿用本程序当前设置".into());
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
            filters: Vec::new(),
        }),
        rule_set_contents,
        format: "flclash-rs-config".into(),
        version: 1,
        active,
        dark: settings.dark,
        only_statistics_proxy: settings.only_statistics_proxy,
        open_logs: Some(settings.open_logs),
        theme_mode: settings.theme_mode.clone(),
        close_to_tray: settings.close_to_tray,
        auto_run: settings.auto_run,
        silent_launch: settings.silent_launch,
        overrides,
        profiles,
        ..Default::default()
    };
    Ok((backup, notes))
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

    /// A v26 snapshot with the tables and columns readBackupArchive reads.
    fn upstream_archive(dir: &std::path::Path) -> std::path::PathBuf {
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
            CREATE TABLE mitm_modules (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
            INSERT INTO profiles VALUES (1, 'url', 'Sub', 'Proxy', 'https://sub.invalid/a', NULL, 1700000000, 'script', 5, NULL, '{"AI":"Proxy"}', 86400000, '{"upload":1,"download":2,"total":3,"expire":4}', 1, '{"Proxy":"HK"}', '[]', 1, NULL);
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
            INSERT INTO scripts VALUES (5, 'tweak', 1700000000, NULL, 1);
            INSERT INTO clash_providers VALUES (7, 'rule', 'ads', '', 'domain', 'text', 1);
            INSERT INTO clash_providers VALUES (8, 'proxy', 'legacy', 'https://x.invalid', NULL, NULL, 2);
            PRAGMA user_version = 26;
            "#,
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
        put("config.json", br#"{"version":1,"currentProfileId":2}"#);
        put("database.sqlite", &std::fs::read(&db_path).unwrap());
        put("profiles/1.yaml", b"proxies: [{name: HK, type: direct}]\nproxy-groups: [{name: Proxy, type: select, proxies: [HK]}]\nrules: ['MATCH,Proxy']\n");
        put("scripts/5.js", b"function main(config) { return config }");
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
        let (count, notes) = crate::tools::restore_backup_with_notes(store, &mut settings, &archive).unwrap();
        assert_eq!(count, 2);
        assert!(notes.iter().any(|n| n.contains("config.json")), "{notes:?}");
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
