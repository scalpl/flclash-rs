//! Port of FlClash v0.9.6 `lib/views/profiles/custom/custom_proxy_edit.dart`
//! and `custom_proxy_fields.dart`, formerly be847366 `custom_proxies.dart`
//! `_EditCustomProxyView` (field labels, sections, shown / untouched option
//! tracking, add / remove option, type and choice changes) and
//! `providers/state/custom.dart:customProxyIssues`, as a UI-independent model.
//! The Slint form renders `rows()` and sends each edit back here; the YAML
//! code it returns is what the existing validated custom-save path stores.
//!
//! Adaptations: list and map values are edited inline (one item per line,
//! `Key: value` for maps) instead of upstream's pushed sub-pages; a picker is
//! a native drop-down instead of a selection sheet. An option added without
//! a value is not kept across saves, since the profile YAML can only hold
//! what the core reads (upstream keeps `emptyOptions` in its database).
use crate::proxy_schema::{scalar_text, CustomProxy, ProxyField, ProxyFieldKind, CUSTOM_PROXY_TYPES};
use anyhow::{bail, Context, Result};
use serde_yaml::Value;
use std::collections::HashSet;

/// ProxyFieldExt.label (custom_proxy_fields.dart) with the zh_CN strings
/// upstream ships: protocol terms, then connection labels, then the rest.
pub fn label(field: ProxyField) -> String {
    use ProxyField::*;
    let term = match field {
        Uuid => "UUID",
        AlterId => "Alter ID",
        Flow => "Flow",
        WsPath => "WebSocket Path",
        WsHost => "WebSocket Host",
        WsMaxEarlyData => "Max Early Data",
        WsEarlyDataHeaderName => "Early Data Header",
        WsHttpUpgrade | PluginHttpUpgrade => "HTTPUpgrade",
        WsHttpUpgradeFastOpen | PluginHttpUpgradeFastOpen => "HTTPUpgrade Fast Open",
        HttpMethod => "HTTP Method",
        HttpPath => "HTTP Path",
        HttpHost => "HTTP Host",
        H2Host => "HTTP/2 Host",
        H2Path => "HTTP/2 Path",
        GrpcServiceName => "gRPC Service Name",
        XhttpPath => "XHTTP Path",
        XhttpHost => "XHTTP Host",
        MkcpSeed => "mKCP Seed",
        MkcpHeader => "mKCP Header",
        MekyaUrl => "Mekya URL",
        Tls | PluginTls => "TLS",
        Sni | Servername => "SNI",
        Alpn | PluginAlpn | ObfsOptsAlpn => "ALPN",
        RealityPublicKey => "Reality Public Key",
        RealityShortId => "Reality Short ID",
        PluginVersionHint => "TLS Version",
        PluginRestlsScript => "Restls Script",
        PluginMux | GostMux => "Mux",
        UdpOverTcp => "UDP over TCP",
        Ip => "IPv4",
        Ipv6 => "IPv6",
        Dns => "DNS",
        Mtu => "MTU",
        Tfo => "TCP Fast Open",
        Mptcp => "MPTCP",
        HysteriaAuth => "Auth (Base64)",
        OpenVpnAuth => "HMAC Auth",
        Xudp => "XUDP",
        PacketAddr => "PacketAddr",
        GlobalPadding => "Global Padding",
        AuthenticatedLength => "Authenticated Length",
        XhttpMode => "XHTTP Mode",
        XhttpNoGrpcHeader => "XHTTP No gRPC Header",
        XhttpPaddingBytes => "X-Padding Bytes",
        XhttpPaddingObfsMode => "X-Padding Obfs Mode",
        XhttpPaddingKey => "X-Padding Key",
        XhttpPaddingHeader => "X-Padding Header",
        XhttpPaddingPlacement => "X-Padding Placement",
        XhttpPaddingMethod => "X-Padding Method",
        XhttpUplinkMethod => "Uplink HTTP Method",
        XhttpSessionPlacement => "Session Placement",
        XhttpSessionKey => "Session Key",
        XhttpSessionTable => "Session Table",
        XhttpSessionLength => "Session Length",
        XhttpSeqPlacement => "Seq Placement",
        XhttpSeqKey => "Seq Key",
        XhttpUplinkDataPlacement => "Uplink Data Placement",
        XhttpUplinkDataKey => "Uplink Data Key",
        XhttpUplinkChunkSize => "Uplink Chunk Size",
        XhttpReuse => "XHTTP Reuse Settings",
        MasqueUri => "URI",
        RealityMlkem => "Reality X25519MLKEM768",
        Ech | PluginEch => "ECH",
        EchConfig | PluginEchConfig => "ECH Config",
        EchQueryServerName | PluginEchQueryServerName => "ECH Query Server Name",
        TrojanSs => "Shadowsocks AEAD",
        Cwnd => "CWND",
        BbrProfile => "BBR Profile",
        UdpOverStream => "UDP over Stream",
        FastOpen => "Fast Open",
        UdpMtu => "UDP MTU",
        Realm => "Realm",
        RealmServerUrl => "Realm Server URL",
        RealmId => "Realm ID",
        RealmStunServers => "Realm STUN Servers",
        RealmSni => "Realm SNI",
        RealmAlpn => "Realm ALPN",
        AmneziaWg => "AmneziaWG",
        CompLzo => "Comp-LZO",
        Smux => "smux",
        SmuxBrutal => "Brutal",
        Quic => "QUIC",
        TlsAuth => "TLS Auth",
        TlsCrypt => "TLS Crypt",
        TlsCryptV2 => "TLS Crypt v2",
        _ => "",
    };
    if !term.is_empty() {
        return term.into();
    }
    let text: &str = match field {
        XhttpMaxPostBytes => "单次 POST 最大字节数",
        XhttpMinPostsInterval => "POST 最小间隔（毫秒）",
        UpSpeed => return "上行带宽 (Mbps)".into(),
        DownSpeed => return "下行带宽 (Mbps)".into(),
        GrpcUserAgent => "gRPC: 用户代理",
        GrpcPingInterval => "gRPC: Ping 间隔（秒）",
        GrpcMaxConnections => "gRPC: 最大连接数",
        GrpcMinStreams => "gRPC: 最少流数",
        GrpcMaxStreams => "gRPC: 最大流数",
        SmuxMaxConnections => "smux: 最大连接数",
        SmuxMinStreams => "smux: 最少流数",
        SmuxMaxStreams => "smux: 最大流数",
        ObfsMinPacketSize => "混淆: 最小数据包大小",
        ObfsMaxPacketSize => "混淆: 最大数据包大小",
        QuicVersions => "QUIC 版本",
        MaxOpenStreams => "最大并发流数",
        MaxDatagramFrameSize => "数据报帧大小上限",
        RecvWindowConn | StreamReceiveWindow => "流接收窗口",
        QuicSessionReceiveWindow => "QUIC: 连接接收窗口",
        InsecureConcurrency => "不安全并发数",
        RecvWindow => "连接接收窗口",
        InitialStreamWindow => "流初始接收窗口",
        MaxStreamWindow => "流最大接收窗口",
        InitialConnectionWindow => "连接初始接收窗口",
        MaxConnectionWindow => "连接最大接收窗口",
        DisableMtuDiscovery => "禁用 MTU 探测",
        IdleSessionCheckInterval => "空闲会话检查间隔（秒）",
        IdleSessionTimeout => "空闲会话超时（秒）",
        MinIdleSession => "最少空闲会话数",
        Ping => "Ping 间隔（秒）",
        PingRestart => "Ping 超时重启（秒）",
        TranWindow => "密钥过渡时间（秒）",
        HeartbeatInterval => "心跳间隔（毫秒）",
        RequestTimeout => "请求超时（毫秒）",
        HandshakeTimeout => "握手超时（秒）",
        KeepAliveInterval => "保活间隔（毫秒）",
        MaxUdpRelayPacketSize => "UDP 中继数据包上限",
        PersistentKeepalive => "持久保活（秒）",
        RefreshServerIpInterval => "服务器 IP 刷新间隔（秒）",
        Username => "用户名",
        Password | AuthStr => "密码",
        Psk | PreSharedKey => "预共享密钥",
        Key | PluginKey => "密钥",
        PrivateKey | SshPrivateKey => "私钥",
        Ca => "CA 证书",
        PublicKey => "公钥",
        PrivateKeyPassphrase => "私钥密码",
        Cipher => "加密方式",
        Protocol | OpenVpnProto => "协议",
        Obfs => "混淆",
        Transport => "传输协议",
        Network | MasqueNetwork => "网络",
        Up => "上行带宽",
        Down => "下行带宽",
        WsHeaders => "WebSocket 请求头",
        HttpHeaders => "HTTP 请求头",
        XhttpHeaders => "XHTTP 请求头",
        Headers | PluginHeaders => "请求头",
        SkipCertVerify | PluginSkipCertVerify | ObfsOptsSkipCertVerify => "跳过证书验证",
        ClientFingerprint => "客户端指纹",
        Plugin => "插件",
        PluginMode => "插件模式",
        PluginHost => "插件主机",
        PluginPath => "插件路径",
        PluginUsername => "插件用户名",
        PluginPassword => "插件密码",
        PluginVersion | Version => "协议版本",
        PluginCrypt => "插件加密方式",
        ProtocolParam => "协议参数",
        ObfsParam => "混淆参数",
        ObfsPassword | ObfsSecret | ObfsOptsPassword => "混淆密码",
        ObfsMode => "混淆模式",
        ObfsHost => "混淆主机",
        Ports => "端口跳跃",
        HopInterval => "跳跃间隔",
        CongestionController => "拥塞控制",
        QuicCongestionControl => "QUIC: 拥塞控制",
        UdpRelayMode => "UDP 中继模式",
        RemoteDnsResolve => "远程 DNS 解析",
        InterfaceName => "网卡名称",
        RoutingMark => "路由标记",
        IpVersion => "IP 版本",
        Token => "令牌",
        Encryption => "加密",
        PacketEncoding => "数据包编码",
        DisableSni => "禁用 SNI",
        Fingerprint | PluginFingerprint | ObfsOptsFingerprint => "证书指纹",
        NameCertVerify | PluginNameCertVerify | ObfsOptsNameCertVerify => "证书校验名称",
        ShadowTlsPassword => "ShadowTLS: 密码",
        ShadowTlsVersion => "ShadowTLS: 协议版本",
        JlsUsername => "JLS: 用户名",
        JlsPassword => "JLS: 密码",
        UdpOverTcpVersion => "UDP over TCP: 协议版本",
        TrojanSsMethod => "Shadowsocks: 加密方式",
        TrojanSsPassword => "Shadowsocks: 密码",
        ObfsOptsUsername => "混淆: 用户名",
        ObfsOptsVersion => "混淆: 协议版本",
        SnellMode => "模式",
        UdpOverStreamVersion => "UDP over Stream: 协议版本",
        ServerIp => "服务器 IP",
        RealmToken => "Realm: 令牌",
        RealmSkipCertVerify => "Realm: 跳过证书验证",
        RealmFingerprint => "Realm: 证书指纹",
        OpenVpnCert | Certificate | PluginCertificate | ObfsOptsCertificate => "客户端证书",
        OpenVpnKey | ClientPrivateKey | PluginPrivateKey | ObfsOptsPrivateKey => "客户端私钥",
        RealmCertificate => "Realm: 客户端证书",
        RealmPrivateKey => "Realm: 客户端私钥",
        RealmNameCertVerify => "Realm: 证书校验名称",
        PortRange => "端口范围",
        Multiplexing => "多路复用",
        HostKey => "主机密钥",
        HostKeyAlgorithms => "主机密钥算法",
        IpStackCongestion => "IP Stack: 拥塞控制",
        SmuxProtocol => "smux: 协议",
        SmuxBrutalUp => "Brutal: 上行带宽",
        SmuxBrutalDown => "Brutal: 下行带宽",
        Userkey => "用户密钥",
        Reuse => "连接复用",
        DisableReuse => "禁用连接复用",
        ClientMetadata => "客户端元数据",
        HandshakeMode => "握手模式",
        TrafficPattern => "流量模式",
        GostForward => "转发",
        TargetRematchName => "重匹配名称",
        TargetSubRule => "子规则",
        KeyDirection => "密钥方向",
        DataCiphers => "数据加密算法",
        DataCiphersFallback => "备用数据加密算法",
        PeerInfo => "对端信息",
        ObfsProtocol => "混淆: 协议",
        SmuxPadding => "smux: 填充",
        SmuxOnlyTcp => "smux: 仅 TCP",
        SmuxStatistic => "smux: 统计",
        _ => unreachable!("{field:?} has no label"),
    };
    text.into()
}

