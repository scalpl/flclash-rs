//! Tools migrated from FlClash: portable configuration backups and YAML overrides.
//! Archive format is deliberately versioned; FlClash's SQLite backups are not interchangeable.
use crate::store::{validate_profile, Profile, Settings, Store};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

pub(crate) const MAX_ARCHIVE: u64 = 64 * 1024 * 1024;
#[path = "upstream_backup.rs"]
pub mod upstream_backup;
#[path = "upstream_export.rs"]
pub mod upstream_export;
#[derive(Serialize, Deserialize)]
struct SavedProfile {
    profile: Profile,
    yaml: String,
}
#[derive(Serialize, Deserialize, Default)]
pub(crate) struct Backup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mitm_modules: Option<crate::mitm::backup::Saved>,
    #[serde(default)]
    config_resources: Option<crate::configuration::Resources>,
    /// Shared local rule sets keep their rules in cache files: (id, content).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rule_set_contents: Vec<(String, String)>,
    format: String,
    version: u32,
    active: String,
    dark: bool,
    #[serde(default)]
    only_statistics_proxy: bool,
    #[serde(default)]
    open_logs: Option<bool>,
    #[serde(default)]
    theme_mode: Option<String>,
    close_to_tray: bool,
    #[serde(default)]
    auto_run: Option<bool>,
    #[serde(default)]
    silent_launch: bool,
    #[serde(default)]
    proxy_view: Option<crate::proxies::Preferences>,
    #[serde(default)]
    request_view: Option<crate::request_view::Preferences>,
    #[serde(default)]
    dashboard_view: Option<crate::dashboard_ui::Preferences>,
    #[serde(default)]
    proxy_behavior: Option<crate::selection::Preferences>,
    #[serde(default)]
    network: Option<crate::network::Network>,
    #[serde(default)]
    appearance: Option<crate::appearance::Appearance>,
    #[serde(default)]
    requests: Option<crate::http_prefs::Requests>,
    #[serde(default)]
    hosts: Option<Vec<(String, String)>>,
    #[serde(default)]
    append_system_dns: Option<bool>,
    #[serde(default)]
    exclude_ssids: Option<Vec<String>>,
    #[serde(default)]
    hotkeys: Option<Vec<crate::hotkeys::Binding>>,
    /// icon_sets.dart: the sets and recent icons (icon-sets.json).
    #[serde(default)]
    icon_sets: Option<crate::icon_sets::IconSets>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restore_strategy: Option<String>,
    /// An upstream backup's davProps; this program's own archives leave the
    /// account (its password is DPAPI-bound to this machine) out.
    #[serde(skip)]
    pub(crate) dav: Option<crate::webdav::Dav>,
    /// appSetting.autoCheckUpdate / updateChannel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_check_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update_channel: Option<String>,
    /// appSetting.developerMode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    developer_mode: Option<bool>,
    /// appSetting.trafficStatistics / usagePeriod (v0.9.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    traffic_statistics: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    usage_period: Option<String>,
    /// config.dart Tailscale. This program's own archives leave the auth key
    /// (DPAPI-bound to this machine) out, and restoring keeps the current one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) tailscale: Option<crate::tailscale::Tailscale>,
    /// appSetting.locale: "" for 默认; absent in backups made before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    locale: Option<String>,
    overrides: String,
    profiles: Vec<SavedProfile>,
}

pub fn overrides(store: &Store) -> Result<String> {
    let file = store.dir.join("overrides.yaml");
    if file.exists() {
        Ok(fs::read_to_string(file)?)
    } else {
        Ok("# 用户覆写：优先于订阅，控制器地址和独立端口由本程序管理。\n{}\n".into())
    }
}
pub fn parse_overrides(text: &str) -> Result<serde_yaml::Value> {
    if text.len() > 1024 * 1024 {
        bail!("覆写配置超过 1 MiB");
    }
    let value: serde_yaml::Value = serde_yaml::from_str(text).context("覆写 YAML 格式错误")?;
    if !value.is_mapping() {
        bail!("覆写配置必须是 YAML 对象");
    }
    for key in [
        "external-controller",
        "external-controller-tls",
        "external-controller-unix",
        "external-controller-pipe",
        "secret",
    ] {
        if value.get(key).is_some() {
            bail!("{key} 请通过内核连接设置管理");
        }
    }
    Ok(value)
}
pub fn merge(base: &mut serde_yaml::Value, patch: serde_yaml::Value) {
    if let (Some(base), Some(patch)) = (base.as_mapping_mut(), patch.as_mapping()) {
        for (key, value) in patch {
            if let Some(old) = base.get_mut(key) {
                if old.is_mapping() && value.is_mapping() {
                    merge(old, value.clone());
                    continue;
                }
            }
            base.insert(key.clone(), value.clone());
        }
    }
}
pub fn save_overrides(store: &Store, text: &str) -> Result<()> {
    parse_overrides(text)?;
    store.write("overrides.yaml", text.as_bytes())
}

