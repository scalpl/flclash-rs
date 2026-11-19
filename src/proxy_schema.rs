//! Port of FlClash be847366 `lib/models/clash_config.dart` (customProxyTypes,
//! cipher lists, `CustomProxyExt`) and `lib/enum/enum.dart` (`ProxyField`,
//! `ProxyFieldKind`, `IpVersion`). A proxy stays the raw mapping the core
//! parses; this module only describes which keys each type reads, so the
//! custom import identity check and a native proxy form share one table.
//! Keep the variant order, paths and match arms aligned with upstream when
//! following updates.
// Consumers (custom import, native proxy form) land in the following batches.
#![cfg_attr(not(test), allow(dead_code))]
use serde_yaml::{Mapping, Value};

/// The `type` values `adapter.ParseProxy` accepts, in its own order.
pub const CUSTOM_PROXY_TYPES: &[&str] = &[
    "ss", "ssr", "socks5", "http", "vmess", "vless", "snell", "trojan", "hysteria",
    "hysteria2", "wireguard", "tuic", "shadowquic", "gost-relay", "direct", "dns", "reject",
    "rematch", "ssh", "mieru", "anytls", "sudoku", "masque", "trusttunnel", "openvpn",
    "tailscale", "zerotier", "easytier",
];

const SS_CIPHERS: &[&str] = &[
    "aes-128-gcm",
    "aes-192-gcm",
    "aes-256-gcm",
    "chacha20-ietf-poly1305",
    "xchacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
    "aes-128-ctr",
    "aes-192-ctr",
    "aes-256-ctr",
    "aes-128-cfb",
    "aes-192-cfb",
    "aes-256-cfb",
    "rc4-md5",
    "chacha20-ietf",
    "xchacha20",
    "chacha20",
    "none",
];
const SSR_CIPHERS: &[&str] = &[
    "aes-128-ctr",
    "aes-192-ctr",
    "aes-256-ctr",
    "aes-128-cfb",
    "aes-192-cfb",
    "aes-256-cfb",
    "rc4-md5",
    "chacha20-ietf",
    "xchacha20",
    "chacha20",
    "none",
];
/// enum.dart IpVersion values.
const IP_VERSIONS: &[&str] = &["dual", "ipv4", "ipv6", "ipv4-prefer", "ipv6-prefer"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyFieldKind {
    Text,
    Secret,
    Number,
    Toggle,
    Choice,
    List,
    Map,
}

macro_rules! fields {
    ($($name:ident => [$($p:literal),+] $(, $kind:ident)?;)+) => {
        /// A key of a proxy definition the form edits, at its path.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ProxyField { $($name),+ }
        impl ProxyField {
            pub const VALUES: &'static [ProxyField] = &[$(ProxyField::$name),+];
            pub fn path(self) -> &'static [&'static str] {
                match self { $(ProxyField::$name => &[$($p),+]),+ }
            }
            pub fn kind(self) -> ProxyFieldKind {
                match self { $(ProxyField::$name => fields!(@kind $($kind)?)),+ }
            }
        }
    };
    (@kind) => { ProxyFieldKind::Text };
    (@kind $kind:ident) => { ProxyFieldKind::$kind };
}
fields! {
    Username => ["username"];
    Password => ["password"], Secret;
    Uuid => ["uuid"];
    Psk => ["psk"], Secret;
    Key => ["key"], Secret;
    PrivateKey => ["private-key"], Secret;
    PublicKey => ["public-key"];
    PrivateKeyPassphrase => ["private-key-passphrase"], Secret;
    PreSharedKey => ["pre-shared-key"], Secret;
    AuthStr => ["auth-str"], Secret;
    Cipher => ["cipher"], Choice;
    AlterId => ["alterId"], Number;
    Protocol => ["protocol"], Choice;
    Obfs => ["obfs"], Choice;
    Transport => ["transport"], Choice;
    Up => ["up"];
    Down => ["down"];
    Network => ["network"], Choice;
    Flow => ["flow"], Choice;
    WsPath => ["ws-opts", "path"];
    WsHost => ["ws-opts", "headers", "Host"];
    WsHeaders => ["ws-opts", "headers"], Map;
    WsMaxEarlyData => ["ws-opts", "max-early-data"], Number;
    WsEarlyDataHeaderName => ["ws-opts", "early-data-header-name"];
    WsHttpUpgrade => ["ws-opts", "v2ray-http-upgrade"], Toggle;
    WsHttpUpgradeFastOpen => ["ws-opts", "v2ray-http-upgrade-fast-open"], Toggle;
    HttpMethod => ["http-opts", "method"];
    HttpPath => ["http-opts", "path"], List;
    HttpHost => ["http-opts", "headers", "Host"], List;
    HttpHeaders => ["http-opts", "headers"], Map;
    H2Host => ["h2-opts", "host"], List;
    H2Path => ["h2-opts", "path"];
    GrpcServiceName => ["grpc-opts", "grpc-service-name"];
    XhttpPath => ["xhttp-opts", "path"];
    XhttpHost => ["xhttp-opts", "host"];
    MkcpSeed => ["mkcp-opts", "seed"], Secret;
    MkcpHeader => ["mkcp-opts", "header"], Choice;
    MekyaUrl => ["mekya-opts", "url"];
    Headers => ["headers"], Map;
    Tls => ["tls"], Toggle;
    Sni => ["sni"];
    Servername => ["servername"];
    Alpn => ["alpn"], List;
    SkipCertVerify => ["skip-cert-verify"], Toggle;
    ClientFingerprint => ["client-fingerprint"], Choice;
    RealityPublicKey => ["reality-opts", "public-key"];
    RealityShortId => ["reality-opts", "short-id"];
    Plugin => ["plugin"], Choice;
    PluginMode => ["plugin-opts", "mode"];
    PluginHost => ["plugin-opts", "host"];
    PluginPath => ["plugin-opts", "path"];
    PluginUsername => ["plugin-opts", "username"];
    PluginPassword => ["plugin-opts", "password"], Secret;
    PluginVersion => ["plugin-opts", "version"], Number;
    PluginVersionHint => ["plugin-opts", "version-hint"], Choice;
    PluginRestlsScript => ["plugin-opts", "restls-script"];
    PluginKey => ["plugin-opts", "key"], Secret;
    PluginCrypt => ["plugin-opts", "crypt"], Choice;
    PluginTls => ["plugin-opts", "tls"], Toggle;
    PluginMux => ["plugin-opts", "mux"], Toggle;
    PluginSkipCertVerify => ["plugin-opts", "skip-cert-verify"], Toggle;
    UdpOverTcp => ["udp-over-tcp"], Toggle;
    ProtocolParam => ["protocol-param"];
    ObfsParam => ["obfs-param"];
    ObfsPassword => ["obfs-password"], Secret;
    ObfsSecret => ["obfs"], Secret;
    ObfsMode => ["obfs-opts", "mode"], Choice;
    ObfsHost => ["obfs-opts", "host"];
    Version => ["version"], Number;
    Ports => ["ports"];
    HopInterval => ["hop-interval"];
    CongestionController => ["congestion-controller"], Choice;
    UdpRelayMode => ["udp-relay-mode"], Choice;
    ReduceRtt => ["reduce-rtt"], Toggle;
    Ip => ["ip"];
    Ipv6 => ["ipv6"];
    AllowedIps => ["allowed-ips"], List;
    Dns => ["dns"], List;
    RemoteDnsResolve => ["remote-dns-resolve"], Toggle;
    Mtu => ["mtu"], Number;
    Tfo => ["tfo"], Toggle;
    Mptcp => ["mptcp"], Toggle;
    InterfaceName => ["interface-name"];
    RoutingMark => ["routing-mark"], Number;
    IpVersion => ["ip-version"], Choice;
}