fn is_credential(field: ProxyField) -> bool {
    use ProxyField::*;
    matches!(
        field,
        Username | Password | Uuid | Psk | Key | PrivateKey | SshPrivateKey | PublicKey
            | PrivateKeyPassphrase | PreSharedKey | AuthStr | Token | HysteriaAuth | Userkey
            | OpenVpnCert | OpenVpnKey | TlsAuth | TlsCrypt | TlsCryptV2
    )
}

/// `_OptionSection`, in upstream's order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Authentication,
    Transport,
    Tls,
    Other,
    Connection,
}
const SECTIONS: [Section; 5] = [
    Section::Authentication,
    Section::Transport,
    Section::Tls,
    Section::Other,
    Section::Connection,
];
impl Section {
    fn label(self) -> &'static str {
        match self {
            Section::Authentication => "认证",
            Section::Transport => "传输协议",
            Section::Tls => "TLS",
            Section::Other => "其他",
            Section::Connection => "连接",
        }
    }
}
fn section(field: ProxyField) -> Section {
    use ProxyField::*;
    if is_credential(field) {
        return Section::Authentication;
    }
    match field.path()[0] {
        "grpc-opts" | "xhttp-opts" => return Section::Transport,
        "ech-opts" | "shadow-tls-opts" | "jls-opts" => return Section::Tls,
        "smux" => return Section::Connection,
        _ => {}
    }
    match field {
        Network | Flow | WsPath | WsHost | WsHeaders | WsMaxEarlyData | WsEarlyDataHeaderName
        | WsHttpUpgrade | WsHttpUpgradeFastOpen | HttpMethod | HttpPath | HttpHost
        | HttpHeaders | H2Host | H2Path | MasqueNetwork | MasqueUri | MkcpSeed | MkcpHeader
        | MekyaUrl => Section::Transport,
        Tls | Sni | Servername | Alpn | SkipCertVerify | DisableSni | Fingerprint
        | Certificate | ClientPrivateKey | NameCertVerify | ClientFingerprint
        | RealityPublicKey | RealityShortId | RealityMlkem => Section::Tls,
        Tfo | Mptcp | InterfaceName | RoutingMark | IpVersion => Section::Connection,
        _ => Section::Other,
    }
}
fn hint_text(field: ProxyField) -> Option<&'static str> {
    match field {
        ProxyField::Up | ProxyField::Down => Some("100 Mbps"),
        ProxyField::Ports => Some("443,8000-9000"),
        ProxyField::HttpMethod => Some("GET"),
        _ => None,
    }
}