pub fn create_backup(store: &Store, settings: &Settings, destination: &Path) -> Result<()> {
    if destination.exists() {
        bail!("备份文件已存在，请选择新文件名，避免覆盖已有备份");
    }
    let mut profiles = Vec::new();
    let mut total = 0;
    for profile in store.profiles()? {
        check_id(&profile.id)?;
        let path = store.dir.join(format!("profiles/{}.yaml", profile.id));
        total += fs::metadata(&path)?.len();
        if total > MAX_ARCHIVE / 2 {
            bail!("配置内容总计超过 32 MiB");
        }
        let yaml = fs::read_to_string(path)?;
        if yaml.len() > 4 * 1024 * 1024 {
            bail!("单个配置超过 4 MiB");
        }
        let mut sanitized = validate_profile(yaml.as_bytes())?;
        if let Some(map) = sanitized.as_mapping_mut() {
            for key in [
                "secret",
                "external-controller",
                "external-controller-tls",
                "external-controller-unix",
                "external-controller-pipe",
            ] {
                map.remove(serde_yaml::Value::String(key.into()));
            }
        }
        let yaml = serde_yaml::to_string(&sanitized)?;
        profiles.push(SavedProfile { profile, yaml });
    }
    if profiles.len() > 1000 {
        bail!("配置数量超过 1000");
    }
    if !settings.active_profile.is_empty()
        && !profiles
            .iter()
            .any(|p| p.profile.id == settings.active_profile)
    {
        bail!("当前选中的配置不存在，无法创建完整备份");
    }
    let backup = Backup {
        mitm_modules: crate::mitm::backup::capture(&store.dir, MAX_ARCHIVE as usize / 2)?,
        config_resources: Some(settings.config_resources.clone()),
        rule_set_contents: settings
            .config_resources
            .rule_providers
            .iter()
            .filter(|p| !p.is_remote() && p.is_text_content())
            .filter_map(|p| Some((p.id.clone(), fs::read_to_string(p.path(&store.dir)).ok()?)))
            .collect(),
        format: "flclash-rs-config".into(),
        version: 1,
        active: settings.active_profile.clone(),
        dark: settings.dark,
        only_statistics_proxy: settings.only_statistics_proxy,
        open_logs: Some(settings.open_logs),
        theme_mode: settings.theme_mode.clone(),
        close_to_tray: settings.close_to_tray,
        auto_run: settings.auto_run,
        silent_launch: settings.silent_launch,
        proxy_view: Some(crate::proxies::Preferences::from_settings(settings)),
        request_view: Some(settings.request_view.clone()),
        dashboard_view: Some(settings.dashboard_view.clone()),
        proxy_behavior: Some(settings.proxy_behavior.clone()),
        network: Some(settings.network.clone()),
        appearance: Some(settings.appearance.clone()),
        requests: Some(settings.requests.clone()),
        hosts: Some(settings.hosts.clone()),
        append_system_dns: Some(settings.append_system_dns),
        exclude_ssids: Some(settings.exclude_ssids.clone()),
        hotkeys: Some(settings.hotkeys.clone()),
        icon_sets: Some(crate::icon_sets::IconSets::load(&store.dir)),
        restore_strategy: Some(settings.restore_strategy.clone()),
        dav: None,
        auto_check_update: Some(settings.auto_check_update),
        update_channel: Some(settings.update_channel.clone()),
        developer_mode: Some(settings.developer_mode),
        traffic_statistics: Some(settings.traffic_statistics),
        usage_period: Some(settings.usage_period.clone()),
        tailscale: Some(crate::tailscale::Tailscale { auth_key: String::new(), ..settings.tailscale.clone() }),
        locale: Some(settings.locale.clone().unwrap_or_default()),
        overrides: overrides(store)?,
        profiles,
    };
    let bytes = serde_json::to_vec(&backup)?;
    if bytes.len() as u64 > MAX_ARCHIVE {
        bail!("备份超过 64 MiB");
    }
    if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    let mut archive = zip::ZipWriter::new(file);
    archive.start_file(
        "manifest.json",
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated),
    )?;
    archive.write_all(&bytes)?;
    archive.finish()?.sync_all()?;
    Ok(())
}

