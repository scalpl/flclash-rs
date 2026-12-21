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
    /// v0.9.7 e143ebd: ports of this device that tailnet peers may reach.
    pub inbound: Inbound,
}

/// config.dart TailscaleInbound.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Inbound {
    pub tcp: Vec<u16>,
    pub udp: Vec<u16>,
}

/// tailscale_inbound.dart _parsePorts: ports split by spaces, commas or 、,
/// each once; None for anything that is not a port.
pub fn parse_ports(text: &str) -> Option<Vec<u16>> {
    let mut ports = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、')) {
        if word.is_empty() {
            continue;
        }
        if !word.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port = word.parse::<u16>().ok().filter(|p| *p >= 1)?;
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    Some(ports)
}

/// _InboundPortsRow's validator. TCP 1 is the node's PeerAPI; the core
/// refuses a table that lists it.
pub fn inbound_issue(udp: bool, text: &str) -> Option<&'static str> {
    match parse_ports(text) {
        None => Some("请输入 1 到 65535 的端口，用逗号分隔。"),
        Some(ports) if !udp && ports.contains(&1) => Some("TCP 端口 1 由 Tailscale 使用。"),
        Some(_) => None,
    }
}

pub fn join_ports(ports: &[u16]) -> String {
    ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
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
    /// Tailscale.openInbound: what config.apply's tailscaleInbound opens;
    /// nothing while Tailscale is off.
    pub fn open_inbound(&self) -> Json {
        if self.enable && self.inbound != Inbound::default() {
            serde_json::json!({"tcp": self.inbound.tcp, "udp": self.inbound.udp})
        } else {
            Json::Null
        }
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
    /// v0.9.7 49bab1c: on-demand rules suspend the service before Tailscale connects.
    Suspended,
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
            Phase::Suspended => "挂起中…",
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
            Phase::Suspended => "suspended",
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
    pub own_dns_name: String,
    pub own_addrs: Vec<String>,
    pub peers: usize,
    pub online: usize,
    /// The `id` of the exit node in use, empty for none.
    pub exit_node: String,
    pub own_id: String,
    pub peer_list: Vec<Peer>,
}

/// mesh_dto.dart MeshPeer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub dns_name: String,
    pub addrs: Vec<String>,
    pub os: String,
    pub online: bool,
    pub exit_option: bool,
    /// Unix milliseconds; zero when unknown.
    pub last_seen: i64,
    /// Unix milliseconds; zero when the key does not expire.
    pub key_expiry: i64,
    pub routes: Vec<String>,
    pub rx: u64,
    pub tx: u64,
}

fn strings(v: &Json) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)).collect()
}