/// One rendered row. `kind`: header, text, number, secret, toggle, choice,
/// list, map, add.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub kind: String,
    pub key: String,
    pub title: String,
    pub value: String,
    pub hint: String,
    pub choices: Vec<String>,
    /// For `add`: the field key of each choice.
    pub keys: Vec<String>,
    /// The section and the subtitle of each choice; an `add` choice names its
    /// section as "section · label" instead.
    pub heads: Vec<String>,
    pub notes: Vec<String>,
    pub removable: bool,
    pub invalid: bool,
    /// The list this row drags within ("" for none), its place and length.
    pub sort: (&'static str, usize, usize),
}

impl From<Row> for crate::ProxyFormRow {
    fn from(r: Row) -> Self {
        let strings = |v: Vec<String>| crate::model(v.into_iter().map(slint::SharedString::from).collect());
        Self {
            kind: r.kind.into(),
            key: r.key.into(),
            title: r.title.into(),
            value: r.value.into(),
            hint: r.hint.into(),
            choices: strings(r.choices),
            keys: strings(r.keys),
            heads: strings(r.heads),
            notes: strings(r.notes),
            removable: r.removable,
            invalid: r.invalid,
            sort_list: r.sort.0.into(),
            sort_index: r.sort.1 as i32,
            sort_count: r.sort.2 as i32,
            ..Default::default()
        }
    }
}