/// Dart `toString()` of a scalar; collections have no useful text form here.
pub fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Tagged(t) => scalar_text(&t.value),
        _ => None,
    }
}

/// mihomo matches struct keys, like HTTP header names, in any case.
fn key_in(map: &Mapping, key: &str) -> Option<Value> {
    let exact = Value::String(key.into());
    if map.contains_key(&exact) {
        return Some(exact);
    }
    let lower = key.to_lowercase();
    map.keys()
        .find(|k| scalar_text(k).is_some_and(|t| t.to_lowercase() == lower))
        .cloned()
}
fn is_empty(value: &Option<Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Mapping(m)) => m.is_empty(),
        _ => false,
    }
}
fn with_path(map: &Mapping, path: &[&str], value: Option<Value>) -> Mapping {
    let (key, rest) = path.split_first().expect("non-empty path");
    let mut next = map.clone();
    let existing = key_in(&next, key).unwrap_or_else(|| Value::String((*key).into()));
    let child = if rest.is_empty() {
        value
    } else {
        let inner = match next.get(&existing) {
            Some(Value::Mapping(m)) => m.clone(),
            _ => Mapping::new(),
        };
        Some(Value::Mapping(with_path(&inner, rest, value)))
    };
    if is_empty(&child) {
        next.shift_remove(&existing);
    } else {
        // IndexMap keeps an existing key's position, as Dart's map does.
        next.insert(existing, child.unwrap());
    }
    next
}