pub fn restore_backup(store: &Store, settings: &mut Settings, source: &Path) -> Result<usize> {
    restore_backup_with_notes(store, settings, source, RestoreMode::default()).map(|(count, _)| count)
}
/// The restore and, for an upstream FlClash backup, what it left out.
pub fn restore_backup_with_notes(store: &Store, settings: &mut Settings, source: &Path, mode: RestoreMode) -> Result<(usize, Vec<String>)> {
    if fs::metadata(source)?.len() > MAX_ARCHIVE {
        bail!("备份超过 64 MiB");
    }
    let mut archive = zip::ZipArchive::new(fs::File::open(source)?).context("无法读取 ZIP 备份")?;
    if upstream_backup::is_upstream(&mut archive) {
        let (backup, notes) = upstream_backup::convert(&mut archive, settings, overrides(store)?, &store.dir.join("tmp"))?;
        return apply_backup(store, settings, backup, mode).map(|count| (count, notes));
    }
    if archive.len() != 1 {
        bail!("这不是 FlClash RS 或原版 FlClash 的备份");
    }
    let mut bytes = Vec::new();
    archive
        .by_name("manifest.json")
        .context("缺少备份清单")?
        .take(MAX_ARCHIVE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ARCHIVE {
        bail!("解压内容超过 64 MiB");
    }
    let backup: Backup = serde_json::from_slice(&bytes).context("备份清单损坏")?;
    apply_backup(store, settings, backup, mode).map(|count| (count, Vec::new()))
}
/// backup_and_restore.dart's two choices: RestoreOption (仅恢复配置文件
/// leaves the app settings, config.json's part, as they are) and
/// appSetting.restoreStrategy (兼容 puts each item over the one with its id
/// and keeps the rest; 覆盖 replaces profiles, shared resources and MITM
/// modules with the backup's, database.restore isOverride).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestoreMode {
    pub only_profiles: bool,
    pub overwrite: bool,
}
impl RestoreMode {
    pub fn new(option: &str, strategy: &str) -> Self {
        Self { only_profiles: option == "profiles", overwrite: strategy == "override" }
    }
}

/// Files a restore writes, with what was there before, so a failed restore
/// puts them back and a finished one may drop what it replaced.
#[derive(Default)]
struct Writes {
    done: Vec<(std::path::PathBuf, Option<Vec<u8>>)>,
    committed: bool,
}
impl Writes {
    fn put(&mut self, path: std::path::PathBuf, bytes: &[u8]) -> Result<()> {
        if !self.done.iter().any(|(p, _)| *p == path) {
            let old = if path.exists() { Some(fs::read(&path)?) } else { None };
            self.done.push((path.clone(), old));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, bytes)?;
        Ok(())
    }
}
impl Drop for Writes {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for (path, old) in self.done.iter().rev() {
            let _ = match old {
                Some(bytes) => fs::write(path, bytes),
                None => fs::remove_file(path),
            };
        }
    }
}

