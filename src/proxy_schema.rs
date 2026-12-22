//! Port of FlClash v0.9.6 `lib/models/clash_config.dart` (customProxyTypes,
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
    "rematch", "ssh", "mieru", "anytls", "naive", "sudoku", "masque", "trusttunnel", "openvpn",
    "zerotier", "easytier",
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
const OPENVPN_CIPHERS: &[&str] = &[
    "AES-128-GCM",
    "AES-192-GCM",
    "AES-256-GCM",
    "AES-128-CBC",
    "AES-192-CBC",
    "AES-256-CBC",
    "CHACHA20-POLY1305",
];
const CLIENT_FINGERPRINTS: &[&str] = &[
    "chrome", "firefox", "safari", "ios", "android", "edge", "360", "qq", "random", "chrome120",
    "firefox120", "safari16", "none",
];
const PLUGIN_CRYPTS: &[&str] = &[
    "aes", "aes-128", "aes-192", "aes-128-gcm", "salsa20", "blowfish", "twofish", "cast5", "3des",
    "tea", "xtea", "xor", "none", "null",
];
const MULTIPLEXING_LEVELS: &[&str] = &[
    "MULTIPLEXING_DEFAULT",
    "MULTIPLEXING_OFF",
    "MULTIPLEXING_LOW",
    "MULTIPLEXING_MIDDLE",
    "MULTIPLEXING_HIGH",
];
const HANDSHAKE_MODES: &[&str] = &["HANDSHAKE_DEFAULT", "HANDSHAKE_STANDARD", "HANDSHAKE_NO_WAIT"];
const OPENVPN_AUTHS: &[&str] = &["SHA256", "SHA1", "SHA384", "SHA512", "MD5"];
const CERT_PINNING_TYPES: &[&str] = &[
    "socks5", "http", "vmess", "vless", "trojan", "anytls", "hysteria", "hysteria2", "tuic",
    "gost-relay",
];
const ECH_TYPES: &[&str] = &["vmess", "vless", "trojan", "anytls", "hysteria", "hysteria2", "tuic", "naive"];
const TLS_COVER_TYPES: &[&str] = &["vmess", "vless", "trojan", "anytls"];
/// The core takes `smux` on any type; only these have servers that speak it.
const SMUX_TYPES: &[&str] = &["ss", "vmess", "vless", "trojan"];
const WEBSOCKET_PLUGIN_KEYS: &[&str] = &[
    "mode",
    "host",
    "path",
    "tls",
    "mux",
    "skip-cert-verify",
    "fingerprint",
    "certificate",
    "private-key",
    "name-cert-verify",
    "headers",
    "ech-opts",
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
    Certificate,
    PrivateKey,
}