/// One app-level proxy, kept as the raw mapping the core parses.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomProxy {
    pub definition: Mapping,
}

impl CustomProxy {
    pub fn new(definition: Mapping) -> Self {
        Self { definition }
    }
    pub fn from_value(value: &Value) -> Self {
        Self::new(value.as_mapping().cloned().unwrap_or_default())
    }
    fn text(&self, key: &str) -> Option<String> {
        self.definition.get(key).and_then(scalar_text)
    }
    pub fn name(&self) -> String {
        self.text("name").unwrap_or_default()
    }
    pub fn kind(&self) -> String {
        self.text("type").unwrap_or_default()
    }
    pub fn server(&self) -> Option<String> {
        self.text("server")
    }
    pub fn port(&self) -> Option<i64> {
        match self.definition.get("port")? {
            Value::Number(n) => n.as_i64(),
            other => scalar_text(other)?.parse().ok(),
        }
    }
    pub fn address(&self) -> Option<String> {
        let server = self.server().filter(|s| !s.is_empty())?;
        Some(match self.port() {
            Some(port) => format!("{server}:{port}"),
            None => server,
        })
    }

    pub fn required_keys(&self) -> &'static [&'static str] {
        match self.kind().as_str() {
            "ss" => &["server", "port", "password", "cipher"],
            "ssr" => &["server", "port", "password", "cipher", "obfs", "protocol"],
            "vmess" => &["server", "port", "uuid", "alterId", "cipher"],
            "vless" => &["server", "port", "uuid"],
            "snell" => &["server", "port", "psk"],
            "trojan" | "anytls" => &["server", "port", "password"],
            "hysteria" => &["server", "up", "down"],
            "hysteria2" => &["server"],
            "wireguard" => &["private-key"],
            "ssh" => &["server", "port", "username"],
            "mieru" => &["server", "transport", "username", "password"],
            "sudoku" => &["server", "port", "key"],
            "masque" => &["server", "port", "private-key", "public-key"],
            "openvpn" => &["server", "port", "ca"],
            "zerotier" => &["network"],
            "socks5" | "http" | "tuic" | "shadowquic" | "gost-relay" | "trusttunnel" => {
                &["server", "port"]
            }
            _ => &[],
        }
    }

    /// The rows the form always shows: the credentials and required keys.
    pub fn fields(&self) -> &'static [ProxyField] {
        use ProxyField::*;
        match self.kind().as_str() {
            "ss" => &[Cipher, Password],
            "ssr" => &[Cipher, Protocol, Obfs, Password],
            "vmess" => &[Cipher, AlterId, Uuid],
            "vless" => &[Uuid],
            "tuic" => &[Uuid, Password],
            "trojan" | "anytls" | "hysteria2" => &[Password],
            "hysteria" => &[Up, Down, AuthStr],
            "snell" => &[Psk],
            "sudoku" => &[Key],
            "wireguard" | "masque" => &[PrivateKey, PublicKey],
            "mieru" => &[Transport, Username, Password],
            "socks5" | "http" | "ssh" | "shadowquic" | "trusttunnel" | "gost-relay"
            | "openvpn" => &[Username, Password],
            _ => &[],
        }
    }
    /// The username, password and UUID among `fields`.
    pub fn credentials(&self) -> Vec<ProxyField> {
        use ProxyField::*;
        self.fields()
            .iter()
            .copied()
            .filter(|f| matches!(f, Username | Password | Uuid))
            .collect()
    }
    /// What tells one account on a server from another.
    pub fn account_keys(&self) -> Vec<ProxyField> {
        use ProxyField::*;
        self.fields()
            .iter()
            .copied()
            .filter(|f| matches!(f, Username | Password | Uuid | Psk | Key | PrivateKey | AuthStr))
            .collect()
    }
    /// The keys the form adds one at a time.
    pub fn options(&self) -> Vec<ProxyField> {
        let fields = self.fields();
        ProxyField::VALUES
            .iter()
            .copied()
            .filter(|f| !fields.contains(f) && self.offers(*f))
            .collect()
    }

    fn offers(&self, field: ProxyField) -> bool {
        use ProxyField::*;
        let kind = self.kind();
        let t = kind.as_str();
        let one_of = |set: &[&str]| set.contains(&t);
        match field {
            Username | Password | Uuid | Psk | Key | PublicKey | AuthStr | Cipher | AlterId
            | Transport => false,
            PrivateKey | PrivateKeyPassphrase => t == "ssh",
            PreSharedKey | AllowedIps => t == "wireguard",
            Obfs | Up | Down => t == "hysteria2",
            ObfsPassword => t == "hysteria2" && self.value_of(Obfs).is_some(),
            Protocol | ObfsSecret => t == "hysteria",
            Network => !self.choices_of(field).is_empty(),
            Flow => t == "vless",
            WsPath | WsHost | WsHeaders | WsMaxEarlyData | WsEarlyDataHeaderName
            | WsHttpUpgrade => self.uses_network("ws"),
            WsHttpUpgradeFastOpen => {
                self.uses_network("ws") && self.value_of(WsHttpUpgrade) == Some(Value::Bool(true))
            }
            HttpMethod | HttpPath | HttpHost | HttpHeaders => self.uses_network("http"),
            H2Host | H2Path => self.uses_network("h2"),
            GrpcServiceName => self.uses_network("grpc"),
            XhttpPath | XhttpHost => self.uses_network("xhttp"),
            MkcpSeed | MkcpHeader => self.uses_network("mkcp"),
            MekyaUrl => self.uses_network("mekya"),
            Headers => t == "http",
            Tls => one_of(&["socks5", "http", "vmess", "vless", "gost-relay"]),
            Sni => one_of(&[
                "http", "trojan", "hysteria", "hysteria2", "tuic", "shadowquic", "gost-relay",
                "anytls", "masque", "trusttunnel",
            ]),
            Servername => t == "vmess" || t == "vless",
            Alpn => one_of(&[
                "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic", "shadowquic",
                "anytls", "trusttunnel",
            ]),
            SkipCertVerify => one_of(&[
                "socks5", "http", "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic",
                "gost-relay", "anytls", "masque", "trusttunnel",
            ]),
            ClientFingerprint => one_of(&[
                "ss", "vmess", "vless", "snell", "trojan", "gost-relay", "anytls", "trusttunnel",
            ]),
            RealityPublicKey | RealityShortId => one_of(&["vmess", "vless", "trojan"]),
            Plugin | UdpOverTcp => t == "ss",
            PluginMode | PluginHost | PluginPath | PluginUsername | PluginPassword
            | PluginVersion | PluginVersionHint | PluginRestlsScript | PluginKey | PluginCrypt
            | PluginTls | PluginMux | PluginSkipCertVerify => {
                t == "ss" && self.plugin_reads(field.path().last().unwrap())
            }
            ProtocolParam | ObfsParam => t == "ssr",
            ObfsMode | ObfsHost | Version => t == "snell",
            Ports | HopInterval => t == "hysteria" || t == "hysteria2",
            CongestionController => one_of(&["tuic", "shadowquic", "masque", "trusttunnel"]),
            UdpRelayMode | ReduceRtt => t == "tuic",
            Ip | Ipv6 | Dns | RemoteDnsResolve | Mtu => t == "wireguard" || t == "masque",
            Tfo | Mptcp => !one_of(&[
                "dns", "reject", "rematch", "hysteria", "hysteria2", "tuic", "wireguard",
                "shadowquic", "masque", "tailscale", "zerotier", "easytier",
            ]),
            InterfaceName | RoutingMark | IpVersion => !one_of(&["dns", "reject", "rematch"]),
        }
    }
    fn plugin_reads(&self, key: &str) -> bool {
        let plugin = self.value_of(ProxyField::Plugin);
        let in_set = |set: &[&str]| set.contains(&key);
        match plugin.as_ref().and_then(Value::as_str) {
            Some("obfs") => in_set(&["mode", "host"]),
            Some("v2ray-plugin" | "gost-plugin") => {
                in_set(&["mode", "host", "path", "tls", "mux", "skip-cert-verify"])
            }
            Some("kcptun") => in_set(&["mode", "key", "crypt"]),
            Some("shadow-tls") => in_set(&["host", "password", "version", "skip-cert-verify"]),
            Some("restls") => in_set(&[
                "host",
                "password",
                "version-hint",
                "restls-script",
                "skip-cert-verify",
            ]),
            Some("jls") => in_set(&["host", "username", "password"]),
            _ => false,
        }
    }
    fn uses_network(&self, network: &str) -> bool {
        self.value_of(ProxyField::Network).as_ref().and_then(Value::as_str) == Some(network)
            && self.choices_of(ProxyField::Network).contains(&network)
    }

    /// The values the core accepts, in the order the form lists them.
    pub fn choices_of(&self, field: ProxyField) -> &'static [&'static str] {
        use ProxyField::*;
        let kind = self.kind();
        match field {
            Cipher => match kind.as_str() {
                "ss" => SS_CIPHERS,
                "ssr" => SSR_CIPHERS,
                "vmess" => &["auto", "aes-128-gcm", "chacha20-poly1305", "aes-128-cfb", "none", "zero"],
                _ => &[],
            },
            Protocol => match kind.as_str() {
                "ssr" => &[
                    "origin",
                    "auth_sha1_v4",
                    "auth_aes128_md5",
                    "auth_aes128_sha1",
                    "auth_chain_a",
                    "auth_chain_b",
                ],
                "hysteria" => &["udp", "wechat-video", "faketcp"],
                _ => &[],
            },
            Obfs => match kind.as_str() {
                "ssr" => &[
                    "plain",
                    "http_simple",
                    "http_post",
                    "random_head",
                    "tls1.2_ticket_auth",
                    "tls1.2_ticket_fastauth",
                ],
                "hysteria2" => &["salamander", "gecko"],
                _ => &[],
            },
            Transport => &["TCP", "UDP"],
            Network => match kind.as_str() {
                "vmess" => &["tcp", "ws", "http", "h2", "grpc", "mekya", "mkcp"],
                "vless" => &["tcp", "ws", "http", "h2", "grpc", "xhttp"],
                "trojan" => &["tcp", "ws", "grpc"],
                _ => &[],
            },
            Flow => &["xtls-rprx-vision"],
            ClientFingerprint => &[
                "chrome", "firefox", "safari", "ios", "android", "edge", "360", "qq", "random",
                "chrome120", "firefox120", "safari16", "none",
            ],
            Plugin => &["obfs", "v2ray-plugin", "gost-plugin", "shadow-tls", "restls", "jls", "kcptun"],
            PluginVersionHint => &["tls13", "tls12"],
            PluginCrypt => &[
                "aes", "aes-128", "aes-192", "aes-128-gcm", "salsa20", "blowfish", "twofish",
                "cast5", "3des", "tea", "xtea", "xor", "none", "null",
            ],
            MkcpHeader => &["none", "srtp", "utp", "wechat-video", "dtls", "wireguard"],
            ObfsMode => &["http", "tls", "shadow-tls", "restls", "jls"],
            CongestionController => &["cubic", "new_reno", "bbr", "bbr_meta_v1", "bbr_meta_v2"],
            UdpRelayMode => &["native", "quic"],
            IpVersion => IP_VERSIONS,
            _ => &[],
        }
    }

    pub fn value_of(&self, field: ProxyField) -> Option<Value> {
        self.value_at(field.path())
    }
    fn value_at(&self, path: &[&str]) -> Option<Value> {
        let mut value = Value::Mapping(self.definition.clone());
        for key in path {
            let Value::Mapping(map) = &value else {
                return None;
            };
            value = map.get(&key_in(map, key)?)?.clone();
        }
        Some(value).filter(|v| !v.is_null())
    }

    /// Drops the key on an empty value, with any map left empty and the
    /// options only the old value made available.
    pub fn with_field(&self, field: ProxyField, value: Option<Value>) -> Self {
        let offered = self.options();
        let mut next = Self::new(with_path(&self.definition, field.path(), value));
        let still = next.options();
        for option in offered {
            if !still.contains(&option) {
                next = Self::new(with_path(&next.definition, option.path(), None));
            }
        }
        next
    }
    /// Keeps the values the new type reads alike and fills the ones nearly
    /// every server of it takes.
    pub fn with_type(&self, kind: &str) -> Self {
        if kind == self.kind() {
            return self.clone();
        }
        let mut next = self.with_value_at(&["type"], Some(kind.into()));
        for field in ProxyField::VALUES.iter().copied() {
            let Some(value) = next.value_of(field) else {
                continue;
            };
            let choices = next.choices_of(field);
            let reads_alike = (next.fields().contains(&field) || next.options().contains(&field))
                && (self.choices_of(field) == choices
                    || value.as_str().is_some_and(|v| choices.contains(&v)));
            if !reads_alike {
                next = next.with_field(field, None);
            }
        }
        let defaults: Vec<(ProxyField, Value)> = match kind {
            "vmess" => vec![(ProxyField::Cipher, "auto".into()), (ProxyField::AlterId, 0.into())],
            "mieru" => vec![(ProxyField::Transport, "TCP".into())],
            _ => vec![],
        };
        for (field, value) in defaults {
            if next.value_of(field).is_none() {
                next = next.with_field(field, Some(value));
            }
        }
        next
    }

    pub fn strings_of(&self, path: &[&str]) -> Vec<String> {
        match self.value_at(path) {
            Some(Value::Sequence(items)) => items
                .iter()
                .map(|v| scalar_text(v).unwrap_or_else(|| serde_yaml::to_string(v).unwrap_or_default().trim().into()))
                .collect(),
            Some(Value::String(s)) if !s.is_empty() => vec![s],
            _ => vec![],
        }
    }
    /// The keys of `field`'s map that fields of their own edit.
    pub fn owned_keys_of(field: ProxyField) -> Vec<&'static str> {
        let path = field.path();
        ProxyField::VALUES
            .iter()
            .filter(|o| o.path().len() == path.len() + 1 && o.path()[..path.len()] == *path)
            .map(|o| *o.path().last().unwrap())
            .collect()
    }
    fn owned_lower(field: ProxyField) -> Vec<String> {
        Self::owned_keys_of(field).iter().map(|k| k.to_lowercase()).collect()
    }
    /// The entries of `field`'s map less the keys other fields edit, with a
    /// list of values shown as one line.
    pub fn string_map_of(&self, field: ProxyField) -> Vec<(String, String)> {
        let owned = Self::owned_lower(field);
        let Some(Value::Mapping(map)) = self.value_of(field) else {
            return vec![];
        };
        map.iter()
            .filter(|(_, v)| !v.is_null())
            .filter_map(|(k, v)| {
                let key = scalar_text(k)?;
                if owned.contains(&key.to_lowercase()) {
                    return None;
                }
                let text = match v {
                    Value::Sequence(items) => items
                        .iter()
                        .map(|i| scalar_text(i).unwrap_or_default())
                        .collect::<Vec<_>>()
                        .join(", "),
                    other => scalar_text(other).unwrap_or_default(),
                };
                Some((key, text))
            })
            .collect()
    }
    /// Keeps the keys other fields edit, and each value `entries` leaves as
    /// `string_map_of` showed it, so a list of values survives editing.
    pub fn with_entries(&self, field: ProxyField, entries: &[(String, String)]) -> Self {
        let previous = match self.value_of(field) {
            Some(Value::Mapping(m)) => m,
            _ => Mapping::new(),
        };
        let shown = self.string_map_of(field);
        let owned = Self::owned_lower(field);
        // The core reads each http-opts header as values to pick from.
        let lists_values = field == ProxyField::HttpHeaders;
        let mut next = Mapping::new();
        for (k, v) in &previous {
            if scalar_text(k).is_some_and(|k| owned.contains(&k.to_lowercase())) {
                next.insert(k.clone(), v.clone());
            }
        }
        for (key, value) in entries {
            let k = Value::String(key.clone());
            let unchanged = shown.iter().any(|(sk, sv)| sk == key && sv == value);
            let v = if unchanged {
                previous.get(&k).cloned().unwrap_or(Value::Null)
            } else if lists_values {
                Value::Sequence(vec![value.as_str().into()])
            } else {
                value.as_str().into()
            };
            next.insert(k, v);
        }
        self.with_field(field, Some(Value::Mapping(next)))
    }
    pub fn with_value_at(&self, path: &[&str], value: Option<Value>) -> Self {
        Self::new(with_path(&self.definition, path, value))
    }
}

