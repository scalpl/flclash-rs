//! Tailscale through the Concord core (upstream v0.9.6 503bd173):
//! models/config.dart Tailscale, common/task_mesh.dart, providers/tailnet.dart
//! and core/api/mesh_dto.dart. The settings page is in ui/app.slint (page 29).

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use serde_yaml::{Mapping, Value};

/// config.dart tailscaleOutbound: the outbound the core adds for the tailnet.
pub const OUTBOUND: &str = "TAILSCALE";

/// config.dart Tailscale, under upstream's field names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tailscale {
    pub enable: bool,
    pub hostname: String,
    /// Kept with DPAPI like the other secrets of this app; upstream keeps it
    /// in its database.
    #[serde(rename = "authKey_dpapi", with = "crate::store::protected_key", skip_serializing_if = "String::is_empty")]
    pub auth_key: String,
    pub control_url: String,
    pub ephemeral: bool,
    pub accept_routes: bool,
    pub exit_node: String,
    pub exit_node_allow_lan_access: bool,
}

impl Tailscale {
    /// TailscaleExt.coreJson, with withDefaultHostname's name when none is set.
    pub fn core_json(&self, default_hostname: &str) -> Mapping {
        let mut map = Mapping::new();
        map.insert("enable".into(), true.into());
        map.insert("accept-routes".into(), self.accept_routes.into());
        map.insert("ephemeral".into(), self.ephemeral.into());
        map.insert("exit-node-allow-lan-access".into(), self.exit_node_allow_lan_access.into());
        let hostname = if self.hostname.is_empty() { default_hostname } else { &self.hostname };
        for (key, value) in [
            ("hostname", hostname),
            ("auth-key", self.auth_key.as_str()),
            ("control-url", self.control_url.as_str()),
            ("exit-node", self.exit_node.as_str()),
        ] {
            if !value.is_empty() {
                map.insert(key.into(), value.into());
            }
        }
        map
    }
    /// TailnetConfig.registration: what makes the core register anew.
    pub fn registration(&self) -> (&str, &str, bool) {
        (&self.control_url, &self.auth_key, self.ephemeral)
    }
}

/// `SanitizeLabel` of tailscale's util/dnsname/dnsname.go, as config.dart _dnsLabel.
pub fn dns_label(name: &str) -> String {
    let name: String = name.chars().take(63).collect();
    let trimmed = name.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    trimmed
        .chars()
        .map(|c| if matches!(c, ' ' | '.' | '@' | '_') { '-' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// defaultTailscaleHostname: the first device name that keeps a letter.
pub fn default_hostname(names: &[String]) -> String {
    names.iter().map(|n| dns_label(n)).find(|l| l.chars().any(|c| c.is_ascii_lowercase())).unwrap_or_default()
}

/// tailnetDefaultHostname: kept for the run, as upstream's keepAlive provider.
pub fn device_hostname() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| default_hostname(&device_names()))
}

/// app.dart readDeviceNames on the desktop: the host name up to its first dot.
pub fn device_names() -> Vec<String> {
    host_name().map(|h| vec![h.split('.').next().unwrap_or_default().to_owned()]).unwrap_or_default()
}

#[cfg(windows)]
fn host_name() -> Option<String> {
    use windows_sys_061::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    let mut len = 0u32;
    unsafe { GetComputerNameExW(ComputerNameDnsHostname, std::ptr::null_mut(), &mut len) };
    let mut buf = vec![0u16; len as usize + 1];
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

#[cfg(not(windows))]
fn host_name() -> Option<String> {
    std::env::var("HOSTNAME").ok()
}

/// task_mesh.dart tailnetProxiesOf: the groups and nodes Tailscale may dial
/// through, each with its type.
pub fn proxies(config: &Value) -> (Vec<(String, String)>, Vec<(String, String)>) {
    const RESERVED: [&str; 8] =
        [OUTBOUND, "REJECT-NO-DROP", "REJECT-TINYGIF", "REJECT-IMG", "REJECT-DICT", "REJECT-ARRAY", "REJECT-200", "REJECT-VIDEO"];
    let names = |key: &str, builtins: &[&str]| -> Vec<(String, String)> {
        let mut seen = std::collections::HashSet::new();
        config[key]
            .as_sequence()
            .into_iter()
            .flatten()
            .filter_map(|item| Some((item["name"].as_str()?, item["type"].as_str()?)))
            .filter(|(name, _)| !name.trim().is_empty() && !RESERVED.contains(name) && !builtins.contains(name))
            .filter(|(name, _)| seen.insert(name.to_string()))
            .map(|(name, kind)| (name.to_owned(), kind.to_owned()))
            .collect()
    };
    // RuleTarget.baseTargets / ruleTargets.
    (names("proxy-groups", &crate::configuration::RULE_TARGETS[..6]), names("proxies", &crate::configuration::RULE_TARGETS))
}

/// task_mesh.dart _applyMesh: the app's Tailscale over any `mesh` the profile
/// carries, dialing through the profile's pick while it still exists.
/// Returns the proxy it dials through.
pub fn apply_mesh(config: &mut Value, settings: &Tailscale, dialer: Option<&str>, default_hostname: &str) -> Option<String> {
    let map = config.as_mapping_mut()?;
    map.shift_remove("mesh");
    if !settings.enable {
        return None;
    }
    let mut tailscale = settings.core_json(default_hostname);
    let via = dialer.filter(|name| {
        let (groups, nodes) = proxies(config);
        groups.iter().chain(&nodes).any(|(n, _)| n == name)
    });
    if let Some(name) = via {
        tailscale.insert("dialer-proxy".into(), name.into());
    }
    let mut mesh = Mapping::new();
    mesh.insert("tailscale".into(), tailscale.into());
    config["mesh"] = mesh.into();
    via.map(str::to_owned)
}

/// enum.dart TailnetPhase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Off,
    Idle,
    Connecting,
    NeedsLogin,
    NeedsApproval,
    Connected,
    Failed,
}

impl Phase {
    /// l10n_labels.dart TailnetPhaseL10n.
    pub fn label(self) -> &'static str {
        match self {
            Phase::Off => "未开启",
            Phase::Idle => "启动后连接",
            Phase::Connecting => "连接中…",
            Phase::NeedsLogin => "需要登录",
            Phase::NeedsApproval => "等待批准",
            Phase::Connected => "已连接",
            Phase::Failed => "出错",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Phase::Off => "off",
            Phase::Idle => "idle",
            Phase::Connecting => "connecting",
            Phase::NeedsLogin => "needsLogin",
            Phase::NeedsApproval => "needsApproval",
            Phase::Connected => "connected",
            Phase::Failed => "failed",
        }
    }
}