pub struct ProxyForm {
    pub proxy: CustomProxy,
    /// `_shown`: options with a row.
    shown: Vec<ProxyField>,
    /// `_untouched`: shown options never given a value.
    untouched: HashSet<ProxyField>,
    /// Other shared proxies' names and every custom profile's group names.
    taken: HashSet<String>,
    new: bool,
}

fn field_by_key(key: &str) -> Option<ProxyField> {
    ProxyField::by_key(key)
}
fn text_of(value: &Option<Value>) -> String {
    match value {
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|v| scalar_text(v).unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n"),
        Some(v) => scalar_text(v).unwrap_or_default(),
        None => String::new(),
    }
}

impl ProxyForm {
    pub fn open(code: &str, taken: HashSet<String>, new: bool) -> Result<Self> {
        let value: Value = serde_yaml::from_str(code).context("节点代码不是 YAML")?;
        if !value.is_mapping() {
            bail!("节点代码需要 YAML 对象");
        }
        let proxy = CustomProxy::from_value(&value);
        let shown = proxy
            .options()
            .into_iter()
            .filter(|f| proxy.value_of(*f).is_some())
            .collect();
        Ok(Self { proxy, shown, untouched: HashSet::new(), taken, new })
    }
    pub fn code(&self) -> String {
        serde_yaml::to_string(&Value::Mapping(self.proxy.definition.clone())).unwrap_or_default()
    }

    fn required_hint(&self, key: &str) -> String {
        if self.proxy.required_keys().contains(&key) {
            "必填".into()
        } else {
            "可选".into()
        }
    }
    /// customProxyIssues without the core check (saving runs the real core).
    pub fn issues(&self) -> Vec<String> {
        let name = self.proxy.name();
        if name.is_empty() {
            // A new form holds this back until it is filled in.
            if self.new {
                return vec![];
            }
            return vec!["名称为空".into()];
        }
        if crate::configuration::RESERVED.contains(&name.as_str()) {
            return vec![format!("{name} 是内置策略名，不能在此使用")];
        }
        if self.taken.contains(&name) {
            return vec![format!("名称 {name} 已被其他代理或策略组使用")];
        }
        vec![]
    }