impl Peer {
    pub fn from_json(json: &Json) -> Self {
        let text = |v: &Json| v.as_str().unwrap_or_default().to_owned();
        Self {
            id: text(&json["id"]),
            name: text(&json["name"]),
            dns_name: text(&json["dnsName"]),
            addrs: strings(&json["addrs"]),
            os: text(&json["os"]),
            online: json["online"] == true,
            exit_option: json["exitOption"] == true,
            last_seen: json["lastSeen"].as_i64().unwrap_or_default(),
            key_expiry: json["keyExpiry"].as_i64().unwrap_or_default(),
            routes: strings(&json["routes"]),
            rx: json["rx"].as_u64().unwrap_or_default(),
            tx: json["tx"].as_u64().unwrap_or_default(),
        }
    }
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
            own_dns_name: text(&json["own"]["dnsName"]),
            own_addrs: json["own"]["addrs"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)).collect(),
            peers: peers.len(),
            online: peers.iter().filter(|p| p["online"] == true).count(),
            exit_node: text(&json["exitNode"]),
            own_id: text(&json["own"]["id"]),
            peer_list: peers.iter().map(Peer::from_json).collect(),
        }
    }

    /// MeshStatus.nameOf (v0.9.7 02daac7, 9bccdbd, 15f367d): Tailscale's
    /// ComputedName. The DNS name loses only this device's tailnet suffix,
    /// matched case-sensitively; without a DNS name the hostname is used.
    pub fn display_name<'a>(&self, name: &'a str, dns_name: &'a str) -> &'a str {
        let dns = dns_name.strip_suffix('.').unwrap_or(dns_name);
        if dns.is_empty() {
            return name;
        }
        let local = self.own_dns_name.strip_suffix('.').unwrap_or(&self.own_dns_name);
        if local.is_empty() {
            return dns;
        }
        let tail = local.split_once('.').map_or(local, |(_, rest)| rest);
        match dns.strip_suffix(tail).and_then(|head| head.strip_suffix('.')) {
            Some(head) if !head.is_empty() => head,
            _ => dns,
        }
    }

    pub fn name_of<'a>(&self, peer: &'a Peer) -> &'a str {
        self.display_name(&peer.name, &peer.dns_name)
    }

    /// _Summary's device name: this device by the same rule.
    pub fn own_display_name(&self) -> &str {
        self.display_name(&self.own_name, &self.own_dns_name)
    }

    /// tailnet_hero.dart _TailnetHeroState.poll: the bytes through every peer.
    pub fn traffic(&self) -> (u64, u64) {
        self.peer_list.iter().fold((0, 0), |(rx, tx), p| (rx + p.rx, tx + p.tx))
    }

    /// tailscale_devices.dart TailnetDevices: by name, then id; online first.
    pub fn devices(&self) -> (Vec<&Peer>, Vec<&Peer>) {
        let mut peers: Vec<&Peer> = self.peer_list.iter().collect();
        peers.sort_by_cached_key(|p| (self.name_of(p).to_lowercase(), p.id.clone()));
        peers.into_iter().partition(|p| p.online)
    }

    /// _PeerItem's badge: the exit in use, a possible exit, or its routes;
    /// the bool marks the exit in use.
    pub fn badge(&self, peer: &Peer) -> Option<(String, bool)> {
        if !self.exit_node.is_empty() && peer.id == self.exit_node {
            Some(("当前出口".into(), true))
        } else if peer.exit_option {
            Some(("可作出口".into(), false))
        } else if !peer.routes.is_empty() {
            Some((format!("{} 条子网路由", peer.routes.len()), false))
        } else {
            None
        }
    }

    /// _PeerSheet's rows: (title, value, copyable).
    pub fn details(&self, peer: &Peer) -> Vec<(String, String, bool)> {
        let date = |millis: i64| {
            chrono::DateTime::from_timestamp_millis(millis)
                .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
                .unwrap_or_default()
        };
        let mut rows = vec![("设备名称".to_string(), self.name_of(peer).to_owned(), true)];
        let current = !self.exit_node.is_empty() && self.exit_node == peer.id;
        if peer.exit_option || current {
            rows.push(("出口节点".into(), if current { "当前出口" } else { "可作出口" }.into(), false));
        }
        for address in &peer.addrs {
            rows.push(("地址".into(), address.clone(), true));
        }
        let dns = peer.dns_name.strip_suffix('.').unwrap_or(&peer.dns_name);
        if !dns.is_empty() {
            rows.push(("域名".into(), dns.to_owned(), true));
        }
        if !peer.os.is_empty() {
            rows.push(("系统".into(), peer.os.clone(), false));
        }
        if !peer.routes.is_empty() {
            rows.push(("子网路由".into(), peer.routes.join("\n"), true));
        }
        if !peer.online && peer.last_seen > 0 {
            rows.push(("状态".into(), format!("上次在线 {}", date(peer.last_seen)), false));
        }
        if peer.key_expiry > 0 {
            rows.push(("密钥到期".into(), date(peer.key_expiry), false));
        }
        rows
    }

    /// _ExitNodeItem: the choices (id, label) after 不使用 (""), the one in
    /// use (None when the saved exit is not the one running), and whether
    /// the saved exit differs from it.
    pub fn exit_choices(&self, saved: &str) -> ExitChoices {
        let candidates: Vec<&Peer> = self.peer_list.iter().filter(|p| p.exit_option && p.online && !p.addrs.is_empty()).collect();
        let mut seen = std::collections::HashSet::new();
        let duplicate: std::collections::HashSet<&str> =
            candidates.iter().map(|p| self.name_of(p)).filter(|name| !seen.insert(*name)).collect();
        let actual = self.peer_list.iter().find(|p| !self.exit_node.is_empty() && p.id == self.exit_node);
        let mismatch = !saved.is_empty() && actual.is_none_or(|a| saved != a.name && !a.addrs.iter().any(|x| x == saved));
        let current = if !self.exit_node.is_empty() {
            Some(self.exit_node.clone())
        } else if mismatch {
            None
        } else {
            Some(String::new())
        };
        let label = |id: Option<&str>| match id {
            Some("") => "不使用".to_string(),
            Some(id) => match candidates.iter().find(|p| p.id == id) {
                Some(p) if duplicate.contains(self.name_of(p)) => format!("{} ({})", self.name_of(p), p.addrs[0]),
                Some(p) => self.name_of(p).to_owned(),
                None => actual.map_or_else(|| "不可用".into(), |a| self.name_of(a).to_owned()),
            },
            None => actual.map_or_else(|| "不可用".into(), |a| self.name_of(a).to_owned()),
        };
        ExitChoices {
            options: std::iter::once((String::new(), label(Some(""))))
                .chain(candidates.iter().map(|p| (p.id.clone(), label(Some(&p.id)))))
                .collect(),
            current_label: label(current.as_deref()),
            current,
            mismatch,
            none: candidates.is_empty(),
        }
    }

    /// The address setExitNode takes for a choice, if it is still one.
    pub fn exit_address(&self, id: &str) -> Option<String> {
        self.peer_list
            .iter()
            .find(|p| p.id == id && p.online && p.exit_option)
            .and_then(|p| p.addrs.first().cloned())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExitChoices {
    pub options: Vec<(String, String)>,
    pub current: Option<String>,
    pub current_label: String,
    pub mismatch: bool,
    /// No device offers itself as an exit.
    pub none: bool,
}

/// tailscale_devices.dart _PingItemState._label.
pub fn ping_label(result: &Json) -> String {
    let via = result["via"].as_str().unwrap_or_default();
    let path = match result["path"].as_str() {
        Some("direct") => crate::i18n::t("直连").into_owned(),
        Some("peer") => crate::i18n::tf("经节点 {} 中继", &[&via]),
        _ => crate::i18n::tf("经 {} 中继", &[&via]),
    };
    format!("{path} {} ms", result["latencyUs"].as_u64().unwrap_or_default() / 1000)
}

/// tailnet.dart tailnetPhase.
pub fn phase(enabled: bool, started: bool, paused: bool, status: Option<&Result<Status, String>>) -> Phase {
    if !enabled {
        return Phase::Off;
    }
    if !started {
        return Phase::Idle;
    }
    match status {
        Some(Err(_)) => Phase::Failed,
        Some(Ok(status)) => match status.state.as_str() {
            "needsLogin" => Phase::NeedsLogin,
            "needsApproval" => Phase::NeedsApproval,
            "running" => Phase::Connected,
            "failed" => Phase::Failed,
            _ if paused => Phase::Suspended,
            _ => Phase::Connecting,
        },
        None if paused => Phase::Suspended,
        None => Phase::Connecting,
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
    fn inbound_ports_parse_and_open_as_upstream() {
        assert_eq!(parse_ports("22, 8080，22、443  80"), Some(vec![22, 8080, 443, 80]));
        assert_eq!(parse_ports(" "), Some(vec![]));
        for bad in ["0", "65536", "+80", "8o", "-1", "1.5"] {
            assert_eq!(parse_ports(bad), None, "{bad}");
        }
        assert_eq!(inbound_issue(false, "1, 22"), Some("TCP 端口 1 由 Tailscale 使用。"));
        assert_eq!(inbound_issue(true, "1"), None);
        assert_eq!(inbound_issue(true, "x"), Some("请输入 1 到 65535 的端口，用逗号分隔。"));
        assert_eq!(join_ports(&[22, 443]), "22, 443");
        let mut s = Tailscale { inbound: Inbound { tcp: vec![22], udp: vec![] }, ..Default::default() };
        assert_eq!(s.open_inbound(), Json::Null);
        s.enable = true;
        assert_eq!(s.open_inbound(), serde_json::json!({"tcp": [22], "udp": []}));
        let saved: Tailscale = serde_json::from_value(serde_json::json!({"enable": true, "inbound": {"udp": [53]}})).unwrap();
        assert_eq!(saved.inbound, Inbound { tcp: vec![], udp: vec![53] });
    }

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
        assert_eq!(phase(false, true, false, None), Phase::Off);
        assert_eq!(phase(true, false, true, None), Phase::Idle);
        assert_eq!(phase(true, true, false, None), Phase::Connecting);
        assert_eq!(phase(true, true, true, Some(&Err("x".into()))), Phase::Failed);
        let login = Status::from_json(&serde_json::json!({"state":"needsLogin","login":{"state":"ready","url":"https://login"},"name":"","exitNode":"","peers":[]}));
        assert_eq!(login.login_url, "https://login");
        assert_eq!(phase(true, true, true, Some(&Ok(login))), Phase::NeedsLogin);
        let running = serde_json::json!({"state":"running","login":{"state":"idle"},"name":"net","exitNode":"","peers":[{"online":true},{"online":false}]});
        assert_eq!(phase(true, true, true, status(running.clone()).as_ref()), Phase::Connected);
        // tailnetPhase (49bab1c): suspended only before Tailscale connects.
        assert_eq!(phase(true, true, true, None), Phase::Suspended);
        let stopped = serde_json::json!({"state":"stopped","login":{"state":"idle"},"name":"","exitNode":"","peers":[]});
        assert_eq!(phase(true, true, true, status(stopped.clone()).as_ref()), Phase::Suspended);
        assert_eq!(phase(true, true, false, status(stopped).as_ref()), Phase::Connecting);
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

    fn status() -> Status {
        Status::from_json(&serde_json::json!({
            "state": "running", "name": "example.ts.net", "exitNode": "n2",
            "own": {"id": "me", "name": "desk", "dnsName": "desk.example.ts.net.", "addrs": ["100.64.0.7"]},
            "peers": [
                {"id": "n3", "name": "beta", "dnsName": "beta.example.ts.net.", "addrs": ["100.64.0.3"], "os": "linux", "online": true, "exitOption": true, "lastSeen": 0, "keyExpiry": 0, "routes": [], "rx": 10, "tx": 1},
                {"id": "n2", "name": "Alpha", "dnsName": "", "addrs": ["100.64.0.2"], "os": "", "online": true, "exitOption": true, "lastSeen": 0, "keyExpiry": 0, "routes": [], "rx": 5, "tx": 2},
                {"id": "n4", "name": "beta", "dnsName": "", "addrs": ["100.64.0.4"], "os": "", "online": true, "exitOption": true, "lastSeen": 0, "keyExpiry": 0, "routes": [], "rx": 0, "tx": 0},
                {"id": "n1", "name": "gamma", "dnsName": "", "addrs": [], "os": "", "online": false, "exitOption": false, "lastSeen": 1700000000000i64, "keyExpiry": 0, "routes": ["10.0.0.0/8", "192.168.1.0/24"], "rx": 0, "tx": 0}
            ]
        }))
    }

    #[test]
    fn devices_sort_by_name_and_split_by_presence() {
        let s = status();
        let (online, offline) = s.devices();
        assert_eq!(online.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["n2", "n3", "n4"]);
        assert_eq!(offline[0].id, "n1");
        assert_eq!(s.badge(online[0]), Some(("当前出口".into(), true)));
        assert_eq!(s.badge(online[1]), Some(("可作出口".into(), false)));
        assert_eq!(s.badge(offline[0]), Some(("2 条子网路由".into(), false)));
        assert_eq!(s.traffic(), (15, 3));
        let rows = s.details(online[1]);
        assert!(rows.contains(&("域名".into(), "beta.example.ts.net".into(), true)));
        assert!(rows.contains(&("出口节点".into(), "可作出口".into(), false)));
        let gone = s.details(offline[0]);
        assert!(gone.iter().any(|(t, v, _)| t == "状态" && v.starts_with("上次在线 2023-11-1")));
        assert!(gone.contains(&("子网路由".into(), "10.0.0.0/8\n192.168.1.0/24".into(), true)));
    }

    #[test]
    fn devices_go_by_their_magicdns_name() {
        let mut s = status();
        let named = |s: &Status, dns: &str| s.display_name("host", dns).to_owned();
        // No own DNS name yet: a peer's DNS name stays whole.
        let mut fresh = s.clone();
        fresh.own_dns_name.clear();
        assert_eq!(named(&fresh, "beta.example.ts.net."), "beta.example.ts.net");
        assert_eq!(named(&fresh, ""), "host");
        assert_eq!(named(&s, "beta.example.ts.net."), "beta");
        // Matched case-sensitively, and only this tailnet's suffix.
        assert_eq!(named(&s, "beta.Example.ts.net."), "beta.Example.ts.net");
        assert_eq!(named(&s, "shared.other.ts.net."), "shared.other.ts.net");
        assert_eq!(named(&s, "example.ts.net"), "example.ts.net");
        assert_eq!(s.own_display_name(), "desk");
        // A single-label own name is the suffix itself.
        s.own_dns_name = "lab".into();
        assert_eq!(named(&s, "beta.lab"), "beta");
        assert_eq!(named(&s, "lab"), "lab");
        s.own_dns_name = "desk.example.ts.net.".into();
        s.peer_list[0].dns_name = "zeta.example.ts.net.".into();
        let (online, _) = s.devices();
        assert_eq!(online.iter().map(|p| s.name_of(p)).collect::<Vec<_>>(), ["Alpha", "beta", "zeta"]);
        assert!(s.details(online[2]).contains(&("设备名称".into(), "zeta".into(), true)));
        let labels: Vec<String> = s.exit_choices("").options.into_iter().map(|(_, l)| l).collect();
        assert_eq!(labels, ["不使用", "zeta", "Alpha", "beta"]);
    }

    #[test]
    fn exit_choices_follow_the_exit_node_item() {
        let s = status();
        let c = s.exit_choices("100.64.0.2");
        assert_eq!(c.current.as_deref(), Some("n2"));
        assert!(!c.mismatch);
        assert_eq!(c.current_label, "Alpha");
        // Two devices called beta carry their address.
        let labels: Vec<&str> = c.options.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(labels, ["不使用", "beta (100.64.0.3)", "Alpha", "beta (100.64.0.4)"]);
        let mut idle = s.clone();
        idle.exit_node.clear();
        let c = idle.exit_choices("100.64.0.9");
        assert!(c.mismatch);
        assert_eq!(c.current, None);
        assert_eq!(idle.exit_choices("").current.as_deref(), Some(""));
        assert_eq!(s.exit_address("n3").as_deref(), Some("100.64.0.3"));
        assert_eq!(s.exit_address("n1"), None);
    }

    #[test]
    fn ping_labels_name_the_path() {
        assert_eq!(ping_label(&serde_json::json!({"latencyUs": 12_400, "path": "direct", "via": ""})), "直连 12 ms");
        assert_eq!(ping_label(&serde_json::json!({"latencyUs": 80_000, "path": "relay", "via": "hkg"})), "经 hkg 中继 80 ms");
        assert_eq!(ping_label(&serde_json::json!({"latencyUs": 5_000, "path": "peer", "via": "n2"})), "经节点 n2 中继 5 ms");
    }
}
