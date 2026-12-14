//! Port of FlClash be847366 `lib/views/profiles/custom/custom_proxies.dart`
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

/// ProxyFieldExt.label with the zh_CN strings upstream ships.
pub fn label(field: ProxyField) -> String {
    use ProxyField::*;
    match field {
        Username => "用户名",
        Password | AuthStr => "密码",
        Uuid => "UUID",
        Psk | PreSharedKey => "预共享密钥",
        Key | PluginKey => "密钥",
        PrivateKey => "私钥",
        PublicKey => "公钥",
        PrivateKeyPassphrase => "私钥密码",
        Cipher => "加密方式",
        AlterId => "Alter ID",
        Protocol => "协议",
        Obfs => "混淆",
        Transport => "传输协议",
        Network => "网络",
        Up => "上行带宽",
        Down => "下行带宽",
        Flow => "Flow",
        WsPath => "WebSocket Path",
        WsHost => "WebSocket Host",
        WsHeaders => "WebSocket 请求头",
        WsMaxEarlyData => "Max Early Data",
        WsEarlyDataHeaderName => "Early Data Header",
        WsHttpUpgrade => "HTTPUpgrade",
        WsHttpUpgradeFastOpen => "HTTPUpgrade Fast Open",
        HttpMethod => "HTTP Method",
        HttpPath => "HTTP Path",
        HttpHost => "HTTP Host",
        HttpHeaders => "HTTP 请求头",
        H2Host => "HTTP/2 Host",
        H2Path => "HTTP/2 Path",
        GrpcServiceName => "gRPC Service Name",
        XhttpPath => "XHTTP Path",
        XhttpHost => "XHTTP Host",
        MkcpSeed => "mKCP Seed",
        MkcpHeader => "mKCP Header",
        MekyaUrl => "Mekya URL",
        Headers => "请求头",
        Tls | PluginTls => "TLS",
        Sni | Servername => "SNI",
        Alpn => "ALPN",
        SkipCertVerify | PluginSkipCertVerify => "跳过证书验证",
        ClientFingerprint => "客户端指纹",
        RealityPublicKey => "Reality Public Key",
        RealityShortId => "Reality Short ID",
        Plugin => "插件",
        PluginMode => "插件模式",
        PluginHost => "插件主机",
        PluginPath => "插件路径",
        PluginUsername => "插件用户名",
        PluginPassword => "插件密码",
        PluginVersion | Version => "协议版本",
        PluginVersionHint => "TLS Version",
        PluginRestlsScript => "Restls Script",
        PluginCrypt => "插件加密方式",
        PluginMux => "Mux",
        UdpOverTcp => "UDP over TCP",
        ProtocolParam => "协议参数",
        ObfsParam => "混淆参数",
        ObfsPassword | ObfsSecret => "混淆密码",
        ObfsMode => "混淆模式",
        ObfsHost => "混淆主机",
        Ports => "端口跳跃",
        HopInterval => "跳跃间隔",
        CongestionController => "拥塞控制",
        UdpRelayMode => "UDP 中继模式",
        ReduceRtt => "0-RTT",
        Ip => "IPv4",
        Ipv6 => "IPv6",
        AllowedIps => "允许的 IP",
        Dns => "DNS",
        RemoteDnsResolve => "远程 DNS 解析",
        Mtu => "MTU",
        Tfo => "TCP Fast Open",
        Mptcp => "MPTCP",
        InterfaceName => "网卡名称",
        RoutingMark => "路由标记",
        IpVersion => "IP 版本",
    }
    .into()
}

fn is_credential(field: ProxyField) -> bool {
    use ProxyField::*;
    matches!(
        field,
        Username | Password | Uuid | Psk | Key | PrivateKey | PublicKey | PrivateKeyPassphrase
            | PreSharedKey | AuthStr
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
    match field {
        Network | Flow | WsPath | WsHost | WsHeaders | WsMaxEarlyData | WsEarlyDataHeaderName
        | WsHttpUpgrade | WsHttpUpgradeFastOpen | HttpMethod | HttpPath | HttpHost
        | HttpHeaders | H2Host | H2Path | GrpcServiceName | XhttpPath | XhttpHost | MkcpSeed
        | MkcpHeader | MekyaUrl => Section::Transport,
        Tls | Sni | Servername | Alpn | SkipCertVerify | ClientFingerprint | RealityPublicKey
        | RealityShortId => Section::Tls,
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
    ProxyField::VALUES.iter().copied().find(|f| f.path().join(".") == key)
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
        let key = field.path().join(".");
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
                row.choices = self.proxy.choices_of(field).iter().map(|s| s.to_string()).collect();
            }
            ProxyFieldKind::List => {
                row.kind = "list".into();
                row.value = self.proxy.strings_of(field.path()).join("\n");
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
            choices: CUSTOM_PROXY_TYPES.iter().map(|s| s.to_string()).collect(),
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
            rows.push(self.base("text", "network-name", "网络名称", "网络名称".into()));
            rows.push(self.base("secret", "network-secret", "网络密码", "可选".into()));
            let mut peers = self.base("list", "peers", "初始节点", "可选".into());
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
                add.keys.push(field.path().join("."));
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
        let unlocked: Vec<_> = next.options().into_iter().filter(|o| !offered.contains(o)).collect();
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
        f.edit("add", "", "allowed-ips").unwrap();
        f.edit("list", "allowed-ips", "0.0.0.0/0\n\n ::/0 ").unwrap();
        assert_eq!(f.proxy.definition["allowed-ips"], y("['0.0.0.0/0', '::/0']"));
        f.edit("toggle", "udp", "true").unwrap();
        assert_eq!(f.proxy.definition["udp"], true);
        f.edit("add", "", "tfo").unwrap();
        assert_eq!(f.proxy.definition["tfo"], true);
        let code = f.code();
        assert_eq!(ProxyForm::open(&code, HashSet::new(), false).unwrap().proxy, f.proxy);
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
}