    fn field_row(&self, field: ProxyField, removable: bool) -> Row {
        let key = field.key();
        let value = self.proxy.value_of(field);
        let hint = hint_text(field).map(str::to_owned).unwrap_or_else(|| self.required_hint(&key));
        let mut row = Row {
            key: key.clone(),
            title: label(field),
            hint,
            removable,
            ..Default::default()
        };
        match field.kind() {
            ProxyFieldKind::Text => {
                row.kind = "text".into();
                row.value = text_of(&value);
            }
            ProxyFieldKind::Number => {
                row.kind = "number".into();
                row.value = text_of(&value);
            }
            ProxyFieldKind::Secret => {
                row.kind = "secret".into();
                row.value = text_of(&value);
            }
            ProxyFieldKind::Toggle => {
                row.kind = "toggle".into();
                row.value = (value == Some(Value::Bool(true))).to_string();
            }
            ProxyFieldKind::Choice => {
                row.kind = "choice".into();
                row.value = text_of(&value);
                // _handleSelectChoice: what the running core can run.
                row.choices = crate::core_capabilities::current()
                    .supported_choices(field, self.proxy.choices_of(field))
                    .into_iter()
                    .map(String::from)
                    .collect();
            }
            ProxyFieldKind::List => {
                row.kind = "list".into();
                row.value = self.proxy.strings_of(field.path()).join("\n");
            }
            ProxyFieldKind::Certificate | ProxyFieldKind::PrivateKey => {
                row.kind = "pem".into();
                row.value = text_of(&value);
            }
            ProxyFieldKind::Map => {
                row.kind = "map".into();
                row.value = self
                    .proxy
                    .string_map_of(field)
                    .into_iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        row
    }
    fn base(&self, kind: &str, key: &str, title: &str, hint: String) -> Row {
        let value = self.proxy.definition.get(key).and_then(scalar_text).unwrap_or_default();
        Row { kind: kind.into(), key: key.into(), title: title.into(), value, hint, ..Default::default() }
    }
    fn header(title: &str) -> Row {
        Row { kind: "header".into(), title: title.into(), ..Default::default() }
    }

    /// The `build` of `_EditCustomProxyView`, flattened into rows.
    pub fn rows(&self) -> Vec<Row> {
        let kind = self.proxy.kind();
        let easytier = kind == "easytier";
        let fields = self.proxy.fields();
        let mut rows = vec![Self::header("基础信息")];
        let mut name = self.base("text", "name", "名称", "名称".into());
        name.invalid = !self.issues().is_empty();
        rows.push(name);
        rows.push(Row {
            kind: "choice".into(),
            key: "type".into(),
            title: "代理类型".into(),
            value: kind.clone(),
            // _handleSelectType: the types the running core supports.
            choices: {
                let core = crate::core_capabilities::current();
                CUSTOM_PROXY_TYPES.iter().filter(|t| core.supports_proxy_type(t)).map(|s| s.to_string()).collect()
            },
            ..Default::default()
        });
        if !easytier {
            rows.push(self.base("text", "server", "服务器", self.required_hint("server")));
            rows.push(self.base("number", "port", "端口", self.required_hint("port")));
        }
        for field in fields.iter().copied().filter(|f| !is_credential(*f)) {
            rows.push(self.field_row(field, false));
        }
        let mut udp = self.base("toggle", "udp", "UDP", String::new());
        udp.value = (self.proxy.definition.get("udp") == Some(&Value::Bool(true))).to_string();
        rows.push(udp);
        if easytier {
            rows.push(Self::header("网络"));
            // 2d8b3b01: the name, and the peers unless it listens, are
            // what the core reads.
            rows.push(self.base("text", "network-name", "网络名称", self.required_hint("network-name")));
            rows.push(self.base("secret", "network-secret", "网络密码", "可选".into()));
            let mut peers = self.base("list", "peers", "初始节点", self.required_hint("peers"));
            peers.value = self.proxy.strings_of(&["peers"]).join("\n");
            rows.push(peers);
            rows.push(self.base("text", "ipv4", "虚拟 IPv4", "DHCP".into()));
            rows.push(self.base("text", "hostname", "主机名", "可选".into()));
            let mut exits = self.base("list", "exit-nodes", "出口节点", "可选".into());
            exits.value = self.proxy.strings_of(&["exit-nodes"]).join("\n");
            rows.push(exits);
        }
        let credentials: Vec<_> = fields.iter().copied().filter(|f| is_credential(*f)).collect();
        if !credentials.is_empty() {
            rows.push(Self::header("认证"));
            for field in credentials {
                rows.push(self.field_row(field, false));
            }
        }
        rows.push(Self::header("选项"));
        let options = self.proxy.options();
        for field in options.iter().copied().filter(|f| self.shown.contains(f)) {
            rows.push(self.field_row(field, true));
        }
        // The first entry is the title; `keys[i]` belongs to `choices[i + 1]`.
        let mut add = Row {
            kind: "add".into(),
            key: "add".into(),
            title: "添加设置项".into(),
            choices: vec!["添加设置项".into()],
            ..Default::default()
        };
        for group in SECTIONS {
            for field in options.iter().copied().filter(|f| !self.shown.contains(f) && section(*f) == group) {
                add.choices.push(format!("{} · {}", group.label(), label(field)));
                add.keys.push(field.key());
            }
        }
        if !add.keys.is_empty() {
            rows.push(add);
        }
        // `action` section: an existing node can be deleted from its form.
        if !self.new {
            rows.push(Self::header("操作"));
            rows.push(Row { kind: "delete".into(), key: "delete".into(), title: "删除".into(), ..Default::default() });
        }
        rows
    }

    /// `_syncShown`: keep a row for every offered option that has a value,
    /// was shown, or was unlocked by the change that led here.
    fn sync_shown(&mut self, next: CustomProxy, unlocked: &[ProxyField]) {
        let shown: Vec<_> = next
            .options()
            .into_iter()
            .filter(|f| self.shown.contains(f) || unlocked.contains(f) || next.value_of(*f).is_some())
            .collect();
        for f in unlocked {
            if next.value_of(*f).is_none() {
                self.untouched.insert(*f);
            }
        }
        self.proxy = next;
        self.shown = shown;
        self.untouched.retain(|f| self.proxy.value_of(*f).is_none());
    }
    /// `_updateOption`: a change may unlock options, which then get a row.
    fn update_option(&mut self, field: ProxyField, value: Option<Value>) {
        let offered = self.proxy.options();
        let next = self.proxy.with_field(field, value);
        let unlocked: Vec<_> = next
            .options()
            .into_iter()
            .filter(|o| !offered.contains(o) && !o.on_demand())
            .collect();
        self.sync_shown(next, &unlocked);
    }

    /// Applies one edit. Returns whether the set of rows changed, so a caller
    /// can keep text fields (and their cursors) when only values moved.
    pub fn edit(&mut self, action: &str, key: &str, value: &str) -> Result<bool> {
        let before: Vec<String> = self.rows().into_iter().map(|r| format!("{}:{}", r.kind, r.key)).collect();
        match action {
            "text" => self.set_text(key, value)?,
            "toggle" => {
                let on = value == "true";
                if let Some(field) = field_by_key(key) {
                    self.update_option(field, Some(Value::Bool(on)));
                } else {
                    self.proxy = self.proxy.with_value_at(&[key], Some(Value::Bool(on)));
                }
            }
            "choice" if key == "type" => {
                let next = self.proxy.with_type(value);
                self.sync_shown(next, &[]);
            }
            "choice" => {
                let field = field_by_key(key).context("未知字段")?;
                self.update_option(field, (!value.is_empty()).then(|| value.into()));
            }
            "list" => {
                let items: Vec<Value> = value
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(Value::from)
                    .collect();
                let value = (!items.is_empty()).then_some(Value::Sequence(items));
                match field_by_key(key) {
                    Some(field) => self.update_option(field, value),
                    None => self.proxy = self.proxy.with_value_at(&[key], value),
                }
            }
            "pem" => {
                // A single line can be a file path, which the core reads as written.
                let field = field_by_key(key).context("未知字段")?;
                let trimmed = value.trim();
                let value = if trimmed.contains('\n') { value } else { trimmed };
                self.proxy = self.proxy.with_field(field, (!value.is_empty()).then(|| value.into()));
                self.untouched.remove(&field);
            }
            "map" => {
                let field = field_by_key(key).context("未知字段")?;
                let entries: Vec<(String, String)> = value
                    .lines()
                    .filter_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        let k = k.trim();
                        (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
                    })
                    .collect();
                self.proxy = self.proxy.with_entries(field, &entries);
            }
            "add" => {
                // `_handleAddedOption`: a toggle starts on, a choice at its first value.
                let field = field_by_key(value).context("未知选项")?;
                let initial = match field.kind() {
                    ProxyFieldKind::Toggle => Some(Value::Bool(true)),
                    ProxyFieldKind::Choice => self.proxy.choices_of(field).first().map(|s| Value::from(*s)),
                    _ => None,
                };
                let value = self.proxy.value_of(field).or(initial);
                if !self.shown.contains(&field) {
                    self.shown.push(field);
                }
                if value.is_none() {
                    self.untouched.insert(field);
                }
                self.update_option(field, value);
            }
            "remove" => {
                let field = field_by_key(key).context("未知选项")?;
                self.shown.retain(|f| *f != field);
                self.update_option(field, None);
            }
            _ => bail!("未知表单操作"),
        }
        let after: Vec<String> = self.rows().into_iter().map(|r| format!("{}:{}", r.kind, r.key)).collect();
        Ok(before != after)
    }
    fn set_text(&mut self, key: &str, value: &str) -> Result<()> {
        if let Some(field) = field_by_key(key) {
            let parsed = match field.kind() {
                ProxyFieldKind::Number => digits(value),
                _ => (!value.is_empty()).then(|| Value::from(value)),
            };
            self.proxy = self.proxy.with_field(field, parsed);
            self.untouched.remove(&field);
            return Ok(());
        }
        let parsed = match key {
            "port" => digits(value),
            "name" | "server" | "network-name" | "network-secret" | "ipv4" | "hostname" => {
                (!value.is_empty()).then(|| Value::from(value))
            }
            _ => bail!("未知字段"),
        };
        self.proxy = self.proxy.with_value_at(&[key], parsed);
        Ok(())
    }
}
/// TextInputLimits.digitsOnly then int.tryParse.
fn digits(text: &str) -> Option<Value> {
    let kept: String = text.chars().filter(char::is_ascii_digit).collect();
    kept.parse::<i64>().ok().map(Value::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn form(code: &str) -> ProxyForm {
        ProxyForm::open(code, HashSet::from(["Taken".to_string()]), false).unwrap()
    }
    fn kinds(f: &ProxyForm) -> Vec<String> {
        f.rows().into_iter().map(|r| format!("{}:{}", r.kind, r.key)).collect()
    }
    fn y(s: &str) -> Value {
        serde_yaml::from_str(s).unwrap()
    }

    #[test]
    fn rows_follow_upstream_sections_and_field_order() {
        let f = form("{name: A, type: ss, server: s.invalid, port: 443, cipher: aes-128-gcm, password: p, udp-over-tcp: true}");
        assert_eq!(
            kinds(&f),
            [
                "header:", "text:name", "choice:type", "text:server", "number:port", "choice:cipher",
                "toggle:udp", "header:", "secret:password", "header:", "toggle:udp-over-tcp", "add:add",
                "header:", "delete:delete"
            ]
        );
        let rows = f.rows();
        assert_eq!(rows[5].choices[0], "aes-128-gcm");
        assert!(rows[10].removable);
        // Remaining options grouped by upstream section, TLS before Other.
        let add = rows.iter().find(|r| r.kind == "add").unwrap();
        assert_eq!(add.choices.len(), add.keys.len() + 1);
        let tls = add.choices.iter().position(|c| c.starts_with("TLS ·")).unwrap();
        let other = add.choices.iter().position(|c| c.starts_with("其他 ·")).unwrap();
        assert!(tls < other);
        assert!(!add.keys.contains(&"udp-over-tcp".to_string()));
    }

    #[test]
    fn type_change_and_option_edits_keep_what_upstream_keeps() {
        let mut f = form("{name: A, type: ss, cipher: aes-256-gcm, password: pw, udp-over-tcp: true}");
        assert!(f.edit("choice", "type", "vmess").unwrap());
        assert_eq!(Value::Mapping(f.proxy.definition.clone()), y("{name: A, type: vmess, cipher: auto, alterId: 0}"));
        // Choosing a network unlocks its options, which get rows at once.
        assert!(f.edit("add", "", "network").unwrap());
        assert_eq!(f.proxy.definition["network"], "tcp");
        assert!(f.edit("choice", "network", "ws").unwrap());
        assert!(kinds(&f).contains(&"text:ws-opts.path".to_string()));
        f.edit("text", "ws-opts.path", "/ray").unwrap();
        f.edit("add", "", "ws-opts.headers.Host").unwrap();
        f.edit("text", "ws-opts.headers.Host", "cdn.invalid").unwrap();
        // The headers row leaves Host to its own field and keeps it on edit.
        let headers = f.rows().into_iter().find(|r| r.key == "ws-opts.headers");
        assert!(headers.is_none_or(|r| !r.value.contains("Host")));
        f.edit("add", "", "ws-opts.headers").unwrap();
        f.edit("map", "ws-opts.headers", "User-Agent: x\nbroken line").unwrap();
        assert_eq!(
            f.proxy.definition["ws-opts"],
            y("{path: /ray, headers: {Host: cdn.invalid, User-Agent: x}}")
        );
        // Leaving ws drops what only ws offered.
        f.edit("choice", "network", "grpc").unwrap();
        assert!(f.proxy.definition.get("ws-opts").is_none());
        assert!(f.edit("remove", "network", "").unwrap());
        assert!(f.proxy.definition.get("network").is_none());
    }

    #[test]
    fn text_numbers_lists_and_toggles_write_core_values() {
        let mut f = form("{name: A, type: wireguard, private-key: k}");
        assert!(!f.edit("text", "port", "51a820").unwrap());
        assert_eq!(f.proxy.definition["port"], 51820);
        f.edit("text", "port", "").unwrap();
        assert!(f.proxy.definition.get("port").is_none());
        f.edit("add", "", "dns").unwrap();
        f.edit("list", "dns", "1.1.1.1\n\n 8.8.8.8 ").unwrap();
        assert_eq!(f.proxy.definition["dns"], y("['1.1.1.1', '8.8.8.8']"));
        f.edit("toggle", "udp", "true").unwrap();
        assert_eq!(f.proxy.definition["udp"], true);
        f.edit("add", "", "tfo").unwrap();
        assert_eq!(f.proxy.definition["tfo"], true);
        let code = f.code();
        assert_eq!(ProxyForm::open(&code, HashSet::new(), false).unwrap().proxy, f.proxy);
    }

    #[test]
    fn a_choice_shows_what_it_unlocks_but_leaves_the_extra_options_to_add() {
        let mut f = form("{name: V, type: vless, network: tcp}");
        f.edit("choice", "network", "grpc").unwrap();
        let k = kinds(&f);
        assert!(k.contains(&"text:grpc-opts.grpc-service-name".to_string()));
        assert!(!k.contains(&"text:grpc-opts.grpc-user-agent".to_string()));
        let add = f.rows().into_iter().find(|r| r.kind == "add").unwrap();
        assert!(add.keys.contains(&"grpc-opts.grpc-user-agent".to_string()));
        assert!(add.choices.contains(&"传输协议 · gRPC: 用户代理".to_string()));
    }

    #[test]
    fn a_certificate_keeps_its_lines_and_a_path_is_trimmed() {
        let mut f = form("{name: O, type: openvpn, server: s.invalid, port: 1194}");
        assert!(kinds(&f).contains(&"pem:ca".to_string()));
        f.edit("pem", "ca", "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n").unwrap();
        assert_eq!(f.proxy.definition["ca"], "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n");
        f.edit("pem", "ca", "  ./ca.pem \n").unwrap();
        assert_eq!(f.proxy.definition["ca"], "./ca.pem");
        f.edit("pem", "ca", "  ").unwrap();
        assert!(f.proxy.definition.get("ca").is_none());
        // ssh's PEM key and TLS's client key share `private-key`, so the
        // form names which one a row edits.
        let ssh = form("{name: S, type: ssh, private-key: pem}");
        assert!(kinds(&ssh).contains(&"pem:private-key#SshPrivateKey".to_string()));
    }

    #[test]
    fn issues_match_custom_proxy_issues() {
        assert_eq!(form("{name: '', type: direct}").issues(), ["名称为空"]);
        let new = ProxyForm::open("{type: direct}", HashSet::new(), true).unwrap();
        assert!(new.issues().is_empty());
        assert!(!new.rows().iter().any(|r| r.kind == "delete"), "a new node has nothing to delete");
        assert_eq!(form("{name: GLOBAL, type: direct}").issues(), ["GLOBAL 是内置策略名，不能在此使用"]);
        assert_eq!(form("{name: Taken, type: direct}").issues(), ["名称 Taken 已被其他代理或策略组使用"]);
        assert!(form("{name: Taken, type: direct}").rows()[1].invalid);
        assert!(ProxyForm::open("[1]", HashSet::new(), false).is_err());
    }

    #[test]
    fn easytier_has_its_network_section_instead_of_server_and_port() {
        let mut f = form("{name: E, type: easytier}");
        let k = kinds(&f);
        assert!(!k.contains(&"text:server".to_string()));
        assert!(k.contains(&"secret:network-secret".to_string()));
        f.edit("list", "peers", "tcp://a.invalid:11010").unwrap();
        assert_eq!(f.proxy.definition["peers"], y("['tcp://a.invalid:11010']"));
        f.edit("text", "network-name", "net").unwrap();
        assert_eq!(f.proxy.definition["network-name"], "net");
    }

    #[test]
    fn easytier_needs_a_network_name_and_peers_unless_it_listens() {
        let hint = |f: &ProxyForm, key: &str| f.rows().into_iter().find(|r| r.key == key).unwrap().hint;
        let f = form("{name: E, type: easytier}");
        assert_eq!((hint(&f, "network-name"), hint(&f, "peers")), ("必填".to_string(), "必填".to_string()));
        let f = form("{name: E, type: easytier, listeners: ['tcp://0.0.0.0:11010']}");
        assert_eq!((hint(&f, "network-name"), hint(&f, "peers")), ("必填".to_string(), "可选".to_string()));
    }
}