/// mesh_dto.dart MeshStatus, the parts this app shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// starting / needsLogin / needsApproval / running / stopped / failed.
    pub state: String,
    pub login_state: String,
    pub login_url: String,
    pub login_error: String,
    pub error: String,
    /// The tailnet's name.
    pub name: String,
    pub own_name: String,
    pub own_addrs: Vec<String>,
    pub peers: usize,
    pub online: usize,
    pub exit_node: String,
}

impl Status {
    pub fn from_json(json: &Json) -> Self {
        let text = |v: &Json| v.as_str().unwrap_or_default().to_owned();
        let peers = json["peers"].as_array().map(Vec::as_slice).unwrap_or_default();
        Self {
            state: json["state"].as_str().unwrap_or("starting").to_owned(),
            login_state: json["login"]["state"].as_str().unwrap_or("idle").to_owned(),
            login_url: if json["login"]["state"] == "ready" { text(&json["login"]["url"]) } else { String::new() },
            login_error: if json["login"]["state"] == "failed" { text(&json["login"]["error"]) } else { String::new() },
            error: text(&json["error"]),
            name: text(&json["name"]),
            own_name: text(&json["own"]["name"]),
            own_addrs: json["own"]["addrs"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)).collect(),
            peers: peers.len(),
            online: peers.iter().filter(|p| p["online"] == true).count(),
            exit_node: text(&json["exitNode"]),
        }
    }
}

/// tailnet.dart tailnetPhase.
pub fn phase(enabled: bool, started: bool, status: Option<&Result<Status, String>>) -> Phase {
    if !enabled {
        return Phase::Off;
    }
    if !started {
        return Phase::Idle;
    }
    match status {
        Some(Err(_)) => Phase::Failed,
        None => Phase::Connecting,
        Some(Ok(status)) => match status.state.as_str() {
            "needsLogin" => Phase::NeedsLogin,
            "needsApproval" => Phase::NeedsApproval,
            "running" => Phase::Connected,
            "failed" => Phase::Failed,
            _ => Phase::Connecting,
        },
    }
}