macro_rules! fields {
    ($($name:ident => [$($p:literal),+] $(, $kind:ident)? $(@ $extra:ident)?;)+) => {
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
            /// Left for the user to add even when a choice makes it available.
            pub fn on_demand(self) -> bool {
                match self { $(ProxyField::$name => fields!(@extra $($extra)?)),+ }
            }
        }
    };
    (@kind) => { ProxyFieldKind::Text };
    (@kind $kind:ident) => { ProxyFieldKind::$kind };
    (@extra) => { false };
    (@extra $extra:ident) => { true };
}
fields! {
    Username => ["username"];
    Password => ["password"], Secret;
    Uuid => ["uuid"];
    Psk => ["psk"], Secret;
    Key => ["key"], Secret;
    PrivateKey => ["private-key"], Secret;
    SshPrivateKey => ["private-key"], PrivateKey;
    PublicKey => ["public-key"];
    Ca => ["ca"], Certificate;
    OpenVpnCert => ["cert"], Certificate @extra;
    OpenVpnKey => ["key"], PrivateKey @extra;
    TlsAuth => ["tls-auth"], PrivateKey @extra;
    TlsCrypt => ["tls-crypt"], PrivateKey @extra;
    TlsCryptV2 => ["tls-crypt-v2"], PrivateKey @extra;
    PrivateKeyPassphrase => ["private-key-passphrase"], Secret;
    PreSharedKey => ["pre-shared-key"], Secret;
    AuthStr => ["auth-str"], Secret;
    Token => ["token"], Secret @extra;
    HysteriaAuth => ["auth"], Secret @extra;
    Userkey => ["userkey"], Secret @extra;
    Cipher => ["cipher"], Choice;
    AlterId => ["alterId"], Number;
    OpenVpnProto => ["proto"], Choice @extra;
    OpenVpnAuth => ["auth"], Choice @extra;
    Protocol => ["protocol"], Choice;
    Obfs => ["obfs"], Choice;
    Transport => ["transport"], Choice;
    Up => ["up"];
    Down => ["down"];
    UpSpeed => ["up-speed"], Number @extra;
    DownSpeed => ["down-speed"], Number @extra;
    Network => ["network"], Choice;
    Flow => ["flow"], Choice;
    Encryption => ["encryption"] @extra;
    PacketEncoding => ["packet-encoding"], Choice @extra;
    Xudp => ["xudp"], Toggle @extra;
    PacketAddr => ["packet-addr"], Toggle @extra;
    GlobalPadding => ["global-padding"], Toggle @extra;
    AuthenticatedLength => ["authenticated-length"], Toggle @extra;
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
    GrpcUserAgent => ["grpc-opts", "grpc-user-agent"] @extra;
    GrpcPingInterval => ["grpc-opts", "ping-interval"], Number @extra;
    GrpcMaxConnections => ["grpc-opts", "max-connections"], Number @extra;
    GrpcMinStreams => ["grpc-opts", "min-streams"], Number @extra;
    GrpcMaxStreams => ["grpc-opts", "max-streams"], Number @extra;
    XhttpPath => ["xhttp-opts", "path"];
    XhttpHost => ["xhttp-opts", "host"];
    XhttpMode => ["xhttp-opts", "mode"], Choice @extra;
    XhttpHeaders => ["xhttp-opts", "headers"], Map @extra;
    XhttpNoGrpcHeader => ["xhttp-opts", "no-grpc-header"], Toggle @extra;
    XhttpPaddingBytes => ["xhttp-opts", "x-padding-bytes"] @extra;
    XhttpPaddingObfsMode => ["xhttp-opts", "x-padding-obfs-mode"], Toggle @extra;
    XhttpPaddingKey => ["xhttp-opts", "x-padding-key"] @extra;
    XhttpPaddingHeader => ["xhttp-opts", "x-padding-header"] @extra;
    XhttpPaddingPlacement => ["xhttp-opts", "x-padding-placement"] @extra;
    XhttpPaddingMethod => ["xhttp-opts", "x-padding-method"] @extra;
    XhttpUplinkMethod => ["xhttp-opts", "uplink-http-method"] @extra;
    XhttpSessionPlacement => ["xhttp-opts", "session-placement"] @extra;
    XhttpSessionKey => ["xhttp-opts", "session-key"] @extra;
    XhttpSessionTable => ["xhttp-opts", "session-table"] @extra;
    XhttpSessionLength => ["xhttp-opts", "session-length"] @extra;
    XhttpSeqPlacement => ["xhttp-opts", "seq-placement"] @extra;
    XhttpSeqKey => ["xhttp-opts", "seq-key"] @extra;
    XhttpUplinkDataPlacement => ["xhttp-opts", "uplink-data-placement"] @extra;
    XhttpUplinkDataKey => ["xhttp-opts", "uplink-data-key"] @extra;
    XhttpUplinkChunkSize => ["xhttp-opts", "uplink-chunk-size"] @extra;
    XhttpMaxPostBytes => ["xhttp-opts", "sc-max-each-post-bytes"] @extra;
    XhttpMinPostsInterval => ["xhttp-opts", "sc-min-posts-interval-ms"] @extra;
    XhttpReuse => ["xhttp-opts", "reuse-settings"], Map @extra;
    MkcpSeed => ["mkcp-opts", "seed"], Secret;
    MkcpHeader => ["mkcp-opts", "header"], Choice;
    MekyaUrl => ["mekya-opts", "url"];
    MasqueNetwork => ["network"], Choice @extra;
    MasqueUri => ["uri"] @extra;
    Headers => ["headers"], Map;
    Tls => ["tls"], Toggle;
    Sni => ["sni"];
    Servername => ["servername"];
    Alpn => ["alpn"], List;
    SkipCertVerify => ["skip-cert-verify"], Toggle;
    DisableSni => ["disable-sni"], Toggle @extra;
    Fingerprint => ["fingerprint"] @extra;
    Certificate => ["certificate"], Certificate @extra;
    ClientPrivateKey => ["private-key"], PrivateKey @extra;
    NameCertVerify => ["name-cert-verify"] @extra;
    ClientFingerprint => ["client-fingerprint"], Choice;
    RealityPublicKey => ["reality-opts", "public-key"];
    RealityShortId => ["reality-opts", "short-id"];
    RealityMlkem => ["reality-opts", "support-x25519mlkem768"], Toggle @extra;
    Ech => ["ech-opts", "enable"], Toggle @extra;
    EchConfig => ["ech-opts", "config"] @extra;
    EchQueryServerName => ["ech-opts", "query-server-name"] @extra;
    ShadowTlsPassword => ["shadow-tls-opts", "password"], Secret @extra;
    ShadowTlsVersion => ["shadow-tls-opts", "version"], Number @extra;
    JlsUsername => ["jls-opts", "username"] @extra;
    JlsPassword => ["jls-opts", "password"], Secret @extra;
    Plugin => ["plugin"], Choice;
    PluginMode => ["plugin-opts", "mode"], Choice;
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
    PluginFingerprint => ["plugin-opts", "fingerprint"] @extra;
    PluginCertificate => ["plugin-opts", "certificate"], Certificate @extra;
    PluginPrivateKey => ["plugin-opts", "private-key"], PrivateKey @extra;
    PluginNameCertVerify => ["plugin-opts", "name-cert-verify"] @extra;
    PluginAlpn => ["plugin-opts", "alpn"], List @extra;
    PluginHeaders => ["plugin-opts", "headers"], Map @extra;
    PluginHttpUpgrade => ["plugin-opts", "v2ray-http-upgrade"], Toggle @extra;
    PluginHttpUpgradeFastOpen => ["plugin-opts", "v2ray-http-upgrade-fast-open"], Toggle @extra;
    PluginEch => ["plugin-opts", "ech-opts", "enable"], Toggle @extra;
    PluginEchConfig => ["plugin-opts", "ech-opts", "config"] @extra;
    PluginEchQueryServerName => ["plugin-opts", "ech-opts", "query-server-name"] @extra;
    UdpOverTcp => ["udp-over-tcp"], Toggle;
    UdpOverTcpVersion => ["udp-over-tcp-version"], Number @extra;
    TrojanSs => ["ss-opts", "enabled"], Toggle @extra;
    TrojanSsMethod => ["ss-opts", "method"], Choice;
    TrojanSsPassword => ["ss-opts", "password"], Secret;
    ProtocolParam => ["protocol-param"];
    ObfsParam => ["obfs-param"];
    ObfsPassword => ["obfs-password"], Secret;
    ObfsSecret => ["obfs"], Secret;
    ObfsMode => ["obfs-opts", "mode"], Choice;
    ObfsHost => ["obfs-opts", "host"];
    ObfsOptsUsername => ["obfs-opts", "username"];
    ObfsOptsPassword => ["obfs-opts", "password"], Secret;
    ObfsOptsVersion => ["obfs-opts", "version"], Number;
    ObfsOptsAlpn => ["obfs-opts", "alpn"], List @extra;
    ObfsOptsFingerprint => ["obfs-opts", "fingerprint"] @extra;
    ObfsOptsCertificate => ["obfs-opts", "certificate"], Certificate @extra;
    ObfsOptsPrivateKey => ["obfs-opts", "private-key"], PrivateKey @extra;
    ObfsOptsNameCertVerify => ["obfs-opts", "name-cert-verify"] @extra;
    ObfsOptsSkipCertVerify => ["obfs-opts", "skip-cert-verify"], Toggle @extra;
    Version => ["version"], Number;
    Reuse => ["reuse"], Toggle @extra;
    SnellMode => ["mode"], Choice @extra;
    ObfsMinPacketSize => ["obfs-min-packet-size"], Number @extra;
    ObfsMaxPacketSize => ["obfs-max-packet-size"], Number @extra;
    Ports => ["ports"];
    HopInterval => ["hop-interval"];
    ObfsProtocol => ["obfs-protocol"] @extra;
    CongestionController => ["congestion-controller"], Choice;
    UdpRelayMode => ["udp-relay-mode"], Choice;
    Cwnd => ["cwnd"], Number @extra;
    BbrProfile => ["bbr-profile"], Choice @extra;
    UdpOverStream => ["udp-over-stream"], Toggle @extra;
    UdpOverStreamVersion => ["udp-over-stream-version"], Number @extra;
    FastOpen => ["fast-open"], Toggle @extra;
    ServerIp => ["ip"] @extra;
    HeartbeatInterval => ["heartbeat-interval"], Number @extra;
    RequestTimeout => ["request-timeout"], Number @extra;
    HandshakeTimeout => ["handshake-timeout"], Number @extra;
    KeepAliveInterval => ["keep-alive-interval"], Number @extra;
    QuicVersions => ["quic-versions"], List @extra;
    MaxUdpRelayPacketSize => ["max-udp-relay-packet-size"], Number @extra;
    MaxOpenStreams => ["max-open-streams"], Number @extra;
    MaxDatagramFrameSize => ["max-datagram-frame-size"], Number @extra;
    RecvWindowConn => ["recv-window-conn"], Number @extra;
    RecvWindow => ["recv-window"], Number @extra;
    InitialStreamWindow => ["initial-stream-receive-window"], Number @extra;
    MaxStreamWindow => ["max-stream-receive-window"], Number @extra;
    Quic => ["quic"], Toggle;
    QuicCongestionControl => ["quic-congestion-control"], Choice;
    QuicSessionReceiveWindow => ["quic-session-receive-window"], Number @extra;
    StreamReceiveWindow => ["stream-receive-window"], Number @extra;
    InsecureConcurrency => ["insecure-concurrency"], Number @extra;
    InitialConnectionWindow => ["initial-connection-receive-window"], Number @extra;
    MaxConnectionWindow => ["max-connection-receive-window"], Number @extra;
    DisableMtuDiscovery => ["disable-mtu-discovery"], Toggle @extra;
    UdpMtu => ["udp-mtu"], Number @extra;
    Realm => ["realm-opts", "enable"], Toggle @extra;
    RealmServerUrl => ["realm-opts", "server-url"];
    RealmToken => ["realm-opts", "token"], Secret;
    RealmId => ["realm-opts", "realm-id"];
    RealmStunServers => ["realm-opts", "stun-servers"], List @extra;
    RealmSni => ["realm-opts", "sni"] @extra;
    RealmAlpn => ["realm-opts", "alpn"], List @extra;
    RealmSkipCertVerify => ["realm-opts", "skip-cert-verify"], Toggle @extra;
    RealmFingerprint => ["realm-opts", "fingerprint"] @extra;
    RealmCertificate => ["realm-opts", "certificate"], Certificate @extra;
    RealmPrivateKey => ["realm-opts", "private-key"], PrivateKey @extra;
    RealmNameCertVerify => ["realm-opts", "name-cert-verify"] @extra;
    IdleSessionCheckInterval => ["idle-session-check-interval"], Number @extra;
    IdleSessionTimeout => ["idle-session-timeout"], Number @extra;
    MinIdleSession => ["min-idle-session"], Number @extra;
    ClientMetadata => ["client-metadata"] @extra;
    DisableReuse => ["disable-reuse"], Toggle @extra;
    PortRange => ["port-range"] @extra;
    Multiplexing => ["multiplexing"], Choice @extra;
    HandshakeMode => ["handshake-mode"], Choice @extra;
    TrafficPattern => ["traffic-pattern"] @extra;
    HostKey => ["host-key"], List @extra;
    HostKeyAlgorithms => ["host-key-algorithms"], List @extra;
    GostForward => ["forward"], Toggle @extra;
    GostMux => ["mux"], Toggle @extra;
    TargetRematchName => ["target-rematch-name"] @extra;
    TargetSubRule => ["target-sub-rule"] @extra;
    Ip => ["ip"];
    Ipv6 => ["ipv6"];
    Dns => ["dns"], List;
    RemoteDnsResolve => ["remote-dns-resolve"], Toggle;
    Mtu => ["mtu"], Number;
    PersistentKeepalive => ["persistent-keepalive"], Number @extra;
    RefreshServerIpInterval => ["refresh-server-ip-interval"], Number @extra;
    IpStackCongestion => ["ip-stack", "congestion-controller"], Choice @extra;
    AmneziaWg => ["amnezia-wg-option"], Map @extra;
    KeyDirection => ["key-direction"], Choice @extra;
    CompLzo => ["comp-lzo"], Choice @extra;
    DataCiphers => ["data-ciphers"], List @extra;
    DataCiphersFallback => ["data-ciphers-fallback"], Choice @extra;
    Ping => ["ping"], Number @extra;
    PingRestart => ["ping-restart"], Number @extra;
    TranWindow => ["tran-window"], Number @extra;
    PeerInfo => ["peer-info"], Map @extra;
    Tfo => ["tfo"], Toggle;
    Mptcp => ["mptcp"], Toggle;
    InterfaceName => ["interface-name"];
    RoutingMark => ["routing-mark"], Number;
    IpVersion => ["ip-version"], Choice;
    Smux => ["smux", "enabled"], Toggle @extra;
    SmuxProtocol => ["smux", "protocol"], Choice @extra;
    SmuxMaxConnections => ["smux", "max-connections"], Number @extra;
    SmuxMinStreams => ["smux", "min-streams"], Number @extra;
    SmuxMaxStreams => ["smux", "max-streams"], Number @extra;
    SmuxPadding => ["smux", "padding"], Toggle @extra;
    SmuxOnlyTcp => ["smux", "only-tcp"], Toggle @extra;
    SmuxStatistic => ["smux", "statistic"], Toggle @extra;
    SmuxBrutal => ["smux", "brutal-opts", "enabled"], Toggle @extra;
    SmuxBrutalUp => ["smux", "brutal-opts", "up"];
    SmuxBrutalDown => ["smux", "brutal-opts", "down"];
}

