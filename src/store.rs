use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub config_resources: crate::configuration::Resources,
    pub endpoint: String,
    pub core_path: String,
    pub active_profile: String,
    pub dark: bool,
    pub only_statistics_proxy: bool,
    /// Not in upstream (user-approved 2026-12-06): the program editor pages
    /// hand their drafts to; empty uses the system's default for the file type.
    pub external_editor: String,
    /// appSetting.developerMode: shows 开发者模式 under 工具 → 其他.
    pub developer_mode: bool,
    /// appSetting.trafficStatistics (v0.9.6): 流量统计, on by default.
    pub traffic_statistics: bool,
    /// appSetting.usagePeriod: day, week or month on 流量统计.
    pub usage_period: String,
    pub open_logs: bool,
    #[serde(default)]
    pub theme_mode: Option<String>,
    pub managed_port: Option<u16>,
    pub close_to_tray: bool,
    #[serde(default)]
    pub auto_run: Option<bool>,
    pub silent_launch: bool,
    pub auto_launch: bool,
    /// appSetting.acceptedDisclaimerVersion.
    pub accepted_disclaimer: u32,
    pub event_core: bool,
    pub proxy_layout: String,
    pub proxy_sort: String,
    pub proxy_density: String,
    pub proxy_card: String,
    pub proxy_icon: String,
    pub hide_timeouts: bool,
    pub request_view: crate::request_view::Preferences,
    pub dashboard_view: crate::dashboard_ui::Preferences,
    pub proxy_behavior: crate::selection::Preferences,
    pub hotkeys: Vec<crate::hotkeys::Binding>,
    /// The app's own `mitm` section; the fixed upstream core has no handler yet.
    pub mitm: crate::mitm::Mitm,
    /// config.dart Tailscale (v0.9.6): the app's tailnet, sent to the core as
    /// `mesh.tailscale`.
    pub tailscale: crate::tailscale::Tailscale,
    /// network.dart's desktop rows.
    pub network: crate::network::Network,
    /// theme.dart: pure black, font and text scale.
    pub appearance: crate::appearance::Appearance,
    /// general.dart's 请求 section: user agents and certificate checking.
    pub requests: crate::http_prefs::Requests,
    /// patchClashConfig.hosts, in the order they were added.
    pub hosts: Vec<(String, String)>,
    /// networkSetting.appendSystemDns.
    pub append_system_dns: bool,
    /// port_form.dart's HTTP, SOCKS, redir and TProxy ports beside the
    /// managed mixed port.
    pub inbound_ports: crate::ports::InboundPorts,
    /// on_demand.dart excludeSSIDs.
    pub exclude_ssids: Vec<String>,
    /// general.dart externalController: the owned core's controller on
    /// 127.0.0.1:9090 with the secret shown in 常规; off, a private port
    /// with a hidden random secret. Machine-local, not backed up.
    pub external_controller: bool,
    pub external_controller_cors: bool,
    /// backup_and_restore.dart: the bound WebDAV account (DAVProps).
    /// Machine-local, not backed up.
    #[serde(default)]
    pub dav: Option<crate::webdav::Dav>,
    /// appSetting.restoreStrategy: "compatible" or "override".
    #[serde(default = "default_restore_strategy")]
    pub restore_strategy: String,
    /// appSetting.autoCheckUpdate (on by default) and updateChannel
    /// ("stable" or "pre").
    #[serde(default = "default_auto_update")]
    pub auto_check_update: bool,
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
    /// appSetting.locale: a supported locale code, or None for 默认 (the
    /// system language).
    #[serde(default)]
    pub locale: Option<String>,
    // Authentication stays in memory. Supply MIHOMO_SECRET or enter it in Settings.
    #[serde(skip)]
    pub secret: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            config_resources: crate::configuration::Resources { filters: crate::filters::defaults(), ..Default::default() },
            endpoint: "http://127.0.0.1:9090".into(),
            core_path: crate::bootstrap::bundled_core()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            active_profile: String::new(),
            dark: false,
            only_statistics_proxy: false,
            external_editor: String::new(),
            developer_mode: false,
            traffic_statistics: true,
            usage_period: "day".into(),
            open_logs: false,
            theme_mode: Some("system".into()),
            managed_port: None,
            close_to_tray: true,
            auto_run: Some(false),
            silent_launch: false,
            auto_launch: false,
            accepted_disclaimer: 0,
            event_core: true,
            proxy_layout: "列表".into(),
            proxy_sort: "默认".into(),
            proxy_density: "标准".into(),
            proxy_card: "标准".into(),
            proxy_icon: "色块".into(),
            hide_timeouts: false,
            request_view: Default::default(),
            dashboard_view: Default::default(),
            proxy_behavior: Default::default(),
            hotkeys: Vec::new(),
            mitm: Default::default(),
            tailscale: Default::default(),
            network: Default::default(),
            appearance: Default::default(),
            requests: Default::default(),
            hosts: Vec::new(),
            append_system_dns: false,
            inbound_ports: Default::default(),
            exclude_ssids: Vec::new(),
            external_controller: false,
            external_controller_cors: false,
            dav: None,
            restore_strategy: default_restore_strategy(),
            auto_check_update: true,
            update_channel: default_update_channel(),
            locale: None,
            secret: std::env::var("MIHOMO_SECRET").unwrap_or_default(),
        }
    }
}
impl Settings {
    pub fn auto_run_enabled(&self) -> bool {
        self.auto_run.unwrap_or(true)
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SubscriptionInfo {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    pub expire: u64,
}
fn default_update_channel() -> String {
    "stable".into()
}
fn default_restore_strategy() -> String {
    "compatible".into()
}
fn default_auto_update() -> bool {
    true
}
fn default_update_minutes() -> u64 {
    1440
}
/// models/profile.dart ageSecretKey, kept in profiles.json only as a
/// DPAPI blob for this user and machine. A blob another machine wrote (for
/// example from a restored backup) reads as no key, so the next update asks
/// for it again instead of failing to load every profile.
pub(crate) mod protected_key {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(key: &str, serializer: S) -> Result<S::Ok, S::Error> {
        let blob = crate::credentials::protect(key).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&blob.iter().map(|b| format!("{b:02x}")).collect::<String>())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?.unwrap_or_default();
        let bytes: Option<Vec<u8>> = (text.len() % 2 == 0)
            .then(|| {
                (0..text.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
                    .collect()
            })
            .flatten();
        Ok(bytes
            .filter(|b| !b.is_empty())
            .and_then(|b| crate::credentials::unprotect(&b).ok())
            .unwrap_or_default())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    #[serde(
        default,
        rename = "age_secret_key_dpapi",
        with = "protected_key",
        skip_serializing_if = "String::is_empty"
    )]
    pub age_secret_key: String,
    #[serde(default)]
    pub proxy_dialers: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub extension: crate::configuration::Extension,
    #[serde(default)]
    pub custom: bool,
    pub id: String,
    pub name: String,
    pub source: String,
    #[serde(default = "default_auto_update")]
    pub auto_update: bool,
    #[serde(default = "default_update_minutes")]
    pub update_minutes: u64,
    #[serde(default)]
    pub last_update: Option<u64>,
    #[serde(default)]
    pub subscription: Option<SubscriptionInfo>,
    #[serde(default)]
    pub current_group_name: String,
    #[serde(default)]
    pub selected_map: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub unfold_set: std::collections::HashSet<String>,
    /// clash_config.dart ProfileOverrides.tailscaleDialerProxy: the group or
    /// node Tailscale dials through while this profile runs.
    #[serde(default, rename = "tailscale-dialer-proxy", skip_serializing_if = "Option::is_none")]
    pub tailscale_dialer_proxy: Option<String>,
    /// profile.dart trustInbounds ("信任此订阅"): a subscription keeps its
    /// inbounds (source_restrict).
    #[serde(default, rename = "trust-inbounds", skip_serializing_if = "std::ops::Not::not")]
    pub trust_inbounds: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            age_secret_key: String::new(),
            proxy_dialers: Default::default(),
            extension: Default::default(),
            custom: false,
            id: String::new(),
            name: String::new(),
            source: String::new(),
            auto_update: true,
            update_minutes: 1440,
            last_update: None,
            subscription: None,
            current_group_name: String::new(),
            selected_map: Default::default(),
            unfold_set: Default::default(),
            tailscale_dialer_proxy: None,
            trust_inbounds: false,
        }
    }
}
impl Profile {
    pub fn remote(&self) -> bool {
        url::Url::parse(&self.source)
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
    }
    pub fn due(&self, now: u64) -> bool {
        self.remote()
            && self.auto_update
            && self.update_minutes > 0
            && self.last_update.is_none_or(|last| {
                now >= last.saturating_add(self.update_minutes.saturating_mul(60))
            })
    }
}