/// config_item.dart validateHost: a domain or an IP address.
pub fn valid_host(value: &str) -> bool {
    if value.contains(':') {
        return value.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let label = |l: &str| {
        let b = l.as_bytes();
        let ok = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
        !b.is_empty() && b.len() <= 63 && ok(&b[0]) && ok(&b[b.len() - 1]) && b.iter().all(|c| ok(c) || *c == b'-')
    };
    value.len() <= 253 && value.split('.').all(label)
}

/// tailscale.dart validateControlUrl: the core refuses any other scheme.
pub fn valid_control_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_become_dns_labels() {
        assert_eq!(dns_label("My_PC.local"), "my-pc-local");
        assert_eq!(dns_label("--Desk Top@Home!!"), "desk-top-home");
        assert_eq!(default_hostname(&["1234".into(), "Work PC".into()]), "work-pc");
        assert_eq!(default_hostname(&["1234".into()]), "");
        assert_eq!(dns_label(&"a".repeat(80)).len(), 63);
    }

    #[test]
    fn settings_read_upstream_names_and_keep_the_key_protected() {
        let read: Tailscale = serde_json::from_str(r#"{"enable":true,"controlUrl":"https://c","acceptRoutes":true,"exitNodeAllowLanAccess":true}"#).unwrap();
        assert!(read.enable && read.accept_routes && read.exit_node_allow_lan_access);
        assert_eq!(read.control_url, "https://c");
        let saved = Tailscale { auth_key: "tskey-secret".into(), ..read };
        let text = serde_json::to_string(&saved).unwrap();
        assert!(!text.contains("tskey-secret"));
        assert_eq!(serde_json::from_str::<Tailscale>(&text).unwrap().auth_key, "tskey-secret");
    }

    #[test]
    fn the_mesh_section_matches_upstream_sent_config() {
        // test/fixtures/sent_config/windows.yaml
        let mut config: Value = serde_yaml::from_str(
            "proxies: [{name: n, type: ss}, {name: DIRECT, type: direct}]\nproxy-groups: [{name: g, type: select}, {name: TAILSCALE, type: select}]\nmesh: {old: 1}",
        )
        .unwrap();
        let settings = Tailscale { enable: true, ..Default::default() };
        assert_eq!(apply_mesh(&mut config, &settings, Some("g"), "device").as_deref(), Some("g"));
        let expected: Value = serde_yaml::from_str(
            "tailscale: {enable: true, accept-routes: false, ephemeral: false, exit-node-allow-lan-access: false, hostname: device, dialer-proxy: g}",
        )
        .unwrap();
        assert_eq!(config["mesh"], expected);
        // A pick the profile no longer has dials directly.
        assert_eq!(apply_mesh(&mut config, &settings, Some("gone"), "device"), None);
        assert!(config["mesh"]["tailscale"].get("dialer-proxy").is_none());
        // Off: no section, whatever the profile had.
        apply_mesh(&mut config, &Tailscale::default(), Some("g"), "device");
        assert!(config.get("mesh").is_none());
        let (groups, nodes) = proxies(&config);
        assert_eq!(groups, [("g".to_owned(), "select".to_owned())]);
        assert_eq!(nodes, [("n".to_owned(), "ss".to_owned())]);
    }

    #[test]
    fn the_phase_follows_the_core_status() {
        let status = |json: Json| Some(Ok(Status::from_json(&json)));
        assert_eq!(phase(false, true, None), Phase::Off);
        assert_eq!(phase(true, false, None), Phase::Idle);
        assert_eq!(phase(true, true, None), Phase::Connecting);
        assert_eq!(phase(true, true, Some(&Err("x".into()))), Phase::Failed);
        let login = Status::from_json(&serde_json::json!({"state":"needsLogin","login":{"state":"ready","url":"https://login"},"name":"","exitNode":"","peers":[]}));
        assert_eq!(login.login_url, "https://login");
        assert_eq!(phase(true, true, Some(&Ok(login))), Phase::NeedsLogin);
        let running = serde_json::json!({"state":"running","login":{"state":"idle"},"name":"net","exitNode":"","peers":[{"online":true},{"online":false}]});
        assert_eq!(phase(true, true, status(running.clone()).as_ref()), Phase::Connected);
        let parsed = Status::from_json(&running);
        assert_eq!((parsed.peers, parsed.online), (2, 1));
    }

    #[test]
    fn control_urls_need_http_and_a_host() {
        assert!(valid_control_url("https://login.example.com"));
        assert!(valid_control_url("http://10.0.0.1:8080"));
        assert!(!valid_control_url("ftp://x"));
        assert!(!valid_control_url("login.example.com"));
        assert!(valid_host("my-pc") && valid_host("a.b_c") && valid_host("::1"));
        assert!(!valid_host("-pc") && !valid_host("a..b") && !valid_host("a b"));
    }
}