#[cfg(test)]
mod tests {
    //! Ported from upstream test/providers/custom_state_test.dart. The groups
    //! that scan mihomo's Go option structs need the Clash.Meta submodule,
    //! which the pinned reference checkout does not include.
    use super::*;
    use ProxyField::*;
    fn proxy(yaml: &str) -> CustomProxy {
        CustomProxy::from_value(&serde_yaml::from_str(yaml).unwrap())
    }
    fn map(yaml: &str) -> Value {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_plugin_offers_only_the_plugin_opts_keys_it_reads() {
        let options_of = |plugin: &str| proxy(&format!("{{type: ss, plugin: {plugin}}}")).options();
        assert!(options_of("kcptun").contains(&PluginMode));
        assert!(!options_of("kcptun").contains(&PluginHost));
        assert!(options_of("shadow-tls").contains(&PluginHost));
        assert!(!options_of("shadow-tls").contains(&PluginMode));
        assert!(options_of("shadow-tls").contains(&PluginPassword));
        assert!(options_of("shadow-tls").contains(&PluginVersion));
        assert!(options_of("restls").contains(&PluginPassword));
        assert!(options_of("restls").contains(&PluginVersionHint));
        assert!(options_of("jls").contains(&PluginUsername));
        assert!(options_of("jls").contains(&PluginPassword));
        assert_eq!(
            proxy("{type: ss}").choices_of(Plugin),
            ["obfs", "v2ray-plugin", "gost-plugin", "shadow-tls", "restls", "jls", "kcptun"]
        );
    }

    #[test]
    fn the_form_always_shows_every_required_key_and_choice_fields_have_choices() {
        for kind in CUSTOM_PROXY_TYPES {
            let p = proxy(&format!("{{type: {kind}}}"));
            let shown: Vec<_> = p.fields().iter().map(|f| f.path()[0]).collect();
            for key in p.required_keys() {
                let exempt = matches!(*key, "server" | "port")
                    || (*kind == "openvpn" && *key == "ca")
                    || (*kind == "zerotier" && *key == "network");
                assert!(exempt || shown.contains(key), "{kind} {key}");
            }
            let mut definitions = vec![format!("{{type: {kind}, plugin: obfs, obfs: salamander}}")];
            definitions.extend(p.choices_of(Network).iter().map(|n| format!("{{type: {kind}, network: {n}}}")));
            for d in definitions {
                let p = proxy(&d);
                for f in p.fields().iter().copied().chain(p.options()) {
                    if f.kind() == ProxyFieldKind::Choice {
                        assert!(!p.choices_of(f).is_empty(), "{kind} {f:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_nested_field_adds_and_drops_the_maps_that_hold_it_in_any_case() {
        let p = proxy("{type: vless, network: ws}");
        let with_host = p.with_field(WsHost, Some("cdn.example".into()));
        assert_eq!(with_host.definition["ws-opts"], map("{headers: {Host: cdn.example}}"));
        assert_eq!(with_host.value_of(WsHost), Some("cdn.example".into()));
        assert_eq!(with_host.with_field(WsHost, None).definition, p.definition);
        let lower = proxy("{type: vless, network: ws, ws-opts: {headers: {host: a.example}}}");
        assert_eq!(lower.value_of(WsHost), Some("a.example".into()));
        assert_eq!(
            lower.with_field(WsHost, Some("b.example".into())).definition["ws-opts"],
            map("{headers: {host: b.example}}")
        );
    }

    #[test]
    fn a_header_map_leaves_host_to_its_own_field_and_keeps_listed_values() {
        let p = proxy("{type: vmess, network: http, http-opts: {headers: {Host: [a.example, b.example], Accept: [text/html, application/xml]}}}");
        assert_eq!(
            p.string_map_of(HttpHeaders),
            vec![("Accept".to_owned(), "text/html, application/xml".to_owned())]
        );
        let entries = vec![
            ("Accept".to_owned(), "text/html, application/xml".to_owned()),
            ("Connection".to_owned(), "keep-alive".to_owned()),
        ];
        assert_eq!(
            p.with_entries(HttpHeaders, &entries).definition["http-opts"],
            map("{headers: {Host: [a.example, b.example], Accept: [text/html, application/xml], Connection: [keep-alive]}}")
        );
        assert_eq!(
            p.with_entries(HttpHeaders, &[]).definition["http-opts"],
            map("{headers: {Host: [a.example, b.example]}}")
        );
        let ws = proxy("{type: vless, network: ws, ws-opts: {headers: {host: a.example, User-Agent: a}}}");
        assert_eq!(ws.string_map_of(WsHeaders), vec![("User-Agent".to_owned(), "a".to_owned())]);
        assert_eq!(
            ws.with_entries(WsHeaders, &[("User-Agent".to_owned(), "b".to_owned())]).definition["ws-opts"],
            map("{headers: {host: a.example, User-Agent: b}}")
        );
    }

    #[test]
    fn a_changed_value_drops_the_options_only_the_old_one_made_available() {
        let p = proxy("{type: vless, network: ws, packet-encoding: xudp, ws-opts: {path: /a, headers: {Host: a.example}, max-early-data: 2048}}");
        assert_eq!(
            Value::Mapping(p.with_field(Network, Some("grpc".into())).definition),
            map("{type: vless, network: grpc, packet-encoding: xudp}")
        );
        assert_eq!(
            Value::Mapping(proxy("{type: hysteria2, obfs: salamander, obfs-password: pw}").with_field(Obfs, None).definition),
            map("{type: hysteria2}")
        );
    }

    #[test]
    fn a_new_type_keeps_what_it_reads_alike_and_starts_from_common_values() {
        let p = proxy("{name: a, type: ss, cipher: aes-256-gcm, password: pw, udp-over-tcp: true}");
        let vmess = p.with_type("vmess");
        assert_eq!(Value::Mapping(vmess.definition.clone()), map("{name: a, type: vmess, cipher: auto, alterId: 0}"));
        assert_eq!(vmess.definition.keys().next(), Some(&Value::from("name")));
        assert_eq!(Value::Mapping(vmess.with_type("ss").definition), map("{name: a, type: ss}"));
        assert_eq!(
            p.with_field(Cipher, Some("aes-128-gcm".into())).with_type("vmess").definition["cipher"],
            Value::from("aes-128-gcm")
        );
        assert_eq!(Value::Mapping(p.with_type("trojan").definition), map("{name: a, type: trojan, password: pw}"));
        assert_eq!(p.with_type("ss"), p);
    }

    #[test]
    fn account_keys_identify_accounts_and_ports_parse_like_upstream() {
        let p = proxy("{type: wireguard, private-key: k, public-key: pub, port: '51820', server: s}");
        assert_eq!(p.account_keys(), vec![PrivateKey]);
        assert_eq!(p.credentials(), Vec::<ProxyField>::new());
        assert_eq!(p.address().as_deref(), Some("s:51820"));
        assert_eq!(proxy("{type: hysteria}").account_keys(), vec![AuthStr]);
        assert_eq!(proxy("{type: mieru}").credentials(), vec![Username, Password]);
        assert_eq!(proxy("{type: direct, server: ''}").address(), None);
        assert_eq!(CustomProxy::owned_keys_of(HttpHeaders), vec!["Host"]);
        let h2 = proxy("{name: n, type: vmess, alpn: [h2, 1], h2-opts: {path: /p}}");
        assert_eq!(h2.name(), "n");
        assert_eq!(h2.strings_of(Alpn.path()), vec!["h2", "1"]);
        assert_eq!(h2.strings_of(H2Path.path()), vec!["/p"]);
        assert!(h2.strings_of(H2Host.path()).is_empty());
    }
}