pub struct Store {
    pub dir: PathBuf,
}
impl Store {
    pub fn new() -> Result<Self> {
        let dir = if let Some(dir) = std::env::var_os("FLCLASH_RS_HOME") {
            PathBuf::from(dir)
        } else {
            crate::installed::home(&std::env::current_exe()?)?
        };
        fs::create_dir_all(dir.join("profiles"))?;
        Ok(Self { dir })
    }
    pub fn settings(&self) -> Result<Settings> {
        let file = self.dir.join("settings.json");
        if !file.exists() {
            return Ok(Settings::default());
        }
        let mut settings: Settings = serde_json::from_slice(&fs::read(file)?)
            .context("设置文件损坏，请检查 settings.json")?;
        settings.appearance.migrate_colors();
        // v0.9.4 609dfc3: a mixed port of 0 is never kept.
        if settings.managed_port == Some(0) {
            settings.managed_port = None;
        }
        settings.secret = match std::env::var("MIHOMO_SECRET") {
            Ok(secret) => secret,
            Err(_) if self.dir.join("secret.dpapi").is_file() => {
                crate::credentials::unprotect(&fs::read(self.dir.join("secret.dpapi"))?)?
            }
            Err(_) => String::new(),
        };
        if settings.core_path.is_empty()
            || (settings.managed_port.is_some() && !Path::new(&settings.core_path).is_file())
        {
            settings.core_path = Settings::default().core_path;
        }
        settings.request_view.validate()?;
        settings.config_resources.validate()?;
        settings.proxy_behavior.validate()?;
        crate::hotkeys::validate(&settings.hotkeys)?;
        Ok(settings)
    }
    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        s.config_resources.validate()?;
        s.request_view.validate()?;
        s.proxy_behavior.validate()?;
        crate::hotkeys::validate(&s.hotkeys)?;
        s.requests.validate()?;
        crate::hosts_ui::validate(&s.hosts)?;
        crate::on_demand::validate(&s.exclude_ssids)?;
        if !s.secret.is_empty() {
            self.write("secret.dpapi", &crate::credentials::protect(&s.secret)?)?;
        } else if self.dir.join("secret.dpapi").exists() {
            fs::remove_file(self.dir.join("secret.dpapi"))?;
        }
        self.write("settings.json", &serde_json::to_vec_pretty(s)?)?;
        crate::http_prefs::install(&s.requests);
        Ok(())
    }
    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let file = self.dir.join("profiles.json");
        if !file.exists() {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&fs::read(file)?).context("配置列表损坏")
    }
    /// addProfilesFromLinks takes its ids up front, so the list keeps the
    /// order of the links however their downloads end.
    pub fn order_batch(&self, ids: &[String]) -> Result<()> {
        let mut profiles = self.profiles()?;
        let at = |p: &Profile| ids.iter().position(|id| *id == p.id);
        let slots: Vec<usize> = (0..profiles.len()).filter(|i| at(&profiles[*i]).is_some()).collect();
        let mut batch: Vec<Profile> = slots.iter().map(|i| profiles[*i].clone()).collect();
        batch.sort_by_key(at);
        if slots.iter().zip(&batch).all(|(i, p)| profiles[*i].id == p.id) {
            return Ok(());
        }
        for (slot, profile) in slots.into_iter().zip(batch) {
            profiles[slot] = profile;
        }
        self.write("profiles.json", &serde_json::to_vec_pretty(&profiles)?)
    }
    pub fn update_proxy_state(&self, id: &str, edit: impl FnOnce(&mut Profile)) -> Result<()> {
        if id.is_empty() {
            return Ok(());
        }
        let mut profiles = self.profiles()?;
        let profile = profiles
            .iter_mut()
            .find(|p| p.id == id)
            .context("配置不存在")?;
        edit(profile);
        self.write("profiles.json", &serde_json::to_vec_pretty(&profiles)?)
    }
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let target = self.dir.join(name);
        let tmp = target.with_extension("tmp");
        fs::write(&tmp, bytes)?;
        if let Err(error) = fs::rename(&tmp, target) {
            let _ = fs::remove_file(&tmp);
            return Err(error.into());
        }
        Ok(())
    }
    pub fn commit_configuration_files(
        &self,
        settings: &Settings,
        profiles: &[Profile],
        runtime: Option<&[u8]>,
        edits: &[(String, Vec<u8>)],
    ) -> Result<()> {
        settings.config_resources.validate()?;
        for p in profiles {
            p.extension.validate()?;
        }
        let settings_json = serde_json::to_vec_pretty(settings)?;
        let profiles_json = serde_json::to_vec_pretty(profiles)?;
        let mut names = Vec::new();
        for (id, raw) in edits {
            if id.is_empty()
                || !id.bytes().all(|b| b.is_ascii_digit())
                || !profiles.iter().any(|p| &p.id == id)
            {
                bail!("无效配置 ID");
            }
            validate_profile(raw)?;
            names.push(format!("profiles/{id}.yaml"));
        }
        let mut writes = vec![
            ("settings.json", settings_json.as_slice()),
            ("profiles.json", profiles_json.as_slice()),
        ];
        for ((_, bytes), name) in edits.iter().zip(names.iter()) {
            writes.push((name.as_str(), bytes.as_slice()));
        }
        if let Some(runtime) = runtime {
            writes.push(("runtime.yaml", runtime));
        }
        let backups: Vec<_> = writes
            .iter()
            .map(|(name, _)| {
                let p = self.dir.join(name);
                if p.exists() {
                    fs::read(p).map(Some)
                } else {
                    Ok(None)
                }
            })
            .collect::<std::io::Result<_>>()?;
        for (i, (name, bytes)) in writes.iter().enumerate() {
            if let Err(error) = self.write(name, bytes) {
                for n in (0..i).rev() {
                    match &backups[n] {
                        Some(old) => self.write(writes[n].0, old)?,
                        None => fs::remove_file(self.dir.join(writes[n].0))?,
                    }
                }
                return Err(error.context("配置保存失败，已恢复旧设置"));
            }
        }
        Ok(())
    }
    pub fn import(&self, name: &str, source: &str, update: Option<&str>) -> Result<Profile> {
        let source = source.trim();
        if source.is_empty() {
            bail!("请输入订阅 URL 或本地 YAML 文件路径");
        }
        let content = if source.starts_with("https://") || source.starts_with("http://") {
            use std::io::Read;
            let response = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs())
                .build()?
                .get(source)
                .header("User-Agent", crate::http_prefs::user_agent())
                .send()
                .and_then(|response| response.error_for_status())
                .map_err(crate::network_error::transport)?;
            let mut content = Vec::new();
            response
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut content)?;
            content
        } else {
            let path = Path::new(source.trim_matches('"'));
            if fs::metadata(path)?.len() > 4 * 1024 * 1024 {
                bail!("配置文件超过 4 MiB");
            }
            fs::read(path).context("无法读取配置文件")?
        };
        if content.len() > 4 * 1024 * 1024 {
            bail!("订阅内容超过 4 MiB");
        }
        validate_profile(&content)?;
        let id = update.map(str::to_owned).unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
                .to_string()
        });
        if !id.chars().all(|c| c.is_ascii_digit()) {
            bail!("无效配置 ID");
        }
        let previous = self
            .profiles()?
            .into_iter()
            .find(|p| p.id == id)
            .unwrap_or_default();
        let profile = Profile {
            id: id.clone(),
            name: if name.trim().is_empty() {
                "未命名配置".into()
            } else {
                name.trim().into()
            },
            source: source.into(),
            last_update: Some(crate::subscriptions::unix_now()),
            ..previous
        };
        let mut profiles = self.profiles()?;
        profiles.retain(|p| p.id != id);
        profiles.push(profile.clone());
        self.write(&format!("profiles/{id}.yaml"), &content)?;
        self.write("profiles.json", &serde_json::to_vec_pretty(&profiles)?)?;
        Ok(profile)
    }
    pub fn commit_profile(
        &self,
        profile: &Profile,
        content: &[u8],
        runtime: Option<&[u8]>,
    ) -> Result<()> {
        if profile.id.is_empty() || !profile.id.chars().all(|c| c.is_ascii_digit()) {
            bail!("无效配置 ID");
        }
        validate_profile(content)?;
        let mut list = self.profiles()?;
        if let Some(current) = list.iter_mut().find(|p| p.id == profile.id) {
            *current = profile.clone();
        } else {
            list.push(profile.clone());
        }
        let metadata = serde_json::to_vec_pretty(&list)?;
        let name = format!("profiles/{}.yaml", profile.id);
        let mut writes = vec![
            (name.as_str(), content),
            ("profiles.json", metadata.as_slice()),
        ];
        if let Some(runtime) = runtime {
            writes.push(("runtime.yaml", runtime));
        }
        let mut backups = Vec::new();
        for (name, _) in &writes {
            let path = self.dir.join(name);
            backups.push(if path.exists() {
                Some(fs::read(path)?)
            } else {
                None
            });
        }
        for (index, (name, bytes)) in writes.iter().enumerate() {
            if let Err(error) = self.write(name, bytes) {
                let mut rollback_failed = false;
                for prior in (0..index).rev() {
                    let target = writes[prior].0;
                    let result = if let Some(old) = &backups[prior] {
                        self.write(target, old)
                    } else {
                        fs::remove_file(self.dir.join(target)).map_err(Into::into)
                    };
                    rollback_failed |= result.is_err();
                }
                if rollback_failed {
                    bail!("配置保存失败且部分文件恢复失败：{error}");
                }
                return Err(error.context("配置保存失败，已保留旧文件"));
            }
        }
        Ok(())
    }
    pub fn remove_profile(
        &self,
        id: &str,
        settings: Option<&Settings>,
        runtime: Option<&[u8]>,
    ) -> Result<()> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            bail!("无效配置 ID");
        }
        let mut profiles = self.profiles()?;
        let count = profiles.len();
        profiles.retain(|p| p.id != id);
        if profiles.len() == count {
            bail!("配置不存在");
        }
        let metadata = serde_json::to_vec_pretty(&profiles)?;
        let settings_bytes = settings.map(serde_json::to_vec_pretty).transpose()?;
        let file = format!("profiles/{id}.yaml");
        let mut changes = vec![("profiles.json", Some(metadata.as_slice()))];
        if let Some(bytes) = &settings_bytes {
            changes.push(("settings.json", Some(bytes.as_slice())));
        }
        if let Some(bytes) = runtime {
            changes.push(("runtime.yaml", Some(bytes)));
        } else if settings.is_some_and(|s| s.active_profile.is_empty()) {
            changes.push(("runtime.yaml", None));
        }
        changes.push((&file, None));
        let backups: Vec<_> = changes
            .iter()
            .map(|(name, _)| {
                let path = self.dir.join(name);
                if path.exists() {
                    fs::read(path).map(Some)
                } else {
                    Ok(None)
                }
            })
            .collect::<std::io::Result<_>>()?;
        for (index, (name, bytes)) in changes.iter().enumerate() {
            let result = match bytes {
                Some(bytes) => self.write(name, bytes),
                None => {
                    let path = self.dir.join(name);
                    if path.exists() {
                        fs::remove_file(path).map_err(Into::into)
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(error) = result {
                let mut failed = false;
                for prior in (0..index).rev() {
                    let name = changes[prior].0;
                    let result = match &backups[prior] {
                        Some(bytes) => self.write(name, bytes),
                        None => {
                            let path = self.dir.join(name);
                            if path.exists() {
                                fs::remove_file(path).map_err(Into::into)
                            } else {
                                Ok(())
                            }
                        }
                    };
                    failed |= result.is_err();
                }
                if failed {
                    bail!("删除失败且部分文件恢复失败，请检查数据目录：{error}");
                }
                return Err(error.context("删除失败，已保留原配置"));
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn configure_profile(
        &self,
        id: &str,
        name: &str,
        source: &str,
        auto: bool,
        minutes: &str,
    ) -> Result<Profile> {
        let mut list = self.profiles()?;
        let current = list.iter_mut().find(|p| p.id == id).context("配置不存在")?;
        Self::configure_profile_value(current, name, source, auto, minutes)?;
        let saved = current.clone();
        self.write("profiles.json", &serde_json::to_vec_pretty(&list)?)?;
        Ok(saved)
    }
    pub fn configure_profile_value(
        current: &mut Profile,
        name: &str,
        source: &str,
        auto: bool,
        minutes: &str,
    ) -> Result<()> {
        let source = source.trim();
        if current.remote()
            && !url::Url::parse(source)
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        {
            bail!("请输入有效的 HTTP(S) 订阅 URL");
        }
        if !current.remote() && source != current.source {
            bail!("本地配置来源不能改为订阅地址，请另行导入");
        }
        let interval = minutes
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0 && n.checked_mul(60).is_some());
        if auto && current.remote() && interval.is_none() {
            bail!("自动更新间隔必须为正整数分钟");
        }
        let interval = interval.unwrap_or(current.update_minutes);
        if current.source != source {
            current.last_update = None;
            current.subscription = None;
        }
        current.source = source.into();
        current.name = if name.trim().is_empty() {
            url::Url::parse(source)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| "未命名配置".into())
        } else {
            name.trim().into()
        };
        current.auto_update = auto && current.remote();
        current.update_minutes = interval;
        Ok(())
    }
    pub fn reorder_profiles(&self, ids: &[String]) -> Result<()> {
        let latest = self.profiles()?;
        let mut seen = std::collections::HashSet::new();
        let mut next = Vec::new();
        for id in ids {
            if !seen.insert(id.as_str()) {
                bail!("配置排序包含重复项目");
            }
            if let Some(profile) = latest.iter().find(|p| &p.id == id) {
                next.push(profile.clone());
            }
        }
        // Same as upstream: keep concurrent additions, skip removed entries.
        next.extend(latest.into_iter().filter(|p| !seen.contains(p.id.as_str())));
        self.write("profiles.json", &serde_json::to_vec_pretty(&next)?)
    }
    pub fn runtime(&self, settings: &Settings) -> Result<PathBuf> {
        if settings.active_profile.is_empty() {
            bail!("请先导入并选择配置");
        }
        if !settings.active_profile.chars().all(|c| c.is_ascii_digit()) {
            bail!("无效配置 ID");
        }
        let raw = fs::read(
            self.dir
                .join(format!("profiles/{}.yaml", settings.active_profile)),
        )?;
        let bytes = self.runtime_content(settings, &raw)?;
        self.write("runtime.yaml", &bytes)?;
        Ok(self.dir.join("runtime.yaml"))
    }
    pub fn runtime_content(&self, settings: &Settings, raw: &[u8]) -> Result<Vec<u8>> {
        let profile = self
            .profiles()?
            .into_iter()
            .find(|p| p.id == settings.active_profile)
            .unwrap_or_default();
        self.runtime_with_profile(settings, raw, &profile)
    }
    pub fn runtime_with_profile(
        &self,
        settings: &Settings,
        raw: &[u8],
        profile: &Profile,
    ) -> Result<Vec<u8>> {
        self.runtime_with_profiles(settings, raw, profile, &self.profiles()?)
    }
    pub fn runtime_with_profiles(
        &self,
        settings: &Settings,
        raw: &[u8],
        profile: &Profile,
        profiles: &[Profile],
    ) -> Result<Vec<u8>> {
        let mut yaml = validate_profile(raw)?;
        if !profile.custom {
            crate::configuration::script(
                &mut yaml,
                &profile.extension,
                &settings.config_resources,
            )?;
        }
        let overrides = crate::tools::parse_overrides(&crate::tools::overrides(self)?)?;
        // recipe.dart sourceRecipeOf (16ffb0a): the source's permissions
        // apply once, after the override script and before the app's own.
        let losses = crate::source_restrict::restrict(&mut yaml, crate::source_restrict::Source::of(profile));
        crate::source_restrict::record(crate::source_restrict::ignored(&losses, &overrides));
        let url = url::Url::parse(&settings.endpoint)?;
        if !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
            bail!("启动本地内核时控制器必须使用 127.0.0.1 或 localhost");
        }
        yaml["external-controller"] = format!("127.0.0.1:{}", url.port().unwrap_or(9090)).into();
        yaml["secret"] = settings.secret.clone().into();
        if let Some(port) = settings.managed_port {
            crate::bootstrap::isolate_network(&mut yaml, port);
        }
        // Isolate inherited subscription listeners first. Explicit user settings may then
        // enable LAN/TUN/DNS; the managed proxy port and controller stay authoritative.
        let mut app = overrides.clone();
        if let Some(map) = app.as_mapping_mut() {
            map.shift_remove("dns");
        }
        if profile.custom {
            // profile.dart setupState: the app DNS covers subscription and
            // file profiles only, and a custom profile's own TUN keys win
            // over the app's (ProfileOverrides.overAppTun); NTP and the
            // sniffer have no app-wide page.
            let own: Vec<(&str, serde_yaml::Value)> = ["tun", "ntp", "sniffer"]
                .into_iter()
                .filter_map(|k| yaml.get(k).filter(|v| v.is_mapping()).map(|v| (k, v.clone())))
                .collect();
            crate::network::Network::before_overrides(&mut yaml);
            // customDnsEnabled: the profile's DNS keys go over the default section.
            let dns = yaml.as_mapping_mut().and_then(|map| map.shift_remove("dns"));
            crate::dns_section::apply(&mut yaml, dns.as_ref(), settings.append_system_dns);
            crate::tools::merge(&mut yaml, app);
            for (key, mut value) in own {
                if key == "tun" {
                    // The TUN switch stays with the app (isolate_network /
                    // the dashboard toggle).
                    if let Some(m) = value.as_mapping_mut() {
                        m.shift_remove("enable");
                    }
                }
                let mut patch = serde_yaml::Mapping::new();
                patch.insert(key.into(), value);
                crate::tools::merge(&mut yaml, patch.into());
            }
        } else {
            crate::network::Network::before_overrides(&mut yaml);
            crate::dns_section::apply(&mut yaml, overrides.get("dns"), settings.append_system_dns);
            crate::tools::merge(&mut yaml, app);
        }
        settings.network.after_overrides(&mut yaml);
        crate::tools::apply_app_settings(&mut yaml, &overrides);
        // PatchClashConfig.forTrafficStatistics: statistics rank by app, which
        // takes a process lookup for every connection. Only Concord records
        // them, so the Go cores keep the saved mode.
        if settings.traffic_statistics && settings.event_core && crate::concord_host::executable().is_some() {
            yaml["find-process-mode"] = "always".into();
        }
        // task.dart (v0.9.4 5766b05): module hosts and DNS edits go over the
        // profile and the app's overrides; their TUN routes feed only
        // Android's VPN upstream.
        // task.dart: the app's hosts over the profile's, then the modules'.
        crate::hosts_ui::apply(&mut yaml, &settings.hosts);
        // recipe.dart (v0.9.7): Concord applies its modules' rules, rule sets,
        // DNS and hosts itself; the TUN routes stay the host's.
        let concord = settings.event_core && crate::concord_host::executable().is_some();
        let modules = crate::mitm::runtime::network(&self.dir, settings.mitm.enable)?.0;
        if concord {
            modules.apply_to_tun(&mut yaml);
        } else {
            modules.apply(&mut yaml);
        }
        // recipe.dart: the app's section is written over every profile's
        // `mitm`, so a profile never turns MITM on. Only Concord reads it;
        // for the other cores this app's own proxy reads the settings.
        if let Some(map) = yaml.as_mapping_mut() {
            map.remove(serde_yaml::Value::String("mitm".into()));
        }
        if !profile.custom {
            crate::configuration::rules(&mut yaml, &profile.extension, &settings.config_resources, settings.tailscale.enable)?;
        }
        // FlClash common/task.dart: choices belong to the host profile, not
        // mihomo's shared cache keyed only by group name.
        if !yaml["profile"].is_mapping() {
            yaml["profile"] = serde_yaml::Mapping::new().into();
        }
        yaml["profile"]["store-selected"] = false.into();
        // task.dart: rawConfig['global-ua'] = globalUa ?? defaultUA.
        yaml["global-ua"] = settings.requests.ua().into();
        if let Some(port) = settings.managed_port {
            yaml["mixed-port"] = port.into();
            for (key, port) in settings.inbound_ports.keys() {
                yaml[key] = port.into();
            }
            if overrides["allow-lan"].as_bool() == Some(true)
                && overrides.get("bind-address").is_none()
            {
                yaml["bind-address"] = "*".into();
            }
        }
        // Never inherit an exposed API, unix socket or Windows pipe from a subscription.
        if let Some(map) = yaml.as_mapping_mut() {
            for key in [
                "external-controller-tls",
                "external-controller-unix",
                "external-controller-pipe",
            ] {
                map.remove(serde_yaml::Value::String(key.into()));
            }
        }
        if profile.custom {
            crate::configuration::inject_local(&mut yaml, profile, &settings.config_resources);
            crate::proxy_dialers::drop_loops(&mut yaml);
            crate::custom_profiles::inject_profiles(&mut yaml, profiles, &self.dir)?;
            crate::rule_sets::inject(&mut yaml, &settings.config_resources.rule_providers, &self.dir);
        }
        if concord {
            // After the rules and groups, which a module's policies go to.
            let outbounds = crate::configuration::outbound_names(&yaml);
            let fallback = crate::configuration::last_match_target(&yaml["rules"]);
            let section = crate::mitm::runtime::core_section(&self.dir, &settings.mitm, |policy| {
                crate::configuration::resolve_exit(policy, &profile.extension.exit_targets, &outbounds, fallback.as_deref())
            })?;
            yaml["mitm"] = serde_yaml::to_value(section)?;
        } else {
            crate::mitm::runtime::apply(
                &mut yaml,
                &crate::mitm::runtime::routing(&self.dir, settings.mitm.enable)?,
                &profile.extension.exit_targets,
            )?;
        }
        // task.dart: _applyMesh after the rules and groups.
        crate::tailscale::apply_mesh(
            &mut yaml,
            &settings.tailscale,
            profile.tailscale_dialer_proxy.as_deref(),
            crate::tailscale::device_hostname(),
        );
        Ok(serde_yaml::to_string(&yaml)?.into_bytes())
    }
}
pub fn validate_profile(raw: &[u8]) -> Result<serde_yaml::Value> {
    let yaml: serde_yaml::Value = serde_yaml::from_slice(raw)
        .context("需要 Clash/mihomo YAML 配置；订阅下载也接受分享链接列表")?;
    if !yaml.is_mapping()
        || (yaml.get("proxies").is_none() && yaml.get("proxy-providers").is_none())
    {
        bail!("配置需要包含 proxies 或 proxy-providers");
    }
    Ok(yaml)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_defaults_and_legacy_behavior_are_compatible() {
        assert!(!Settings::default().auto_run_enabled());
        assert!(!Settings::default().open_logs);
        assert!(!serde_json::from_str::<Settings>("{}").unwrap().open_logs);
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.auto_run_enabled());
        assert!(!old.silent_launch);
        let disabled: Settings =
            serde_json::from_str(r#"{"auto_run":false,"silent_launch":true}"#).unwrap();
        assert!(!disabled.auto_run_enabled());
        assert!(disabled.silent_launch);
    }
    #[test]
    fn theme_mode_defaults_and_legacy_dark_are_compatible() {
        assert_eq!(Settings::default().theme_mode.as_deref(), Some("system"));
        let legacy: Settings = serde_json::from_str(r#"{"dark":true}"#).unwrap();
        assert!(legacy.dark);
        assert!(legacy.theme_mode.is_none());
        let new: Settings = serde_json::from_str(r#"{"theme_mode":"system","dark":true}"#).unwrap();
        assert_eq!(new.theme_mode.as_deref(), Some("system"));
    }

    #[test]
    fn mitm_settings_start_off_and_round_trip_without_the_secret() {
        let mut settings = Settings::default();
        assert!(!settings.mitm.enable);
        assert!(settings.mitm.hostname.is_empty());
        assert!(settings.mitm.auto_quic_block);
        settings.mitm.enable = true;
        settings.mitm.hostname = vec!["api.example".into()];
        settings.mitm.capture = true;
        settings.mitm.capture_entries = Some(5000);
        settings.secret = "controller-secret".into();
        let text = serde_json::to_string(&settings).unwrap();
        assert!(!text.contains("controller-secret"));
        let read: Settings = serde_json::from_str(&text).unwrap();
        assert!(read.mitm.enable && read.mitm.capture);
        assert_eq!(read.mitm.hostname, ["api.example"]);
        assert_eq!(read.mitm.capture_entries, Some(5000));
        assert!(read.mitm.auto_quic_block);
        assert!(read.secret.is_empty());
    }

    #[test]
    fn proxy_state_is_per_profile_preserves_metadata_and_reads_old_profiles() {
        let dir = std::env::temp_dir().join(format!(
            "flclash-proxy-state-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = Store { dir: dir.clone() };
        store.write("profiles.json", br#"[{"id":"1","name":"one","source":""},{"id":"2","name":"two","source":"","update_minutes":60}]"#).unwrap();
        assert!(store.profiles().unwrap()[0].selected_map.is_empty());
        store
            .update_proxy_state("1", |p| {
                p.current_group_name = "media".into();
                p.unfold_set.insert("media".into());
                p.selected_map.insert("media".into(), "DIRECT".into());
                p.selected_map.insert("auto".into(), "".into());
            })
            .unwrap();
        let saved = store.profiles().unwrap();
        assert_eq!(saved[0].current_group_name, "media");
        assert!(saved[0].unfold_set.contains("media"));
        assert_eq!(saved[0].selected_map["media"], "DIRECT");
        assert_eq!(saved[0].selected_map["auto"], "");
        assert_eq!(saved[1].update_minutes, 60);
        assert!(saved[1].selected_map.is_empty());
        assert!(store.update_proxy_state("missing", |_| {}).is_err());
        assert_eq!(dir.parent(), Some(std::env::temp_dir().as_path()));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn profile_sort_keeps_latest_metadata_new_entries_and_skips_removed() {
        let dir = std::env::temp_dir().join(format!(
            "flclash-sort-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = Store { dir: dir.clone() };
        let profiles: Vec<_> = ["1", "2", "3"]
            .into_iter()
            .map(|id| Profile {
                id: id.into(),
                name: format!("latest-{id}"),
                ..Default::default()
            })
            .collect();
        store
            .write("profiles.json", &serde_json::to_vec(&profiles).unwrap())
            .unwrap();
        store
            .reorder_profiles(&["2".into(), "deleted".into(), "1".into()])
            .unwrap();
        let sorted = store.profiles().unwrap();
        assert_eq!(
            sorted.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["2", "1", "3"]
        );
        assert_eq!(sorted[0].name, "latest-2");
        let before = fs::read(dir.join("profiles.json")).unwrap();
        assert!(store.reorder_profiles(&["2".into(), "2".into()]).is_err());
        assert_eq!(fs::read(dir.join("profiles.json")).unwrap(), before);
        assert_eq!(
            dir.canonicalize().unwrap().parent().unwrap(),
            std::env::temp_dir().canonicalize().unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn rejects_subscription_errors() {
        assert!(validate_profile(b"<html>403 forbidden</html>").is_err());
        assert!(validate_profile(b"proxies: []\nrules: [MATCH,DIRECT]").is_ok());
    }
    #[test]
    fn never_persists_secret() {
        let settings = Settings {
            secret: "sensitive".into(),
            ..Default::default()
        };
        assert!(!serde_json::to_string(&settings)
            .unwrap()
            .contains("sensitive"));
    }
    #[test]
    #[cfg(windows)]
    fn encrypted_settings_survive_reopening() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-settings-{id}"));
        fs::create_dir_all(&dir).unwrap();
        let store = Store { dir: dir.clone() };
        let secret = crate::credentials::random_secret().unwrap();
        assert!(!Settings::default().external_controller_cors);
        let settings = Settings {
            external_controller_cors: true,
            secret: secret.clone(),
            ..Default::default()
        };
        store.save_settings(&settings).unwrap();
        let loaded = store.settings().unwrap();
        assert_eq!(loaded.secret, secret);
        assert!(loaded.external_controller_cors);
        assert!(
            !String::from_utf8_lossy(&fs::read(dir.join("settings.json")).unwrap())
                .contains(&secret)
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn managed_runtime_preserves_source_and_restricts_controller() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-rs-test-{unique}"));
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        let store = Store { dir: dir.clone() };
        let source = b"proxies: []\nexternal-controller: 0.0.0.0:1234\nexternal-controller-pipe: danger\nsecret: old\nmitm:\n  enable: true\n";
        std::fs::write(dir.join("profiles/1.yaml"), source).unwrap();
        let mut settings = Settings {
            active_profile: "1".into(),
            secret: "session-secret".into(),
            ..Default::default()
        };
        let runtime = store.runtime(&settings).unwrap();
        let yaml: serde_yaml::Value =
            serde_yaml::from_slice(&std::fs::read(runtime).unwrap()).unwrap();
        assert_eq!(yaml["external-controller"].as_str(), Some("127.0.0.1:9090"));
        assert!(yaml.get("external-controller-pipe").is_none());
        // Concord is told it is off; the other cores get no section.
        assert_ne!(yaml["mitm"]["enable"].as_bool(), Some(true), "a profile never turns MITM on");
        assert_eq!(std::fs::read(dir.join("profiles/1.yaml")).unwrap(), source);
        settings.managed_port = Some(17890);
        crate::tools::save_overrides(
            &store,
            "allow-lan: true\nmixed-port: 7890\ndns:\n  enable: true\n",
        )
        .unwrap();
        let runtime = store.runtime(&settings).unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_slice(&fs::read(runtime).unwrap()).unwrap();
        assert_eq!(yaml["allow-lan"].as_bool(), Some(true));
        assert_eq!(yaml["bind-address"].as_str(), Some("*"));
        assert_eq!(yaml["mixed-port"].as_u64(), Some(17890));
        assert_eq!(yaml["dns"]["enable"].as_bool(), Some(true));
        assert_eq!(yaml["profile"]["store-selected"].as_bool(), Some(false));
        assert_eq!(yaml["global-ua"].as_str(), Some(crate::http_prefs::default_ua().as_str()));
        assert_eq!(yaml["dns"], crate::dns_section::default_section(), "the profile brings no DNS of its own");
        // general.dart: the app's hosts and appendSystemDns reach the runtime.
        settings.hosts = vec![("a.example".into(), "1.1.1.1, 2.2.2.2".into())];
        settings.append_system_dns = true;
        settings.requests.global_ua = Some("mihomo".into());
        settings.inbound_ports.socks = 17893;
        let runtime = store.runtime(&settings).unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_slice(&fs::read(runtime).unwrap()).unwrap();
        assert_eq!(yaml["hosts"]["a.example"], serde_yaml::from_str::<serde_yaml::Value>("[1.1.1.1, 2.2.2.2]").unwrap());
        assert_eq!(yaml["dns"]["nameserver"].as_sequence().unwrap().last().unwrap(), "system://");
        assert_eq!(yaml["global-ua"].as_str(), Some("mihomo"));
        // port_form.dart: the other inbound ports beside the managed one.
        assert_eq!((yaml["mixed-port"].as_u64(), yaml["socks-port"].as_u64(), yaml["port"].as_u64()), (Some(17890), Some(17893), Some(0)));
        settings.endpoint = "http://192.0.2.1:9090".into();
        assert!(store.runtime(&settings).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn app_overrides_follow_setup_state_for_custom_profiles() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-rs-test-app-{unique}"));
        fs::create_dir_all(dir.join("profiles")).unwrap();
        let store = Store { dir: dir.clone() };
        crate::tools::save_overrides(
            &store,
            "ipv6: true
dns:
  enable: true
  nameserver: [223.5.5.5]
tun:
  mtu: 1500
  strict-route: true
",
        )
        .unwrap();
        let settings = Settings { secret: "s".into(), ..Default::default() };
        let raw = b"proxies: []
dns:
  enable: false
tun:
  mtu: 9000
  enable: true
";
        let read = |custom: bool| -> serde_yaml::Value {
            let profile = Profile { id: "1".into(), custom, ..Default::default() };
            serde_yaml::from_slice(&store.runtime_with_profiles(&settings, raw, &profile, &[]).unwrap()).unwrap()
        };
        // A subscription or file profile takes every app override.
        let normal = read(false);
        assert_eq!(normal["dns"]["enable"].as_bool(), Some(true));
        assert_eq!(normal["tun"]["mtu"].as_u64(), Some(1500));
        assert_eq!(normal["ipv6"].as_bool(), Some(true));
        // A custom profile keeps its own DNS and its own TUN keys; the app's
        // other TUN keys and general keys still apply.
        let custom = read(true);
        assert_eq!(custom["dns"]["enable"].as_bool(), Some(false));
        assert_eq!(custom["dns"]["nameserver"], crate::dns_section::default_section()["nameserver"]);
        assert_eq!(custom["tun"]["mtu"].as_u64(), Some(9000));
        assert_eq!(custom["tun"]["strict-route"].as_bool(), Some(true));
        assert_eq!(custom["ipv6"].as_bool(), Some(true));
        // The profile's own `enable` never turns the TUN on; the app's switch
        // does, and every rewrite keeps it over isolate_network's off.
        assert_eq!((normal["tun"]["enable"].as_bool(), custom["tun"]["enable"].as_bool()), (Some(false), Some(false)));
        let mut on = Settings { secret: "s".into(), managed_port: Some(17890), ..Default::default() };
        on.network.tun_enable = true;
        for custom in [false, true] {
            let profile = Profile { id: "1".into(), custom, ..Default::default() };
            let yaml: serde_yaml::Value = serde_yaml::from_slice(&store.runtime_with_profiles(&on, raw, &profile, &[]).unwrap()).unwrap();
            assert_eq!(yaml["tun"]["enable"].as_bool(), Some(true));
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn an_untrusted_subscription_loses_its_inbounds_after_the_script() {
        // recipe.dart sourceRecipeOf / 16ffb0a: a subscription keeps its
        // inbounds only when trusted, never its system effects, and the
        // override script still sees what it wrote.
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-rs-test-trust-{unique}"));
        fs::create_dir_all(dir.join("profiles")).unwrap();
        let store = Store { dir: dir.clone() };
        let settings = Settings { secret: "s".into(), ..Default::default() };
        let raw = b"proxies: []
listeners: [{name: in, type: mixed, port: 7999}]
ss-config: ss://a
iptables: {enable: true}
dns: {enable: true, listen: '127.0.0.1:1053', nameserver: [223.5.5.5]}
";
        let read = |source: &str, trust: bool| {
            let profile = Profile { id: "1".into(), source: source.into(), trust_inbounds: trust, ..Default::default() };
            let yaml: serde_yaml::Value =
                serde_yaml::from_slice(&store.runtime_with_profiles(&settings, raw, &profile, &[]).unwrap()).unwrap();
            (yaml, crate::source_restrict::last().1)
        };
        let (untrusted, ignored) = read("https://example.com/sub", false);
        assert_eq!(untrusted["listeners"].as_sequence().map(Vec::len), Some(0));
        assert_eq!(untrusted["ss-config"].as_str(), Some(""));
        assert_eq!(untrusted["iptables"]["enable"].as_bool(), Some(false));
        assert_eq!(untrusted["dns"]["listen"].as_str(), Some("127.0.0.1:1053"));
        assert_eq!(ignored, 2);
        let (trusted, ignored) = read("https://example.com/sub", true);
        assert_eq!(trusted["listeners"].as_sequence().map(Vec::len), Some(1));
        assert_eq!(trusted["iptables"]["enable"].as_bool(), Some(false));
        assert_eq!(ignored, 0);
        let (file, ignored) = read("C:/profiles/a.yaml", false);
        assert_eq!(file["listeners"].as_sequence().map(Vec::len), Some(1));
        assert_eq!(file["iptables"]["enable"].as_bool(), Some(true));
        assert_eq!(ignored, 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