fn apply_backup(store: &Store, settings: &mut Settings, backup: Backup, mode: RestoreMode) -> Result<usize> {
    if backup.format != "flclash-rs-config" || backup.version != 1 {
        bail!("不支持的备份格式或版本");
    }
    parse_overrides(&backup.overrides)?;
    if let Some(modules) = &backup.mitm_modules {
        modules.validate()?;
    }
    if backup.profiles.len() > 1000 {
        bail!("备份配置数量超过 1000");
    }
    let mut seen = std::collections::HashSet::new();
    for item in &backup.profiles {
        item.profile.extension.validate()?;
        check_id(&item.profile.id)?;
        if !seen.insert(&item.profile.id) {
            bail!("备份中存在重复配置 ID");
        }
        validate_profile(item.yaml.as_bytes())?;
        if item.yaml.len() > 4 * 1024 * 1024 {
            bail!("单个配置超过 4 MiB");
        }
    }
    if !backup.active.is_empty() && !seen.contains(&backup.active) {
        bail!("备份选中的配置不存在");
    }
    // Validate the complete archive first; items keep their ids, as the
    // database rows do upstream.
    let old_list = fs::read(store.dir.join("profiles.json")).ok();
    let old_overrides = overrides(store)?;
    let old_settings = settings.clone();
    let mut restored_settings = settings.clone();
    let existing_profiles = store.profiles()?;
    let mut list = if mode.overwrite { Vec::new() } else { existing_profiles.clone() };
    let mut replaced_sets = Vec::new();
    if mode.overwrite {
        let r = &mut restored_settings.config_resources;
        replaced_sets = std::mem::take(&mut r.rule_providers);
        r.local_proxies.clear();
        r.rules.clear();
        r.scripts.clear();
    }
    let mut writes = Writes::default();
    let mut local_names = std::collections::HashMap::new();
    let mut set_labels = std::collections::HashMap::new();
    // The backup's global rules, for profiles an older build saved.
    let backup_rule_ids: Vec<String> = backup
        .config_resources
        .as_ref()
        .map(|r| r.rules.iter().map(|rule| rule.id.clone()).collect())
        .unwrap_or_default();
    if let Some(mut resources) = backup.config_resources {
        resources.validate()?;
        crate::configuration::migrate_global_exits(&mut resources);
        let mut group_names = std::collections::HashSet::new();
        for profile in list.iter().filter(|p| p.custom && !seen.contains(&p.id)) {
            let raw = crate::profile_ops::raw(store, &profile.id)?;
            let y = validate_profile(&raw)?;
            for g in y["proxy-groups"].as_sequence().into_iter().flatten() {
                if let Some(name) = g["name"].as_str() {
                    group_names.insert(name.to_string());
                }
            }
        }
        for profile in backup.profiles.iter().filter(|p| p.profile.custom) {
            let y = validate_profile(profile.yaml.as_bytes())?;
            for g in y["proxy-groups"].as_sequence().into_iter().flatten() {
                if let Some(name) = g["name"].as_str() {
                    group_names.insert(name.to_string());
                }
            }
        }
        // Shared nodes have no id here: one with the same definition is
        // reused, one whose name is taken comes in renamed.
        for node in resources.local_proxies {
            let old = node["name"]
                .as_str()
                .context("备份节点名称无效")?
                .to_string();
            let (name, _) = crate::configuration::import_local(
                &mut restored_settings.config_resources,
                node.as_ref().clone(),
                &group_names,
            )?;
            local_names.insert(old, name);
        }
        // putAllWithBatch: the row with the same id is replaced.
        let held = &mut restored_settings.config_resources;
        for script in resources.scripts {
            match held.scripts.iter_mut().find(|s| s.id == script.id) {
                Some(slot) => *slot = script,
                None => held.scripts.push(script),
            }
        }
        for rule in resources.rules {
            match held.rules.iter_mut().find(|r| r.id == rule.id) {
                Some(slot) => *slot = rule,
                None => held.rules.push(rule),
            }
        }
        // Shared rule sets: the one with the same id is replaced; a remote
        // one already held under its url is reused; any other keeps its id
        // and takes a free label.
        for set in resources.rule_providers {
            let content = (!set.is_remote()).then(|| {
                backup
                    .rule_set_contents
                    .iter()
                    .find(|(id, _)| *id == set.id)
                    .map(|(_, c)| c.clone().into_bytes())
                    .unwrap_or_else(|| b"payload: []\n".to_vec())
            });
            let held = &mut restored_settings.config_resources.rule_providers;
            let mut next = set.clone();
            if set.is_remote() {
                next.last_update = 0;
            }
            if let Some(index) = held.iter().position(|p| p.id == set.id) {
                let others: Vec<_> = held.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, p)| p.clone()).collect();
                next.label = crate::rule_sets::free_label(&set.label, &others);
                held[index] = next.clone();
            } else if let Some(label) = held.iter().find(|p| set.is_remote() && p.url == set.url).map(|p| p.label.clone()) {
                set_labels.insert(set.label.clone(), label);
                continue;
            } else {
                next.label = crate::rule_sets::free_label(&set.label, held);
                held.push(next.clone());
            }
            if let Some(content) = content {
                writes.put(next.path(&store.dir), &content)?;
            }
            set_labels.insert(set.label.clone(), next.label.clone());
        }
        // Filters are app settings (config.json's part upstream), restored
        // with them as a whole.
        if !mode.only_profiles {
            restored_settings.config_resources.filters = resources.filters;
        }
    }
    if !mode.only_profiles {
        if let Some(view) = backup.proxy_view {
            view.restore(&mut restored_settings)?;
        }
        if let Some(view) = backup.request_view {
            view.validate()?;
            restored_settings.request_view = view;
        }
        if let Some(view) = backup.dashboard_view {
            view.validate()?;
            restored_settings.dashboard_view = view;
        }
        if let Some(behavior) = backup.proxy_behavior {
            behavior.validate()?;
            restored_settings.proxy_behavior = behavior;
        }
        if let Some(network) = backup.network {
            network.validate()?;
            restored_settings.network = network;
        }
        if let Some(appearance) = backup.appearance {
            appearance.validate()?;
            restored_settings.appearance = appearance;
        }
        if let Some(requests) = backup.requests {
            requests.validate()?;
            restored_settings.requests = requests;
        }
        if let Some(hosts) = backup.hosts {
            crate::hosts_ui::validate(&hosts)?;
            restored_settings.hosts = hosts;
        }
        if let Some(append) = backup.append_system_dns {
            restored_settings.append_system_dns = append;
        }
        if let Some(ssids) = backup.exclude_ssids {
            crate::on_demand::validate(&ssids)?;
            restored_settings.exclude_ssids = ssids;
        }
        if let Some(bindings) = backup.hotkeys {
            crate::hotkeys::validate(&bindings)?;
            restored_settings.hotkeys = bindings;
        }
        if let Some(strategy) = backup.restore_strategy.filter(|s| ["compatible", "override"].contains(&s.as_str())) {
            restored_settings.restore_strategy = strategy;
        }
        if let Some(auto) = backup.auto_check_update {
            restored_settings.auto_check_update = auto;
        }
        if let Some(on) = backup.developer_mode {
            restored_settings.developer_mode = on;
        }
        if let Some(on) = backup.traffic_statistics {
            restored_settings.traffic_statistics = on;
        }
        if let Some(period) = backup.usage_period.filter(|p| ["day", "week", "month"].contains(&p.as_str())) {
            restored_settings.usage_period = period;
        }
        if let Some(mut tailscale) = backup.tailscale {
            if tailscale.auth_key.is_empty() {
                tailscale.auth_key = restored_settings.tailscale.auth_key.clone();
            }
            restored_settings.tailscale = tailscale;
        }
        if let Some(channel) = backup.update_channel.filter(|c| ["stable", "pre"].contains(&c.as_str())) {
            restored_settings.update_channel = channel;
        }
        if let Some(locale) = backup.locale {
            restored_settings.locale = crate::i18n::stored(&locale).unwrap_or(None);
        }
        // applyRestore: config.davProps ?? the current account.
        if let Some(dav) = backup.dav {
            restored_settings.dav = Some(dav);
        }
    }
    let count = backup.profiles.len();
    let changed_sets: std::collections::HashMap<String, String> =
        set_labels.into_iter().filter(|(old, new)| old != new).collect();
    for mut item in backup.profiles.into_iter() {
        item.profile.extension.validate()?;
        if item.profile.custom {
            let mut y = validate_profile(item.yaml.as_bytes())?;
            let scoped_names = local_names.iter().filter(|(old, new)| crate::config_proxy_references::can_rename_node(&y, old, new)).map(|(old, new)| (old.clone(), new.clone())).collect();
            crate::config_proxy_references::rename_picks(&mut item.profile, &y, &scoped_names, false);
            crate::custom_profiles::rename_targets(&mut y, &scoped_names)?;
            crate::config_references::rename_rule_sets(&mut y, &changed_sets);
            item.yaml = serde_yaml::to_string(&y)?;
            item.profile.proxy_dialers = item
                .profile
                .proxy_dialers
                .into_iter()
                .map(|(k, v)| {
                    (
                        local_names.get(&k).cloned().unwrap_or(k),
                        scoped_names.get(&v).cloned().unwrap_or(v),
                    )
                })
                .collect();
        }
        item.profile
            .extension
            .merge_modes(backup_rule_ids.iter().map(String::as_str));
        item.profile.extension.migrate_exits();
        let scripts = &restored_settings.config_resources.scripts;
        if !scripts.iter().any(|s| s.id == item.profile.extension.script_id) {
            item.profile.extension.script_id.clear();
        }
        item.profile.extension.sync_mode();
        writes.put(store.dir.join(format!("profiles/{}.yaml", item.profile.id)), item.yaml.as_bytes())?;
        if item.profile.id == backup.active && !mode.only_profiles {
            restored_settings.active_profile = item.profile.id.clone();
        }
        match list.iter_mut().find(|p| p.id == item.profile.id) {
            Some(slot) => *slot = item.profile,
            None => list.push(item.profile),
        }
    }
    // A selection that went with the replaced profiles moves to the
    // backup's, or the first one.
    if !list.iter().any(|p| p.id == restored_settings.active_profile) {
        restored_settings.active_profile = if list.iter().any(|p| p.id == backup.active) {
            backup.active.clone()
        } else {
            list.first().map(|p| p.id.clone()).unwrap_or_default()
        };
    }
    if !mode.only_profiles {
        restored_settings.dark = backup.dark;
        restored_settings.only_statistics_proxy = backup.only_statistics_proxy;
        if let Some(open_logs) = backup.open_logs {
            restored_settings.open_logs = open_logs;
        }
        restored_settings.theme_mode = backup.theme_mode;
        restored_settings.close_to_tray = backup.close_to_tray;
        restored_settings.auto_run = backup.auto_run;
        restored_settings.silent_launch = backup.silent_launch;
    }
    let mut module_restore = match &backup.mitm_modules {
        Some(modules) => Some(modules.install(&store.dir, mode.overwrite)?),
        None if mode.overwrite => Some(crate::mitm::backup::Saved::default().install(&store.dir, true)?),
        None => None,
    };
    let old_icon_sets = fs::read(store.dir.join(crate::icon_sets::FILE)).ok();
    let result = (|| -> Result<()> {
        if !mode.only_profiles {
            save_overrides(store, &backup.overrides)?;
        }
        store.write("profiles.json", &serde_json::to_vec_pretty(&list)?)?;
        if let Some(restored) = backup.icon_sets {
            let mut sets = crate::icon_sets::IconSets::load(&store.dir);
            sets.merge(restored);
            sets.save(&store.dir)?;
        }
        store.save_settings(&restored_settings)
    })();
    if let Err(error) = result {
        *settings = old_settings;
        match &old_icon_sets {
            Some(bytes) => {
                let _ = store.write(crate::icon_sets::FILE, bytes);
            }
            None => {
                let _ = fs::remove_file(store.dir.join(crate::icon_sets::FILE));
            }
        }
        let _ = save_overrides(store, &old_overrides);
        let _ = store.write("profiles.json", old_list.as_deref().unwrap_or(b"[]"));
        let _ = store.save_settings(settings);
        return Err(error);
    }
    *settings = restored_settings;
    if let Some(restored) = &mut module_restore {
        restored.commit();
    }
    writes.committed = true;
    // 覆盖: what the backup did not bring back goes.
    if mode.overwrite {
        for profile in existing_profiles.iter().filter(|p| !list.iter().any(|kept| kept.id == p.id)) {
            let _ = fs::remove_file(store.dir.join(format!("profiles/{}.yaml", profile.id)));
        }
        let kept: Vec<_> = settings.config_resources.rule_providers.iter().map(|p| p.path(&store.dir)).collect();
        for set in replaced_sets.iter().filter(|p| !p.is_remote()) {
            let path = set.path(&store.dir);
            if !kept.contains(&path) {
                let _ = fs::remove_file(path);
            }
        }
    }
    // A backup made before the shared sets still carries in-profile ones.
    settings.config_resources.rule_sets_migrated = false;
    crate::rule_sets::migrate(store, settings)?;
    Ok(count)
}
fn check_id(id: &str) -> Result<()> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        bail!("非法配置 ID");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn temp() -> Store {
        let dir = std::env::temp_dir().join(format!(
            "flclash-tools-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("profiles")).unwrap();
        Store { dir }
    }
    #[test]
    fn restoring_old_backup_preserves_local_log_preference() {
        let target = temp();
        let mut manifest = serde_json::to_value(Backup {
            mitm_modules: None,
            restore_strategy: None,
            dav: None,
            auto_check_update: None,
            update_channel: None,
            developer_mode: None,
            traffic_statistics: None,
            usage_period: None,
            tailscale: None,
            locale: None,
            rule_set_contents: Vec::new(),
            format: "flclash-rs-config".into(),
            version: 1,
            active: String::new(),
            dark: false,
            only_statistics_proxy: false,
            open_logs: None,
            theme_mode: None,
            close_to_tray: true,
            auto_run: None,
            silent_launch: false,
            proxy_view: None,
            request_view: None,
            dashboard_view: None,
            proxy_behavior: None,
            network: None,
            appearance: None,
            requests: None,
            hosts: None,
            append_system_dns: None,
            exclude_ssids: None,
            hotkeys: None,
            icon_sets: None,
            config_resources: None,
            overrides: "{}".into(),
            profiles: vec![],
        })
        .unwrap();
        manifest.as_object_mut().unwrap().remove("open_logs");
        let path = target.dir.join("old.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        archive
            .start_file("manifest.json", zip::write::FileOptions::default())
            .unwrap();
        archive
            .write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        archive.finish().unwrap();
        let mut settings = Settings {
            open_logs: true,
            ..Default::default()
        };
        restore_backup(&target, &mut settings, &path).unwrap();
        assert!(settings.open_logs);
    }

    #[test]
    fn backup_roundtrip_keeps_local_credentials_and_existing_profiles() {
        let source = temp();
        let target = temp();
        let yaml = source.dir.join("source.yaml");
        fs::write(
            &yaml,
            "proxies: []\nrules: []\nsecret: never-export\nexternal-controller: 127.0.0.1:1234\n",
        )
        .unwrap();
        let profile = source.import("test", yaml.to_str().unwrap(), None).unwrap();
        source
            .update_proxy_state(&profile.id, |p| {
                p.current_group_name = "media".into();
                p.unfold_set.insert("media".into());
                p.selected_map.insert("media".into(), "DIRECT".into());
            })
            .unwrap();
        let settings = Settings {
            active_profile: profile.id,
            dark: true,
            auto_run: Some(true),
            silent_launch: true,
            only_statistics_proxy: true,
            open_logs: true,
            theme_mode: Some("dark".into()),
            proxy_layout: "标签页".into(),
            proxy_sort: "延迟".into(),
            hide_timeouts: true,
            proxy_behavior: crate::selection::Preferences {
                close_connections: false,
                delay_timeout: 1000,
            },
            request_view: crate::request_view::Preferences {
                recent: true,
                grouping: "app".into(),
                ..Default::default()
            },
            dashboard_view: crate::dashboard_ui::Preferences {
                widths: std::collections::BTreeMap::from([(
                    "live".into(),
                    std::collections::BTreeMap::from([("source".into(), 196.0)]),
                )]),
                ..Default::default()
            },
            network: crate::network::Network { stack: "gvisor".into(), keep_alive_idle: 60, ..Default::default() },
            appearance: crate::appearance::Appearance { pure_black: true, font_family: Some("Segoe UI".into()), text_scale_enable: true, text_scale: 1.2, primary_color: None, color_style: crate::theme_color::ColorStyle::Soft, ..Default::default() },
            secret: "never-export".into(),
            tailscale: crate::tailscale::Tailscale { enable: true, hostname: "desk".into(), auth_key: "tskey-never-export".into(), ..Default::default() },
            ..Default::default()
        };
        save_overrides(&source, "dns:\n  enable: true\n").unwrap();
        let mut icon_sets = crate::icon_sets::IconSets::default();
        crate::icon_sets::import_content(&mut icon_sets, "mine.json", r#"{"icons":[{"url":"https://e.test/A.png"}]}"#, 1).unwrap();
        icon_sets.record("https://e.test/A.png", 1);
        icon_sets.save(&source.dir).unwrap();
        let archive = source.dir.join("backup.zip");
        create_backup(&source, &settings, &archive).unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
        let mut manifest = String::new();
        zip.by_name("manifest.json")
            .unwrap()
            .read_to_string(&mut manifest)
            .unwrap();
        assert!(!manifest.contains("never-export"));
        assert!(!manifest.contains("authKey"), "the auth key stays on this machine");
        assert!(!manifest.contains("external-controller"));
        drop(zip);
        assert!(create_backup(&source, &settings, &archive).is_err());
        let mut local = Settings {
            endpoint: "http://127.0.0.1:19090".into(),
            secret: "local-secret".into(),
            tailscale: crate::tailscale::Tailscale { auth_key: "tskey-local".into(), ..Default::default() },
            ..Default::default()
        };
        assert_eq!(restore_backup(&target, &mut local, &archive).unwrap(), 1);
        assert_eq!(local.tailscale, crate::tailscale::Tailscale { auth_key: "tskey-local".into(), ..settings.tailscale.clone() });
        assert_eq!(local.secret, "local-secret");
        assert_eq!(local.endpoint, "http://127.0.0.1:19090");
        assert!(local.dark);
        assert!(local.auto_run_enabled());
        assert!(local.silent_launch);
        assert!(local.only_statistics_proxy);
        assert!(local.open_logs);
        assert_eq!(local.theme_mode, settings.theme_mode);
        assert_eq!(local.proxy_layout, "标签页");
        assert_eq!(local.proxy_sort, "延迟");
        assert!(local.hide_timeouts);
        assert_eq!(local.proxy_behavior, settings.proxy_behavior);
        assert_eq!(local.network, settings.network);
        assert_eq!(local.appearance, settings.appearance);
        assert_eq!(local.request_view, settings.request_view);
        assert_eq!(local.dashboard_view, settings.dashboard_view);
        let restored_sets = crate::icon_sets::IconSets::load(&target.dir);
        assert_eq!(restored_sets.sets.len(), 1);
        assert_eq!(restored_sets.sets[0].name, "mine");
        assert_eq!(restored_sets.records.len(), 1);
        assert_eq!(target.profiles().unwrap().len(), 1);
        let restored = target.profiles().unwrap().remove(0);
        assert_eq!(restored.current_group_name, "media");
        assert!(restored.unfold_set.contains("media"));
        assert_eq!(restored.selected_map["media"], "DIRECT");
        // backup_and_restore.dart RestoreStrategy.compatible: the same id is
        // updated in place, a profile the backup lacks stays.
        let yaml = target.dir.join("local.yaml");
        fs::write(&yaml, "proxies: []\nrules:\n  - MATCH,DIRECT\n").unwrap();
        let own = target.import("local", yaml.to_str().unwrap(), None).unwrap();
        restore_backup(&target, &mut local, &archive).unwrap();
        assert_eq!(target.profiles().unwrap().len(), 2);
        assert_eq!(overrides(&target).unwrap(), "dns:\n  enable: true\n");
        // RestoreOption.onlyProfiles leaves the app's settings alone.
        let mut fresh = Settings::default();
        restore_backup_with_notes(&target, &mut fresh, &archive, RestoreMode::new("profiles", "compatible")).unwrap();
        assert!(!fresh.dark && !fresh.silent_launch && fresh.proxy_layout != "标签页");
        assert_eq!(target.profiles().unwrap().len(), 2);
        // RestoreStrategy.override replaces the profiles and drops their files.
        let own_file = target.dir.join("profiles").join(format!("{}.yaml", own.id));
        assert!(own_file.exists());
        restore_backup_with_notes(&target, &mut local, &archive, RestoreMode::new("all", "override")).unwrap();
        let ids: Vec<_> = target.profiles().unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 1);
        assert_ne!(ids[0], own.id);
        assert!(!own_file.exists());
        assert!(local.dark);
    }
    #[test]
    fn overrides_merge_nested_and_cannot_change_controller() {
        assert!(parse_overrides("secret: unsafe").is_err());
        assert!(parse_overrides("- list").is_err());
        assert!(check_id("../settings").is_err());
        let mut base: serde_yaml::Value =
            serde_yaml::from_str("dns:\n  enable: true\n  ipv6: false").unwrap();
        merge(&mut base, parse_overrides("dns:\n  ipv6: true").unwrap());
        assert_eq!(base["dns"]["enable"].as_bool(), Some(true));
        assert_eq!(base["dns"]["ipv6"].as_bool(), Some(true));
    }
    #[test]
    fn invalid_archive_is_rejected_before_changing_configuration() {
        let target = temp();
        target.write("profiles.json", b"[]").unwrap();
        save_overrides(&target, "ipv6: false").unwrap();
        let backup = Backup {
            mitm_modules: None,
            restore_strategy: None,
            dav: None,
            auto_check_update: None,
            update_channel: None,
            developer_mode: None,
            traffic_statistics: None,
            usage_period: None,
            tailscale: None,
            locale: None,
            rule_set_contents: Vec::new(),
            config_resources: None,
            format: "flclash-rs-config".into(),
            version: 1,
            active: "../escape".into(),
            dark: true,
            theme_mode: None,
            only_statistics_proxy: false,
            open_logs: None,
            close_to_tray: false,
            auto_run: None,
            silent_launch: false,
            proxy_view: None,
            request_view: None,
            dashboard_view: None,
            proxy_behavior: None,
            network: None,
            appearance: None,
            requests: None,
            hosts: None,
            append_system_dns: None,
            exclude_ssids: None,
            hotkeys: None,
            icon_sets: None,
            overrides: "ipv6: true".into(),
            profiles: vec![SavedProfile {
                profile: Profile {
                    id: "../escape".into(),
                    name: "bad".into(),
                    source: "".into(),
                    ..Default::default()
                },
                yaml: "proxies: []".into(),
            }],
        };
        let path = target.dir.join("invalid.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("manifest.json", zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(&serde_json::to_vec(&backup).unwrap())
            .unwrap();
        zip.finish().unwrap();
        let mut settings = Settings::default();
        assert!(restore_backup(&target, &mut settings, &path).is_err());
        assert!(!settings.dark);
        assert_eq!(overrides(&target).unwrap(), "ipv6: false");
        assert!(target.profiles().unwrap().is_empty());
    }
}

/// FlClash v0.9.4 common/task.dart writes these app settings into every
/// runtime config: find-process-mode is always or strict (044f5b5: strict
/// by default, a saved off reads as strict) and geo auto update is on by
/// default every 24 hours (1b2ea11).
pub fn apply_app_settings(yaml: &mut serde_yaml::Value, overrides: &serde_yaml::Value) {
    yaml["find-process-mode"] = find_process_mode(overrides).into();
    let (enabled, hours) = geo_update(overrides);
    yaml["geo-auto-update"] = enabled.into();
    yaml["geo-update-interval"] = hours.into();
    let urls = crate::resources::GEO.iter().map(|g| (g.key.into(), crate::resources::geo_url(overrides, g).into()));
    yaml["geox-url"] = serde_yaml::Value::Mapping(urls.collect());
}

pub fn find_process_mode(overrides: &serde_yaml::Value) -> &'static str {
    if overrides["find-process-mode"].as_str() == Some("always") { "always" } else { "strict" }
}

/// PatchClashConfig.geoAutoUpdate / geoUpdateInterval: (enabled, hours).
pub fn geo_update(overrides: &serde_yaml::Value) -> (bool, u64) {
    let enabled = overrides["geo-auto-update"].as_bool().unwrap_or(true);
    let hours = overrides["geo-update-interval"].as_u64()
        .filter(|h| (1..=crate::resources::MAX_GEO_HOURS).contains(h)).unwrap_or(24);
    (enabled, hours)
}

#[cfg(test)]
mod app_setting_tests {
    #[test]
    fn app_settings_follow_v094_defaults() {
        let mut yaml = serde_yaml::Value::Mapping(Default::default());
        yaml["find-process-mode"] = "off".into();
        super::apply_app_settings(&mut yaml, &serde_yaml::from_str("{}").unwrap());
        assert_eq!(yaml["find-process-mode"], "strict");
        assert_eq!(yaml["geo-auto-update"], true);
        assert_eq!(yaml["geo-update-interval"], 24);
        assert_eq!(yaml["geox-url"]["geosite"], crate::resources::GEO[3].url);
        let overrides = serde_yaml::from_str("find-process-mode: always\ngeo-auto-update: false\ngeo-update-interval: 6").unwrap();
        super::apply_app_settings(&mut yaml, &overrides);
        assert_eq!(yaml["find-process-mode"], "always");
        assert_eq!(yaml["geo-auto-update"], false);
        assert_eq!(yaml["geo-update-interval"], 6);
        let off = serde_yaml::from_str("find-process-mode: off\ngeo-update-interval: 0").unwrap();
        assert_eq!(super::find_process_mode(&off), "strict");
        assert_eq!(super::geo_update(&off), (true, 24));
        let invalid = serde_yaml::from_str("geo-update-interval: 18446744073709551615").unwrap();
        super::apply_app_settings(&mut yaml, &invalid);
        assert_eq!(yaml["geo-update-interval"], 24);
    }
}
