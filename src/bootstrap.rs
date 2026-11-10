use crate::store::{Settings, Store};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_yaml::Value;
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

#[derive(Serialize)]
pub struct SetupReport {
    pub endpoint: String,
    pub mixed_port: u16,
    pub proxy_count: usize,
    pub group_count: usize,
}

pub fn bundled_core() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidates = [
        exe.parent()?.join("core/mihomo.exe"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("core/mihomo.exe"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}
fn free_port(preferred: u16) -> Result<u16> {
    TcpListener::bind(("127.0.0.1", preferred))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))?
        .local_addr()
        .map(|a| a.port())
        .map_err(Into::into)
}
pub fn controller_port_free(endpoint: &str) -> bool {
    let Ok(url) = url::Url::parse(endpoint) else {
        return false;
    };
    if !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
        return false;
    }
    let Some(port) = url.port_or_known_default() else {
        return false;
    };
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}
/// Windows can reserve a previously usable port after a reboot (e.g. Hyper-V).
/// Repair only locally managed HTTP cores and only permission-denied binds;
/// an address in use remains a connection/authentication problem, not a new core.
pub fn repair_reserved_ports(store: &Store, settings: &mut Settings) -> Result<bool> {
    let Some(mixed) = settings.managed_port else {
        return Ok(false);
    };
    let url = url::Url::parse(&settings.endpoint)?;
    if url.scheme() != "http" || !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
        return Ok(false);
    }
    let denied = |port| {
        matches!(TcpListener::bind(("127.0.0.1", port)), Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied)
            && std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(200),
            )
            .is_err()
    };
    let mut replacement = settings.clone();
    let controller = url.port_or_known_default().context("控制器端口无效")?;
    if denied(controller) {
        let port = free_port(0)?;
        replacement.endpoint = format!("http://127.0.0.1:{port}");
    }
    if denied(mixed) {
        let controller = url::Url::parse(&replacement.endpoint)?
            .port_or_known_default()
            .unwrap_or(9090);
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let mut port = listener.local_addr()?.port();
        if port == controller {
            port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        }
        replacement.managed_port = Some(port);
    }
    if replacement.endpoint == settings.endpoint
        && replacement.managed_port == settings.managed_port
    {
        return Ok(false);
    }
    store.save_settings(&replacement)?;
    *settings = replacement;
    Ok(true)
}
pub fn provider_cache_path(section: &str, name: &str, source: &str) -> PathBuf {
    let hash = format!("{name}\n{source}")
        .bytes()
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    let extension = Path::new(source)
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("yaml");
    PathBuf::from("provider-cache")
        .join(section)
        .join(format!("{hash:016x}.{extension}"))
}
pub fn isolate_network(yaml: &mut Value, port: u16) {
    yaml["mixed-port"] = port.into();
    for key in ["port", "socks-port", "redir-port", "tproxy-port"] {
        yaml[key] = 0.into();
    }
    yaml["allow-lan"] = false.into();
    yaml["bind-address"] = "127.0.0.1".into();
    if !yaml["tun"].is_mapping() {
        yaml["tun"] = Value::Mapping(Default::default());
    }
    yaml["tun"]["enable"] = false.into();
    if yaml["dns"].is_mapping() {
        yaml["dns"]["listen"] = "".into();
    }
    if let Some(map) = yaml.as_mapping_mut() {
        for key in [
            "listeners",
            "tunnels",
            "ss-config",
            "vmess-config",
            "external-ui",
            "external-ui-url",
            "external-ui-name",
        ] {
            map.remove(Value::String(key.into()));
        }
    }
    for section in ["proxy-providers", "rule-providers"] {
        if let Some(providers) = yaml[section].as_mapping_mut() {
            for (name, provider) in providers.iter_mut() {
                if let Some(source) = provider["path"].as_str() {
                    let target =
                        provider_cache_path(section, name.as_str().unwrap_or("provider"), source);
                    provider["path"] = target.to_string_lossy().replace('\\', "/").into();
                }
            }
        }
    }
}
pub fn initialize(store: &Store, settings: &mut Settings) -> Result<SetupReport> {
    let mut draft = settings.clone();
    let report = initialize_draft(store, &mut draft)?;
    *settings = draft;
    Ok(report)
}
fn initialize_draft(store: &Store, settings: &mut Settings) -> Result<SetupReport> {
    let core = bundled_core().context("未找到内核，请保留程序同目录的 core/mihomo.exe")?;
    let original = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .context("未找到 Windows 应用数据目录")?
        .join("com.follow/clash");
    let source = original.join("config.yaml");
    if settings.active_profile.is_empty() {
        if !source.is_file() {
            bail!("未找到原版 FlClash 配置，请先在配置页导入 YAML 或订阅");
        }
        let existing = store
            .profiles()?
            .into_iter()
            .find(|p| Path::new(&p.source) == source);
        let profile = match existing {
            Some(profile) => profile,
            None => store.import("从 FlClash 导入", &source.to_string_lossy(), None)?,
        };
        settings.active_profile = profile.id;
    }
    if !settings.active_profile.chars().all(|c| c.is_ascii_digit()) {
        bail!("无效配置 ID");
    }
    let raw = fs::read(
        store
            .dir
            .join(format!("profiles/{}.yaml", settings.active_profile)),
    )?;
    let yaml = crate::store::validate_profile(&raw)?;
    for name in [
        "GEOIP.dat",
        "GEOSITE.dat",
        "GEOIP.metadb",
        "ASN.mmdb",
        "Country.mmdb",
        "country.mmdb",
    ] {
        let from = original.join(name);
        if from.is_file() && !store.dir.join(name).exists() {
            fs::copy(from, store.dir.join(name))?;
        }
    }
    for section in ["proxy-providers", "rule-providers"] {
        if let Some(providers) = yaml[section].as_mapping() {
            for (name, value) in providers {
                if let Some(path) = value["path"].as_str() {
                    let relative = Path::new(path);
                    let from = original.join(relative);
                    let allowed = from
                        .canonicalize()
                        .ok()
                        .zip(original.canonicalize().ok())
                        .is_some_and(|(from, original)| from.starts_with(original));
                    if allowed {
                        let target = store.dir.join(provider_cache_path(
                            section,
                            name.as_str().unwrap_or("provider"),
                            path,
                        ));
                        if from.is_file() && !target.exists() {
                            if let Some(parent) = target.parent() {
                                fs::create_dir_all(parent)?;
                            }
                            fs::copy(from, target)?;
                        }
                    } else if value["type"].as_str() == Some("file") {
                        bail!("文件类型的 provider 不在原版配置目录内，请手动导入对应资源");
                    }
                }
            }
        }
    }
    settings.core_path = core.to_string_lossy().into_owned();
    if settings.managed_port.is_none() {
        settings.endpoint = format!("http://127.0.0.1:{}", free_port(19090)?);
        settings.managed_port = Some(free_port(17890)?);
    }
    if settings.secret.is_empty() {
        settings.secret = crate::credentials::random_secret()?;
    }
    let runtime = store.runtime(settings)?;
    validate(&core, &store.dir, &runtime)?;
    store.save_settings(settings)?;
    Ok(SetupReport {
        endpoint: settings.endpoint.clone(),
        mixed_port: settings.managed_port.unwrap(),
        proxy_count: yaml["proxies"].as_sequence().map_or(0, Vec::len),
        group_count: yaml["proxy-groups"].as_sequence().map_or(0, Vec::len),
    })
}
pub fn validate(executable: &Path, data: &Path, config: &Path) -> Result<()> {
    validate_inner(
        executable,
        data,
        config,
        &data.join("core-validation.log"),
        None,
    )
}
pub fn validate_cancellable(
    executable: &Path,
    data: &Path,
    config: &Path,
    log: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    validate_inner(executable, data, config, log, Some(cancel))
}
fn validate_inner(
    executable: &Path,
    data: &Path,
    config: &Path,
    log: &Path,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<()> {
    let log_path = log.to_string_lossy().into_owned();
    let log = fs::File::create(log)?;
    let mut command = Command::new(executable);
    command
        .args(["-t", "-d"])
        .arg(data)
        .arg("-f")
        .arg(config)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    struct Guard(std::process::Child);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = Guard(command.spawn().context("无法运行内核配置检查")?);
    let started = std::time::Instant::now();
    loop {
        if cancel.is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            bail!("更新已取消");
        }
        if let Some(status) = child.0.try_wait()? {
            if !status.success() {
                bail!("内核配置校验失败，详情见 {log_path}");
            }
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            let _ = child.0.kill();
            let _ = child.0.wait();
            bail!("内核配置检查超时，详情见 {log_path}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
pub fn verify(store: &Store, settings: &Settings) -> Result<serde_json::Value> {
    let api = crate::api::Api::new(&settings.endpoint, &settings.secret)?;
    let mut child = None;
    if api.get(&["version"]).is_err() {
        let runtime = store.runtime(settings)?;
        child = Some(crate::platform::start_core(
            &settings.core_path,
            &store.dir,
            &runtime,
        )?);
    }
    struct Guard(Option<std::process::Child>);
    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(child) = self.0.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    let guard = Guard(child);
    let started = std::time::Instant::now();
    let version = loop {
        if let Ok(version) = api.get(&["version"]) {
            break version;
        }
        if started.elapsed() > Duration::from_secs(20) {
            bail!("独立内核未就绪，请检查 core.log");
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let config = api.get(&["configs"])?;
    let proxies = api.get(&["proxies"])?;
    let connections = api.get(&["connections"])?;
    let rules = api.get(&["rules"])?;
    if settings.managed_port.is_some()
        && (config["tun"]["enable"].as_bool().unwrap_or(false)
            || config["allow-lan"].as_bool().unwrap_or(false)
            || config["mixed-port"].as_u64() != settings.managed_port.map(u64::from))
    {
        bail!("独立内核隔离检查失败");
    }
    let result = serde_json::json!({"version":version["version"],"controller":settings.endpoint,
        "mixed_port":config["mixed-port"],"proxy_count":proxies["proxies"].as_object().map_or(0,|p|p.len()),
        "connection_count":connections["connections"].as_array().map_or(0,Vec::len),
        "rule_count":rules["rules"].as_array().map_or(0,Vec::len),"tun_enabled":config["tun"]["enable"],
        "allow_lan":config["allow-lan"],"test_core_stopped_after_verification":guard.0.is_some()});
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_config_cannot_take_over_existing_ports_or_routes() {
        let mut config:Value=serde_yaml::from_str("proxies: []\nport: 7890\nmixed-port: 7890\nallow-lan: true\ndns: {listen: '0.0.0.0:53'}\ntun: {enable: true}\nlisteners: [{port: 7890}]\n").unwrap();
        isolate_network(&mut config, 17890);
        assert_eq!(config["mixed-port"].as_u64(), Some(17890));
        assert_eq!(config["port"].as_u64(), Some(0));
        assert_eq!(config["tun"]["enable"].as_bool(), Some(false));
        assert_eq!(config["allow-lan"].as_bool(), Some(false));
        assert_eq!(config["dns"]["listen"].as_str(), Some(""));
        assert!(config.get("listeners").is_none());
    }
    #[test]
    fn provider_cache_paths_are_relocated_into_the_new_data_directory() {
        let mut yaml:Value=serde_yaml::from_str("proxies: []\nproxy-providers:\n  nodes:\n    type: http\n    path: 'C:\\Users\\old\\profiles\\nodes.yaml'\nrule-providers:\n  rules:\n    type: http\n    path: '../original/rules.mrs'\n").unwrap();
        isolate_network(&mut yaml, 17890);
        for (section, name) in [("proxy-providers", "nodes"), ("rule-providers", "rules")] {
            let path = Path::new(yaml[section][name]["path"].as_str().unwrap());
            assert!(path.starts_with("provider-cache"));
            assert!(!path.is_absolute());
            assert!(!path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)));
        }
    }
    #[test]
    fn managed_port_repair_preserves_live_listeners_and_external_settings() {
        let controller = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let proxy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-port-test-{id}"));
        fs::create_dir_all(&dir).unwrap();
        let store = Store { dir: dir.clone() };
        let mut settings = Settings {
            endpoint: format!("http://{}", controller.local_addr().unwrap()),
            managed_port: Some(proxy.local_addr().unwrap().port()),
            ..Default::default()
        };
        let before = settings.endpoint.clone();
        assert!(!repair_reserved_ports(&store, &mut settings).unwrap());
        assert_eq!(settings.endpoint, before);
        settings.endpoint = "http://192.0.2.1:19090".into();
        assert!(!repair_reserved_ports(&store, &mut settings).unwrap());
        assert!(!dir.join("settings.json").exists());
    }
    #[test]
    #[ignore = "requires the bundled mihomo.exe"]
    fn real_core_supports_selection_mode_and_reload_on_isolated_ports() {
        let core = bundled_core().expect("bundled core");
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-core-test-{id}"));
        fs::create_dir_all(dir.join("profiles")).unwrap();
        let store = Store { dir: dir.clone() };
        let settings = Settings {
            endpoint: format!("http://127.0.0.1:{}", free_port(0).unwrap()),
            managed_port: Some(free_port(0).unwrap()),
            active_profile: "1".into(),
            core_path: core.to_string_lossy().into_owned(),
            secret: crate::credentials::random_secret().unwrap(),
            ..Default::default()
        };
        fs::write(dir.join("profiles/1.yaml"),"proxies: []\nproxy-groups:\n  - name: 节点选择\n    type: select\n    proxies: [DIRECT, REJECT]\nrules:\n  - MATCH,节点选择\n").unwrap();
        let runtime = store.runtime(&settings).unwrap();
        validate(&core, &dir, &runtime).unwrap();
        struct Guard(std::process::Child);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let guard =
            Guard(crate::platform::start_core(&settings.core_path, &dir, &runtime).unwrap());
        let api = crate::api::Api::new(&settings.endpoint, &settings.secret).unwrap();
        let started = std::time::Instant::now();
        while api.get(&["version"]).is_err() {
            assert!(started.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(100));
        }
        api.select("节点选择", "REJECT").unwrap();
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["节点选择"]["now"],
            "REJECT"
        );
        api.patch(serde_json::json!({"mode":"global"})).unwrap();
        let config = api.get(&["configs"]).unwrap();
        assert_eq!(config["mode"], "global");
        assert_eq!(config["tun"]["enable"], false);
        assert_eq!(config["allow-lan"], false);
        api.request(
            reqwest::Method::PUT,
            &["configs"],
            Some(serde_json::json!({"payload":fs::read_to_string(&runtime).unwrap()})),
        )
        .unwrap();
        assert!(api.memory().is_ok());
        assert!(api.get(&["connections"]).is_ok());
        assert!(api.get(&["providers", "proxies"]).unwrap()["providers"].is_object());
        assert!(api.get(&["providers", "rules"]).unwrap()["providers"].is_object());
        crate::tools::save_overrides(&store, "log-level: warning\ntcp-concurrent: true\n").unwrap();
        let runtime = store.runtime(&settings).unwrap();
        validate(&core, &dir, &runtime).unwrap();
        api.request(
            reqwest::Method::PUT,
            &["configs"],
            Some(serde_json::json!({"payload":fs::read_to_string(runtime).unwrap()})),
        )
        .unwrap();
        let config = api.get(&["configs"]).unwrap();
        assert_eq!(config["log-level"], "warning");
        assert_eq!(config["tcp-concurrent"], true);
        drop(guard);
        fs::remove_dir_all(dir).unwrap();
    }
}