impl ProxyField {
    /// The form's key for this field: its path, and its name too where an
    /// earlier field reads the same key, as ssh's `private-key` after
    /// WireGuard's.
    pub fn key(self) -> String {
        let path = self.path().join(".");
        let first = Self::VALUES.iter().find(|o| o.path() == self.path());
        if first != Some(&self) {
            format!("{path}#{self:?}")
        } else {
            path
        }
    }
    pub fn by_key(key: &str) -> Option<Self> {
        Self::VALUES.iter().copied().find(|f| f.key() == key)
    }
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

/// Types can name one key differently, and only one of those fields may
/// judge its value: the first of `readers` to read the key says which.
fn judges_key(field: ProxyField, readers: &[Vec<ProxyField>]) -> bool {
    for reader in readers {
        let named: Vec<_> = reader.iter().filter(|o| o.path() == field.path()).collect();
        if !named.is_empty() {
            return named.contains(&&field);
        }
    }
    true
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
            // 2d8b3b01: the core reads peers unless the node listens.
            "easytier" if self.definition.contains_key("listeners") => &["network-name"],
            "easytier" => &["network-name", "peers"],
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
            "socks5" | "http" | "tuic" | "shadowquic" | "gost-relay" | "naive" | "trusttunnel" => {
                &["server", "port"]
            }
            _ => &[],
        }
    }

    /// `_protocol`: the rows the form always shows, and what tells one
    /// account on a server from another.
    fn protocol(&self) -> (&'static [ProxyField], &'static [ProxyField]) {
        use ProxyField::*;
        match self.kind().as_str() {
            "ss" => (&[Cipher, Password], &[Password]),
            "ssr" => (&[Cipher, Protocol, Obfs, Password], &[Password]),
            "vmess" => (&[Cipher, AlterId, Uuid], &[Uuid]),
            "vless" => (&[Uuid], &[Uuid]),
            "tuic" => (&[Uuid, Password], &[Uuid, Password, Token]),
            "trojan" | "anytls" | "hysteria2" => (&[Password], &[Password]),
            "hysteria" => (&[Up, Down, AuthStr], &[AuthStr, HysteriaAuth]),
            "snell" => (&[Psk], &[Psk, Userkey]),
            "sudoku" => (&[Key], &[Key]),
            "wireguard" => (&[PrivateKey, PublicKey], &[PrivateKey, PreSharedKey]),
            "masque" => (&[PrivateKey, PublicKey], &[PrivateKey]),
            "mieru" => (&[Transport, Username, Password], &[Username, Password]),
            "socks5" | "http" | "shadowquic" | "trusttunnel" | "gost-relay" | "naive" => {
                (&[Username, Password], &[Username, Password])
            }
            "ssh" => (
                &[Username, Password],
                &[Username, Password, SshPrivateKey, PrivateKeyPassphrase],
            ),
            "openvpn" => (&[Ca, Username, Password], &[Username, Password, OpenVpnCert, OpenVpnKey]),
            _ => (&[], &[]),
        }
    }
    /// The rows the form always shows: the credentials and required keys.
    pub fn fields(&self) -> &'static [ProxyField] {
        self.protocol().0
    }
    /// What tells one account on a server from another.
    pub fn account_keys(&self) -> Vec<ProxyField> {
        self.protocol().1.to_vec()
    }
    /// The keys the form adds one at a time, each left to the core's default
    /// until then.
    pub fn options(&self) -> Vec<ProxyField> {
        let fields = self.fields();
        ProxyField::VALUES
            .iter()
            .copied()
            .filter(|f| !fields.contains(f) && self.offers(*f))
            .collect()
    }

    fn is_on(&self, field: ProxyField) -> bool {
        self.value_of(field) == Some(Value::Bool(true))
    }
    fn str_is(&self, field: ProxyField, text: &str) -> bool {
        self.value_of(field).as_ref().and_then(Value::as_str) == Some(text)
    }

    fn offers(&self, field: ProxyField) -> bool {
        use ProxyField::*;
        let kind = self.kind();
        let t = kind.as_str();
        let one_of = |set: &[&str]| set.contains(&t);
        match field {
            // _offersProtocolKey
            Cipher | OpenVpnProto | OpenVpnAuth | KeyDirection | CompLzo | DataCiphers
            | DataCiphersFallback | Ping | PingRestart | TranWindow | OpenVpnCert | OpenVpnKey
            | TlsAuth | TlsCrypt | TlsCryptV2 | PeerInfo => t == "openvpn",
            Token | ServerIp | DisableSni | HeartbeatInterval | RequestTimeout
            | MaxUdpRelayPacketSize => t == "tuic",
            HysteriaAuth | UpSpeed | DownSpeed | ObfsProtocol => t == "hysteria",
            Userkey | Reuse | SnellMode => t == "snell",
            SshPrivateKey | PrivateKeyPassphrase => t == "ssh",
            PreSharedKey => t == "wireguard",
            Obfs => t == "hysteria2",
            Up | Down => t == "hysteria2" || t == "shadowquic",
            ObfsPassword => t == "hysteria2" && self.value_of(Obfs).is_some(),
            ObfsMinPacketSize | ObfsMaxPacketSize => t == "hysteria2" && self.str_is(Obfs, "gecko"),
            Protocol | ObfsSecret => t == "hysteria",
            Flow | Encryption => t == "vless",
            PacketEncoding | Xudp | PacketAddr => t == "vmess" || t == "vless",
            GlobalPadding | AuthenticatedLength => t == "vmess",
            IdleSessionCheckInterval | IdleSessionTimeout | MinIdleSession | ClientMetadata
            | DisableReuse => t == "anytls",
            PortRange | Multiplexing | HandshakeMode | TrafficPattern => t == "mieru",
            HostKey | HostKeyAlgorithms => t == "ssh",
            GostForward | GostMux => t == "gost-relay",
            TargetRematchName | TargetSubRule => t == "rematch",
            // _offersTransportKey
            Network => !self.choices_of(field).is_empty(),
            WsPath | WsHost | WsHeaders | WsMaxEarlyData | WsEarlyDataHeaderName
            | WsHttpUpgrade => self.uses_network("ws"),
            WsHttpUpgradeFastOpen => self.uses_network("ws") && self.is_on(WsHttpUpgrade),
            HttpMethod | HttpPath | HttpHost | HttpHeaders => self.uses_network("http"),
            H2Host | H2Path => self.uses_network("h2"),
            GrpcServiceName | GrpcUserAgent | GrpcPingInterval | GrpcMaxConnections
            | GrpcMinStreams | GrpcMaxStreams => self.uses_network("grpc"),
            XhttpPath | XhttpHost | XhttpMode | XhttpHeaders | XhttpNoGrpcHeader
            | XhttpPaddingBytes | XhttpPaddingObfsMode | XhttpPaddingKey | XhttpPaddingHeader
            | XhttpPaddingPlacement | XhttpPaddingMethod | XhttpUplinkMethod
            | XhttpSessionPlacement | XhttpSessionKey | XhttpSessionTable | XhttpSessionLength
            | XhttpSeqPlacement | XhttpSeqKey | XhttpUplinkDataPlacement | XhttpUplinkDataKey
            | XhttpUplinkChunkSize | XhttpMaxPostBytes | XhttpMinPostsInterval | XhttpReuse => {
                self.uses_network("xhttp")
            }
            MasqueNetwork | MasqueUri => t == "masque",
            MkcpSeed | MkcpHeader => self.uses_network("mkcp"),
            MekyaUrl => self.uses_network("mekya"),
            Headers => t == "http" || t == "naive",
            // _offersTlsKey
            Tls => one_of(&["socks5", "http", "vmess", "vless", "gost-relay"]),
            Sni => one_of(&[
                "naive", "http", "trojan", "hysteria", "hysteria2", "tuic", "shadowquic",
                "gost-relay", "anytls", "masque", "trusttunnel",
            ]),
            Servername => t == "vmess" || t == "vless",
            Alpn => one_of(&[
                "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic", "shadowquic",
                "anytls", "trusttunnel",
            ]),
            SkipCertVerify => one_of(&[
                "naive", "socks5", "http", "vmess", "vless", "trojan", "hysteria", "hysteria2",
                "tuic", "gost-relay", "anytls", "masque", "trusttunnel",
            ]),
            Fingerprint | NameCertVerify => t == "naive" || one_of(CERT_PINNING_TYPES),
            Certificate | ClientPrivateKey => one_of(CERT_PINNING_TYPES),
            Ech => one_of(ECH_TYPES),
            EchConfig | EchQueryServerName => one_of(ECH_TYPES) && self.is_on(Ech),
            ShadowTlsPassword | ShadowTlsVersion | JlsUsername | JlsPassword => {
                one_of(TLS_COVER_TYPES)
            }
            ClientFingerprint => one_of(&[
                "ss", "vmess", "vless", "snell", "trojan", "gost-relay", "anytls", "trusttunnel",
            ]),
            RealityPublicKey | RealityShortId | RealityMlkem => one_of(&["vmess", "vless", "trojan"]),
            // _offersObfuscationKey
            Plugin => t == "ss",
            UdpOverTcp => t == "ss" || t == "naive",
            UdpOverTcpVersion => (t == "ss" || t == "naive") && self.is_on(UdpOverTcp),
            TrojanSs => t == "trojan",
            TrojanSsMethod | TrojanSsPassword => t == "trojan" && self.is_on(TrojanSs),
            PluginMode | PluginHost | PluginPath | PluginUsername | PluginPassword
            | PluginVersion | PluginVersionHint | PluginRestlsScript | PluginKey | PluginCrypt
            | PluginTls | PluginMux | PluginSkipCertVerify | PluginFingerprint
            | PluginCertificate | PluginPrivateKey | PluginNameCertVerify | PluginAlpn
            | PluginHeaders | PluginHttpUpgrade | PluginEch => self.reads_plugin_option(field),
            PluginHttpUpgradeFastOpen => {
                self.reads_plugin_option(field) && self.is_on(PluginHttpUpgrade)
            }
            PluginEchConfig | PluginEchQueryServerName => {
                self.reads_plugin_option(field) && self.is_on(PluginEch)
            }
            ProtocolParam | ObfsParam => t == "ssr",
            ObfsMode | ObfsHost | Version => t == "snell",
            ObfsOptsUsername => self.uses_obfs(&["jls"]),
            ObfsOptsPassword | ObfsOptsAlpn => self.uses_obfs(&["shadow-tls", "jls"]),
            ObfsOptsVersion | ObfsOptsFingerprint | ObfsOptsCertificate | ObfsOptsPrivateKey
            | ObfsOptsNameCertVerify | ObfsOptsSkipCertVerify => self.uses_obfs(&["shadow-tls"]),
            // _offersQuicKey
            Quic | StreamReceiveWindow | InsecureConcurrency => t == "naive",
            QuicCongestionControl | QuicSessionReceiveWindow => t == "naive" && self.is_on(Quic),
            Ports | HopInterval => t == "hysteria" || t == "hysteria2",
            CongestionController => one_of(&["tuic", "shadowquic", "masque", "trusttunnel"]),
            UdpRelayMode => t == "tuic",
            Cwnd | BbrProfile => one_of(&["hysteria2", "tuic", "shadowquic", "masque"]),
            UdpOverStream | MaxOpenStreams | MaxDatagramFrameSize => {
                t == "tuic" || t == "shadowquic"
            }
            UdpOverStreamVersion => t == "tuic" && self.is_on(UdpOverStream),
            FastOpen => t == "tuic" || t == "hysteria",
            RecvWindowConn | RecvWindow | DisableMtuDiscovery => {
                one_of(&["hysteria", "tuic", "shadowquic"])
            }
            HandshakeTimeout => one_of(&["hysteria2", "masque", "openvpn"]),
            KeepAliveInterval | QuicVersions => t == "shadowquic",
            InitialStreamWindow | MaxStreamWindow | InitialConnectionWindow
            | MaxConnectionWindow | UdpMtu | Realm => t == "hysteria2",
            RealmServerUrl | RealmToken | RealmId | RealmStunServers | RealmSni | RealmAlpn
            | RealmSkipCertVerify | RealmFingerprint | RealmCertificate | RealmPrivateKey
            | RealmNameCertVerify => t == "hysteria2" && self.is_on(Realm),
            // _offersConnectionKey
            Ip | Ipv6 => t == "wireguard" || t == "masque",
            Dns | RemoteDnsResolve | Mtu | IpStackCongestion => {
                one_of(&["wireguard", "masque", "openvpn"])
            }
            PersistentKeepalive | RefreshServerIpInterval | AmneziaWg => t == "wireguard",
            Smux => one_of(SMUX_TYPES),
            SmuxProtocol | SmuxMaxConnections | SmuxMinStreams | SmuxMaxStreams | SmuxPadding
            | SmuxOnlyTcp | SmuxStatistic | SmuxBrutal => self.uses_smux(),
            SmuxBrutalUp | SmuxBrutalDown => self.uses_smux() && self.is_on(SmuxBrutal),
            Tfo | Mptcp => !one_of(&[
                "dns", "reject", "rematch", "hysteria", "hysteria2", "tuic", "wireguard",
                "shadowquic", "masque", "zerotier", "easytier",
            ]),
            InterfaceName | RoutingMark | IpVersion => !one_of(&["dns", "reject", "rematch"]),
            Username | Password | Uuid | Psk | Key | PrivateKey | PublicKey | Ca | AuthStr
            | AlterId | Transport => false,
        }
    }
    fn reads_plugin_option(&self, field: ProxyField) -> bool {
        self.kind() == "ss" && self.plugin_reads(field.path()[1])
    }
    fn plugin_reads(&self, key: &str) -> bool {
        let plugin = self.value_of(ProxyField::Plugin);
        let in_set = |set: &[&str]| set.contains(&key);
        match plugin.as_ref().and_then(Value::as_str) {
            Some("obfs") => key == "mode" || key == "host",
            Some("v2ray-plugin") => {
                key.starts_with("v2ray-http-upgrade") || in_set(WEBSOCKET_PLUGIN_KEYS)
            }
            Some("gost-plugin") => {
                in_set(WEBSOCKET_PLUGIN_KEYS)
                    && (key != "ech-opts" || self.is_on(ProxyField::PluginTls))
            }
            Some("kcptun") => in_set(&["mode", "key", "crypt"]),
            Some("shadow-tls") => in_set(&[
                "host",
                "password",
                "version",
                "skip-cert-verify",
                "fingerprint",
                "certificate",
                "private-key",
                "name-cert-verify",
                "alpn",
            ]),
            Some("restls") => in_set(&[
                "host",
                "password",
                "version-hint",
                "restls-script",
                "skip-cert-verify",
            ]),
            Some("jls") => in_set(&["host", "username", "password", "alpn"]),
            _ => false,
        }
    }
    fn uses_obfs(&self, modes: &[&str]) -> bool {
        self.kind() == "snell"
            && self
                .value_of(ProxyField::ObfsMode)
                .as_ref()
                .and_then(Value::as_str)
                .is_some_and(|m| modes.contains(&m))
    }
    fn uses_smux(&self) -> bool {
        SMUX_TYPES.contains(&self.kind().as_str()) && self.is_on(ProxyField::Smux)
    }
    fn uses_network(&self, network: &str) -> bool {
        self.str_is(ProxyField::Network, network)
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
                "openvpn" => OPENVPN_CIPHERS,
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
            QuicCongestionControl => &["cubic", "bbr", "reno"],
            ClientFingerprint => CLIENT_FINGERPRINTS,
            Plugin => &["obfs", "v2ray-plugin", "gost-plugin", "shadow-tls", "restls", "jls", "kcptun"],
            PluginMode => match self.value_of(Plugin).as_ref().and_then(Value::as_str) {
                Some("obfs") => &["http", "tls"],
                Some("v2ray-plugin" | "gost-plugin") => &["websocket"],
                Some("kcptun") => &["fast", "fast2", "fast3", "normal", "manual"],
                _ => &[],
            },
            PluginVersionHint => &["tls13", "tls12"],
            PluginCrypt => PLUGIN_CRYPTS,
            MkcpHeader => &["none", "srtp", "utp", "wechat-video", "dtls", "wireguard"],
            ObfsMode => &["http", "tls", "shadow-tls", "restls", "jls"],
            CongestionController => &["cubic", "new_reno", "bbr", "bbr_meta_v1", "bbr_meta_v2"],
            UdpRelayMode => &["native", "quic"],
            PacketEncoding => &["xudp", "packetaddr"],
            XhttpMode => &["auto", "stream-one", "stream-up", "packet-up"],
            MasqueNetwork => &["h2", "h3-l4proxy"],
            TrojanSsMethod => &["aes-128-gcm", "aes-256-gcm", "chacha20-ietf-poly1305"],
            SnellMode => &["default", "unshaped", "unsafe-raw"],
            BbrProfile => &["standard", "conservative", "aggressive"],
            Multiplexing => MULTIPLEXING_LEVELS,
            HandshakeMode => HANDSHAKE_MODES,
            IpStackCongestion => &["cubic", "reno", "bbr"],
            OpenVpnProto => &["udp", "tcp"],
            OpenVpnAuth => OPENVPN_AUTHS,
            KeyDirection => &["0", "1"],
            CompLzo => &["no", "yes", "adaptive"],
            DataCiphersFallback => OPENVPN_CIPHERS,
            SmuxProtocol => &["h2mux", "smux", "yamux"],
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
        if field == ProxyField::Plugin {
            next.with_plugin_mode()
        } else {
            next
        }
    }
    /// The core refuses obfs, v2ray-plugin and gost-plugin without a known mode.
    fn with_plugin_mode(self) -> Self {
        let modes = self.choices_of(ProxyField::PluginMode);
        let mode = self.value_of(ProxyField::PluginMode);
        if modes.is_empty() || mode.as_ref().and_then(Value::as_str).is_some_and(|m| modes.contains(&m)) {
            return self;
        }
        self.with_field(ProxyField::PluginMode, Some(modes[0].into()))
    }
    /// Keeps the values the new type reads alike and fills the ones nearly
    /// every server of it takes.
    pub fn with_type(&self, kind: &str) -> Self {
        if kind == self.kind() {
            return self.clone();
        }
        let mut next = self.with_value_at(&["type"], Some(kind.into()));
        let readers = [self.readers(), next.readers()];
        for field in ProxyField::VALUES.iter().copied() {
            let Some(value) = next.value_of(field) else {
                continue;
            };
            if !judges_key(field, &readers) {
                continue;
            }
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
    fn readers(&self) -> Vec<ProxyField> {
        let mut all = self.fields().to_vec();
        all.extend(self.options());
        all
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
                    || (*kind == "zerotier" && *key == "network")
                    || *kind == "easytier";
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
    fn a_node_keeps_the_keys_the_form_has_no_row_for() {
        let node = proxy("{type: wireguard, allowed-ips: [0.0.0.0/0], reduce-rtt: true}");
        let definition = node.with_type("tuic").with_type("wireguard").definition;
        assert_eq!(definition["allowed-ips"], map("[0.0.0.0/0]"));
        assert_eq!(definition["reduce-rtt"], Value::Bool(true));
    }

    #[test]
    fn choosing_a_plugin_fills_a_mode_that_plugin_takes() {
        let pick = |p: &CustomProxy, plugin: &str| p.with_field(Plugin, Some(plugin.into()));
        let mode_of = |p: &CustomProxy| p.value_of(PluginMode);
        assert_eq!(PluginMode.kind(), ProxyFieldKind::Choice);
        let obfs = pick(&proxy("{type: ss}"), "obfs");
        assert_eq!(mode_of(&obfs), Some("http".into()));
        let over_tls = obfs.with_field(PluginMode, Some("tls".into()));
        assert_eq!(mode_of(&pick(&over_tls, "obfs")), Some("tls".into()));
        assert_eq!(mode_of(&pick(&over_tls, "v2ray-plugin")), Some("websocket".into()));
        assert_eq!(mode_of(&pick(&over_tls, "gost-plugin")), Some("websocket".into()));
        assert_eq!(mode_of(&pick(&over_tls, "shadow-tls")), None);
    }

    #[test]
    fn a_key_two_fields_share_is_judged_by_the_one_the_type_reads() {
        // ssh's `private-key` is a PEM key, wireguard's a WireGuard key.
        let ssh_key = proxy("{type: ssh, private-key: pem}");
        assert_eq!(ssh_key.with_type("wireguard").value_of(PrivateKey), None);
        let wg = proxy("{type: wireguard, private-key: k}");
        assert_eq!(wg.with_type("masque").value_of(PrivateKey), Some("k".into()));
        let ssh = proxy("{type: ssh, private-key: pem}");
        assert!(ssh.options().contains(&SshPrivateKey));
        assert!(!ssh.options().contains(&ClientPrivateKey));
        assert!(proxy("{type: naive}").options().contains(&Quic));
        assert!(!proxy("{type: naive}").options().contains(&QuicCongestionControl));
        assert!(proxy("{type: naive, quic: true}").options().contains(&QuicCongestionControl));
        assert!(OpenVpnCert.on_demand() && !Ca.on_demand());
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
        assert_eq!(p.account_keys(), vec![PrivateKey, PreSharedKey]);
        assert_eq!(p.address().as_deref(), Some("s:51820"));
        assert_eq!(proxy("{type: hysteria}").account_keys(), vec![AuthStr, HysteriaAuth]);
        assert_eq!(
            proxy("{type: openvpn}").account_keys(),
            vec![Username, Password, OpenVpnCert, OpenVpnKey]
        );
        assert_eq!(proxy("{type: direct, server: ''}").address(), None);
        assert_eq!(CustomProxy::owned_keys_of(HttpHeaders), vec!["Host"]);
        let h2 = proxy("{name: n, type: vmess, alpn: [h2, 1], h2-opts: {path: /p}}");
        assert_eq!(h2.name(), "n");
        assert_eq!(h2.strings_of(Alpn.path()), vec!["h2", "1"]);
        assert_eq!(h2.strings_of(H2Path.path()), vec!["/p"]);
        assert!(h2.strings_of(H2Host.path()).is_empty());
    }
}
