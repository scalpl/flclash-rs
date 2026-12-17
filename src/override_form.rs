//! The settings pages of a custom profile, ported from FlClash be847366
//! `lib/views/config/override.dart` (OverrideView / OverrideSpec / the
//! Toggle / Number / Text / Options / List fields), with the specs of
//! `ntp.dart` (NtpOverrideKey, defaultNtp), `sniffer.dart`
//! (SnifferOverrideKey, defaultSniffer, _SniffField), `dns.dart`
//! (DnsOverrideKey, defaultDns, _PolicyField) and `tun.dart`
//! (TunOverrideKey, defaultProfileTun, the keys sing-tun reads on Windows). A page lists the keys
//! the profile sets; a key is added from its default and removed whole, and
//! the section holds exactly the keys listed (`overrideJson`).
//!
//! Adaptations: the profile's YAML section is the model (upstream keeps a
//! typed model plus the set of listed keys in its database); list fields are
//! one item per line.
use crate::proxy_form::Row;
use anyhow::{bail, Result};
use serde_yaml::{Mapping, Value};

#[derive(Clone, Copy)]
pub enum Field {
    Toggle(bool),
    Number { default: i64, min: i64, max: i64 },
    Text { default: &'static str, check: Check },
    Options { default: &'static str, choices: &'static [&'static str] },
    /// One item per line, starting from the model's default items.
    List(&'static [&'static str]),
    /// dns.dart _PolicyField: `domain: server` entries.
    Map,
    /// sniffer.dart _SniffField: `sniff.<PROTOCOL>` ports and its own
    /// override-destination (default / on / off).
    Sniff,
    /// A toggle written as one of two strings (general/overrides.dart
    /// geodataLoader: memconservative / standard).
    Flag { default: bool, on: &'static str, off: &'static str },
}

/// The validators upstream's text fields use.
#[derive(Clone, Copy, PartialEq)]
pub enum Check {
    None,
    /// validateHost.
    Host,
    /// validateListenAddress.
    Listen,
    /// validateCidr.
    Cidr,
    /// isUrl, not empty (general/overrides.dart _validateTestUrl).
    Url,
}

const UNBOUNDED: (i64, i64) = (i64::MIN, i64::MAX);

pub struct Key {
    pub path: &'static str,
    pub label: &'static str,
    pub section: &'static str,
    pub field: Field,
    pub description: &'static str,
}

pub struct Spec {
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static [Key],
    /// The keys this page offers, empty for all (DnsView's
    /// `normalProfileKeys`).
    pub only: &'static [&'static str],
    /// PatchOverrideTarget (app-wide): "覆写项"; a profile's page:
    /// "设置项".
    pub entry: &'static str,
}

impl Spec {
    /// A page of plain entries is headed the way its target names them
    /// (`entries`: 设置项 / 覆写项).
    pub fn heading<'a>(&self, section: &'a str) -> &'a str {
        if section == "设置项" { self.entry } else { section }
    }
    pub fn listed(&self) -> impl Iterator<Item = &'static Key> + '_ {
        let keys: &'static [Key] = self.keys;
        keys.iter().filter(move |k| self.only.is_empty() || self.only.contains(&k.path))
    }
}

const fn key(path: &'static str, label: &'static str, section: &'static str, field: Field, description: &'static str) -> Key {
    Key { path, label, section, field, description }
}

/// ntp.dart, defaults from `Ntp()`.
pub const NTP: Spec = Spec {
    id: "ntp",
    title: "NTP",
    keys: &[
        key("enable", "状态", "设置项", Field::Toggle(false), ""),
        key("server", "服务器", "设置项", Field::Text { default: "time.apple.com", check: Check::Host }, ""),
        key("port", "端口", "设置项", Field::Number { default: 123, min: 1, max: 65535 }, ""),
        key("interval", "同步间隔（分钟）", "设置项", Field::Number { default: 30, min: 1, max: UNBOUNDED.1 }, ""),
        key("dialer-proxy", "拨号代理", "设置项", Field::Text { default: "", check: Check::None }, ""),
        key("write-to-system", "写入系统", "设置项", Field::Toggle(false), "写入系统会同时设置系统时钟，Android 上不生效。"),
    ],
    only: &[],
    entry: "设置项",
};

/// sniffer.dart, defaults from `Sniffer()`.
pub const SNIFFER: Spec = Spec {
    id: "sniffer",
    title: "域名嗅探",
    keys: &[
        key("enable", "状态", "选项", Field::Toggle(false), ""),
        key("override-destination", "覆盖目标地址", "选项", Field::Toggle(true), ""),
        key("force-dns-mapping", "强制DNS映射", "选项", Field::Toggle(true), "强制 DNS 映射对通过 DNS 映射得到域名的连接也进行嗅探。"),
        key("parse-pure-ip", "解析纯IP", "选项", Field::Toggle(true), ""),
        key("force-domain", "强制嗅探域名", "选项", Field::List(&[]), "强制嗅探域名中的域名同样会被嗅探，其余已有域名的连接不嗅探。"),
        key("skip-domain", "跳过域名", "选项", Field::List(&[]), ""),
        key("skip-src-address", "跳过来源地址", "选项", Field::List(&[]), ""),
        key("skip-dst-address", "跳过目标地址", "选项", Field::List(&[]), ""),
        key("sniff.HTTP", "HTTP", "协议", Field::Sniff, ""),
        key("sniff.TLS", "TLS", "协议", Field::Sniff, ""),
        key("sniff.QUIC", "QUIC", "协议", Field::Sniff, ""),
    ],
    only: &[],
    entry: "设置项",
};

const fn number(default: i64) -> Field {
    Field::Number { default, min: UNBOUNDED.0, max: UNBOUNDED.1 }
}

/// dns.dart, defaults from `Dns()` / `FallbackFilter()`.
pub const DNS: Spec = Spec {
    id: "dns",
    title: "DNS",
    keys: &[
        key("enable", "状态", "选项", Field::Toggle(false), "关闭 DNS 后将使用系统 DNS。"),
        key("listen", "监听", "选项", Field::Text { default: "", check: Check::Listen }, ""),
        key("listen-routing-mark", "监听路由标记", "选项", number(0), "监听路由标记仅在 Linux 生效。"),
        key("use-hosts", "使用Hosts", "选项", Field::Toggle(true), ""),
        key("use-system-hosts", "使用系统Hosts", "选项", Field::Toggle(true), ""),
        key("ipv6", "IPv6", "选项", Field::Toggle(false), ""),
        key("ipv6-timeout", "IPv6超时（毫秒）", "选项", number(100), ""),
        key("respect-rules", "遵守规则", "选项", Field::Toggle(false), "遵守规则需配置 Proxy Server Nameserver。"),
        key("prefer-h3", "Prefer H3", "选项", Field::Toggle(false), ""),
        key("cache-algorithm", "缓存算法", "选项", Field::Options { default: "lru", choices: &["lru", "arc"] }, ""),
        key("cache-max-size", "缓存大小", "选项", number(4096), ""),
        // mihomo reports `hosts` in connection metadata but rejects it as an
        // enhanced-mode.
        key("enhanced-mode", "DNS模式", "选项", Field::Options { default: "redir-host", choices: &["normal", "fake-ip", "redir-host"] }, ""),
        key("fake-ip-range", "Fake-IP范围", "Fake-IP", Field::Text { default: "198.18.0.1/16", check: Check::Cidr }, ""),
        key("fake-ip-range6", "Fake-IP范围（IPv6）", "Fake-IP", Field::Text { default: "", check: Check::Cidr }, ""),
        key("fake-ip-filter", "Fake-IP过滤", "Fake-IP", Field::List(&["dns.msftnsci.com", "www.msftnsci.com", "www.msftconnecttest.com"]), "这些域名不使用 Fake-IP，返回真实 IP；过滤模式为 whitelist 时则只有它们使用 Fake-IP。"),
        key("fake-ip-filter-mode", "Fake-IP过滤模式", "Fake-IP", Field::Options { default: "blacklist", choices: &["blacklist", "whitelist", "rule"] }, ""),
        key("fake-ip-ttl", "Fake-IP TTL", "Fake-IP", number(1), ""),
        key("default-nameserver", "Default Nameserver", "Nameserver", Field::List(&["114.114.114.114", "223.5.5.5", "8.8.8.8", "1.0.0.1"]), "用于解析其他 DNS 服务器的域名，只能填写 IP 地址。"),
        key("nameserver-policy", "Nameserver Policy", "Nameserver", Field::Map, "匹配的域名改用此处指定的 DNS 服务器，优先于 Nameserver 和 Fallback。"),
        key("nameserver", "Nameserver", "Nameserver", Field::List(&["https://doh.pub/dns-query", "tls://223.5.5.5:853"]), "默认使用的 DNS 服务器，如 223.5.5.5、tls://1.1.1.1、https://dns.google/dns-query。"),
        key("fallback", "Fallback", "Nameserver", Field::List(&[]), "Nameserver 的结果被 Fallback 过滤判定为污染时，改用这些服务器的结果。"),
        key("fallback-lazy-query", "Fallback Lazy Query", "Nameserver", Field::Toggle(false), ""),
        key("proxy-server-nameserver", "Proxy Server Nameserver", "Nameserver", Field::List(&[]), "仅用于解析代理服务器的域名。"),
        key("proxy-server-nameserver-policy", "Proxy Server Nameserver Policy", "Nameserver", Field::Map, "匹配的代理服务器域名改用此处指定的 DNS 服务器，优先于 Proxy Server Nameserver。"),
        key("direct-nameserver", "Direct Nameserver", "Nameserver", Field::List(&[]), "用于解析直连连接的域名。"),
        key("direct-nameserver-follow-policy", "Direct Nameserver Follow Policy", "Nameserver", Field::Toggle(false), ""),
        key("fallback-filter.geoip", "GeoIP", "Fallback过滤", Field::Toggle(true), ""),
        key("fallback-filter.geoip-code", "GeoIP Code", "Fallback过滤", Field::Text { default: "", check: Check::None }, ""),
        key("fallback-filter.geosite", "GeoSite", "Fallback过滤", Field::List(&[]), "属于这些 GeoSite 分类的域名直接使用 Fallback 解析。"),
        key("fallback-filter.ipcidr", "IP-CIDR", "Fallback过滤", Field::List(&[]), "Nameserver 返回这些网段内的 IP 时，改用 Fallback 的结果。"),
        key("fallback-filter.domain", "域名", "Fallback过滤", Field::List(&[]), "这些域名直接使用 Fallback 解析。"),
    ],
    only: &[],
    entry: "设置项",
};

/// tun.dart, defaults from `ProfileTun()`; on Windows sing-tun reads these.
pub const TUN: Spec = Spec {
    id: "tun",
    title: "虚拟网卡",
    keys: &[
        key("mtu", "MTU", "设置项", Field::Number { default: 9000, min: 1280, max: 65535 }, ""),
        key("congestion-controller", "TCP 拥塞控制", "设置项", Field::Options { default: "cubic", choices: &["cubic", "reno", "bbr", "bbr3"] }, "TCP 拥塞控制仅在 mips 栈生效。"),
        key("strict-route", "严格路由", "设置项", Field::Toggle(false), "关闭 IPv6 时，严格路由会阻断本机的 IPv6 连接。"),
        key("route-address", "路由地址", "设置项", Field::List(&[]), ""),
        key("route-exclude-address", "排除路由地址", "设置项", Field::List(&[]), ""),
        key("dns-hijack", "DNS劫持", "设置项", Field::List(&["any:53"]), "未添加时劫持所有发往 53 端口的 DNS 请求（any:53）。"),
        key("udp-timeout", "UDP 超时", "设置项", Field::Number { default: 300, min: 1, max: UNBOUNDED.1 }, "UDP 超时以秒为单位，仅在 gvisor、system 和 mixed 栈生效。"),
        key("disable-icmp-forwarding", "禁用ICMP转发", "设置项", Field::Toggle(false), "禁用 ICMP 转发后，ping 不再显示真实延迟。"),
    ],
    only: &[],
    entry: "设置项",
};

pub fn spec(id: &str) -> Option<&'static Spec> {
    [&NTP, &SNIFFER, &DNS, &TUN].into_iter().find(|s| s.id == id)
}

/// dns.dart DnsView(): written over the DNS of every subscription and file
/// profile, only the keys that name no groups or rule sets
/// (DnsOverrideKey.normalProfileKeys).
pub const APP_DNS: Spec = Spec {
    id: "dns",
    title: "DNS",
    keys: DNS.keys,
    // v0.9.4 ca2693a adds use-hosts, use-system-hosts, respect-rules and
    // cache-algorithm to normalProfileKeys.
    only: &[
        "listen",
        "use-hosts",
        "use-system-hosts",
        "ipv6",
        "respect-rules",
        "prefer-h3",
        "cache-algorithm",
        "enhanced-mode",
        "fake-ip-filter",
        "fake-ip-filter-mode",
        "default-nameserver",
        "nameserver",
        "fallback",
        "proxy-server-nameserver",
        "direct-nameserver",
    ],
    entry: "覆写项",
};

/// network.dart TunSection / tun.dart appTunOverrideSpec on Windows.
pub const APP_TUN: Spec = Spec { id: "tun", title: "虚拟网卡", keys: TUN.keys, only: &[], entry: "覆写项" };

/// general/overrides.dart _GeneralOverrideSpec, defaults from
/// `defaultClashConfig`; top-level keys.
pub const GENERAL: Spec = Spec {
    id: "general",
    title: "内核",
    keys: &[
        key("test-url", "测速链接", "覆写项", Field::Text { default: crate::provider_form::DEFAULT_TEST_URL, check: Check::Url }, ""),
        key("unified-delay", "统一延迟", "覆写项", Field::Toggle(true), ""),
        key("tcp-concurrent", "TCP并发", "覆写项", Field::Toggle(true), ""),
        key("ipv6", "IPv6", "覆写项", Field::Toggle(false), "开启 IPv6 后才会接收 IPv6 流量。"),
        key("geodata-loader", "Geo低内存模式", "覆写项", Field::Flag { default: true, on: "memconservative", off: "standard" }, ""),
    ],
    only: &[],
    entry: "覆写项",
};

/// The app-wide override pages, by id.
pub fn app_spec(id: &str) -> Option<&'static Spec> {
    [&APP_DNS, &APP_TUN, &GENERAL].into_iter().find(|s| s.id == id)
}

/// The part of the app overrides a page edits: the `dns` / `tun` section,
/// or the general page's top-level keys.
pub fn app_section(spec: &Spec, overrides: &Value) -> String {
    let section = if spec.id == "general" {
        let mut m = Mapping::new();
        for key in spec.keys {
            if let Some(v) = overrides.get(key.path) {
                m.insert(key.path.into(), v.clone());
            }
        }
        m
    } else {
        overrides.get(spec.id).and_then(Value::as_mapping).cloned().unwrap_or_default()
    };
    if section.is_empty() {
        String::new()
    } else {
        serde_yaml::to_string(&Value::Mapping(section)).unwrap_or_default()
    }
}

/// Writes a page back into the app overrides; an emptied section is removed.
pub fn put_app_section(spec: &Spec, overrides: &mut Value, code: &str) -> Result<()> {
    let section = match serde_yaml::from_str::<Value>(code)? {
        Value::Mapping(m) => m,
        Value::Null => Mapping::new(),
        _ => bail!("{}覆写需要 YAML 对象", spec.title),
    };
    if !overrides.is_mapping() {
        *overrides = Mapping::new().into();
    }
    let map = overrides.as_mapping_mut().unwrap();
    if spec.id == "general" {
        for key in spec.keys {
            map.shift_remove(key.path);
        }
        for (k, v) in section {
            if spec.keys.iter().any(|key| k.as_str() == Some(key.path)) {
                map.insert(k, v);
            }
        }
    } else if section.is_empty() {
        map.shift_remove(spec.id);
    } else {
        map.insert(spec.id.into(), section.into());
    }
    Ok(())
}

/// validateCidr: an address and a prefix length that fits it.
fn cidr_ok(value: &str) -> bool {
    let Some((address, prefix)) = value.trim().split_once('/') else { return false };
    let Ok(prefix) = prefix.parse::<u8>() else { return false };
    match address.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(_)) => prefix <= 32,
        Ok(std::net::IpAddr::V6(_)) => prefix <= 128,
        Err(_) => false,
    }
}

/// validateListenAddress: host:port with a port in range.
fn listen_ok(value: &str) -> bool {
    let Some((host, port)) = value.trim().rsplit_once(':') else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    port.parse::<u16>().is_ok_and(|p| p > 0) && (host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() || !host.contains(char::is_whitespace))
}

fn get<'a>(map: &'a Mapping, path: &str) -> Option<&'a Value> {
    match path.split_once('.') {
        Some((parent, child)) => map.get(parent)?.as_mapping()?.get(child),
        None => map.get(path),
    }
}

fn set(map: &mut Mapping, path: &str, value: Value) {
    match path.split_once('.') {
        Some((parent, child)) => {
            if !map.get(parent).is_some_and(Value::is_mapping) {
                map.insert(parent.into(), Mapping::new().into());
            }
            map.get_mut(parent).and_then(Value::as_mapping_mut).unwrap().insert(child.into(), value);
        }
        None => {
            map.insert(path.into(), value);
        }
    }
}

fn remove(map: &mut Mapping, path: &str) {
    match path.split_once('.') {
        Some((parent, child)) => {
            if let Some(inner) = map.get_mut(parent).and_then(Value::as_mapping_mut) {
                inner.shift_remove(child);
                if inner.is_empty() {
                    map.shift_remove(parent);
                }
            }
        }
        None => {
            map.shift_remove(path);
        }
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn entries(v: Option<&Value>) -> String {
    v.and_then(Value::as_mapping)
        .map(|m| m.iter().map(|(k, v)| format!("{}: {}", text(k), text(v))).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn lines(v: Option<&Value>) -> String {
    v.and_then(Value::as_sequence).map(|s| s.iter().map(text).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

pub struct OverrideForm {
    pub spec: &'static Spec,
    /// Keys the page does not know stay in it as they were.
    pub section: Mapping,
}

impl OverrideForm {
    pub fn open(spec: &'static Spec, yaml: &str) -> Result<Self> {
        let section = match serde_yaml::from_str::<Value>(yaml)? {
            Value::Mapping(m) => m,
            Value::Null => Mapping::new(),
            _ => bail!("{}设置需要 YAML 对象", spec.title),
        };
        Ok(Self { spec, section })
    }

    /// The keys the page lists now, with their labels (notesOf's keys).
    pub fn listed_keys(&self) -> Vec<(&'static str, &'static str)> {
        self.spec.listed().filter(|k| self.shown(k)).map(|k| (k.path, k.label)).collect()
    }

    pub fn code(&self) -> String {
        if self.section.is_empty() {
            return String::new();
        }
        serde_yaml::to_string(&Value::Mapping(self.section.clone())).unwrap_or_default()
    }

    fn shown(&self, key: &Key) -> bool {
        get(&self.section, key.path).is_some()
    }

    /// A summary for the section's row: how many keys it sets.
    pub fn summary(spec: &Spec, yaml: &str) -> String {
        let Ok(Value::Mapping(section)) = serde_yaml::from_str::<Value>(yaml) else { return "默认".into() };
        let count = spec.listed().filter(|k| get(&section, k.path).is_some()).count();
        let enabled = spec.listed().any(|k| k.path == "enable") && section.get("enable").and_then(Value::as_bool) == Some(true);
        match (count, enabled) {
            (0, _) => "默认".into(),
            (_, true) => format!("已开启 · {count} 项设置"),
            _ => format!("{count} 项设置"),
        }
    }

    /// The field checks of NumberOverrideField / TextOverrideField.
    pub fn issues(&self) -> Vec<String> {
        let mut issues = Vec::new();
        for key in self.spec.listed().filter(|k| self.shown(k)) {
            let value = get(&self.section, key.path).unwrap();
            match key.field {
                Field::Number { min, max, .. } => match value.as_i64() {
                    None => issues.push(format!("{}必须是数字", key.label)),
                    Some(n) if n < min || n > max => issues.push(if max == UNBOUNDED.1 {
                        format!("{}不能小于 {min}", key.label)
                    } else {
                        format!("{}必须在 {min} 到 {max} 之间", key.label)
                    }),
                    _ => {}
                },
                Field::Text { check: Check::Host, .. } => {
                    let v = text(value);
                    if v.trim().is_empty() || v.contains(char::is_whitespace) || v.contains('/') {
                        issues.push("请输入域名或 IP 地址".into());
                    }
                }
                Field::Text { check: Check::Url, .. } => {
                    let v = text(value);
                    if url::Url::parse(v.trim()).map_or(true, |u| !matches!(u.scheme(), "http" | "https") || u.host_str().is_none()) {
                        issues.push(format!("{}不是有效的链接", key.label));
                    }
                }
                // An empty text option stays out of the config, as unset.
                Field::Text { check: Check::Listen, .. } if !text(value).is_empty() && !listen_ok(&text(value)) => {
                    issues.push("请输入地址和端口，如 0.0.0.0:1053".into());
                }
                Field::Text { check: Check::Cidr, .. } if !text(value).is_empty() && !cidr_ok(&text(value)) => {
                    issues.push(format!("{}不是有效的网段，如 198.18.0.1/16", key.label));
                }
                Field::List(_) if key.path.ends_with("ipcidr") || key.path.contains("route") && key.path.ends_with("address") => {
                    if let Some(bad) = value.as_sequence().into_iter().flatten().map(text).find(|v| !cidr_ok(v)) {
                        issues.push(format!("{}：{bad} 不是有效的网段", key.label));
                    }
                }
                _ => {}
            }
        }
        issues
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut section = "";
        for key in self.spec.listed().filter(|k| self.shown(k)) {
            if key.section != section {
                section = key.section;
                rows.push(Row { kind: "header".into(), title: self.spec.heading(section).into(), ..Default::default() });
            }
            let value = get(&self.section, key.path);
            let row = |kind: &str, value: String| Row {
                kind: kind.into(),
                key: key.path.into(),
                title: key.label.into(),
                value,
                hint: key.description.into(),
                removable: true,
                ..Default::default()
            };
            match key.field {
                Field::Toggle(default) => rows.push(row("toggle", value.and_then(Value::as_bool).unwrap_or(default).to_string())),
                Field::Flag { default, on, off } => rows.push(row(
                    "toggle",
                    match value.and_then(Value::as_str) {
                        Some(v) if v == on => true,
                        Some(v) if v == off => false,
                        _ => default,
                    }
                    .to_string(),
                )),
                Field::Number { .. } => rows.push(row("number", value.map(text).unwrap_or_default())),
                Field::Text { .. } => rows.push(Row { hint: "可选".into(), ..row("text", value.map(text).unwrap_or_default()) }),
                Field::Options { default, choices } => {
                    let current = value.map(text).filter(|v| !v.is_empty()).unwrap_or_else(|| default.into());
                    // tun.dart tunCongestionAvailable: the controllers the
                    // running core has, and the one set.
                    let core = crate::core_capabilities::current();
                    let congestion = self.spec.id == "tun" && key.path == "congestion-controller";
                    rows.push(Row {
                        choices: choices
                            .iter()
                            .filter(|c| !congestion || **c == current || core.supports_tun_congestion_controller(c))
                            .map(|c| c.to_string())
                            .collect(),
                        ..row("choice", current)
                    })
                }
                Field::List(_) => rows.push(row("list", lines(value))),
                Field::Map => rows.push(row("map", entries(value))),
                Field::Sniff => {
                    // mihomo sniffs a protocol listed without ports on its
                    // standard port.
                    rows.push(Row { title: format!("{} · 端口", key.label), ..row("list", lines(value.and_then(|v| v.get("ports")))) });
                    let destination = match value.and_then(|v| v.get("override-destination")).and_then(Value::as_bool) {
                        None => "默认",
                        Some(true) => "已开启",
                        Some(false) => "已关闭",
                    };
                    rows.push(Row {
                        kind: "choice".into(),
                        key: format!("{}:destination", key.path),
                        title: format!("{} · 覆盖目标地址", key.label),
                        value: destination.into(),
                        choices: vec!["默认".into(), "已开启".into(), "已关闭".into()],
                        ..Default::default()
                    });
                }
            }
        }
        let remaining: Vec<&Key> = self.spec.listed().filter(|k| !self.shown(k)).collect();
        if !remaining.is_empty() {
            let add = format!("添加{}", self.spec.entry);
            let mut choices = vec![add.clone()];
            choices.extend(remaining.iter().map(|k| format!("{} · {}", self.spec.heading(k.section), k.label)));
            rows.push(Row {
                kind: "add".into(),
                title: add,
                notes: std::iter::once(String::new()).chain(remaining.iter().map(|k| k.description.to_string())).collect(),
                choices,
                keys: remaining.iter().map(|k| k.path.to_string()).collect(),
                ..Default::default()
            });
        }
        rows
    }

    fn key(&self, path: &str) -> Result<&'static Key> {
        match self.spec.listed().find(|k| k.path == path) {
            Some(k) => Ok(k),
            None => bail!("未知设置项"),
        }
    }

    /// Applies a row edit; true when rows were added or removed.
    pub fn edit(&mut self, action: &str, key: &str, value: &str) -> Result<bool> {
        match action {
            "add" => {
                let k = self.key(value)?;
                // OverrideField.reset: the key starts from the default.
                let default: Value = match k.field {
                    Field::Toggle(d) => d.into(),
                    Field::Flag { default, on, off } => (if default { on } else { off }).into(),
                    Field::Number { default, .. } => default.into(),
                    Field::Text { default, .. } => default.into(),
                    Field::Options { default, .. } => default.into(),
                    Field::List(items) => Value::Sequence(items.iter().map(|i| Value::from(*i)).collect()),
                    Field::Map => Mapping::new().into(),
                    Field::Sniff => {
                        let mut m = Mapping::new();
                        m.insert("ports".into(), Value::Sequence(Vec::new()));
                        m.into()
                    }
                };
                set(&mut self.section, k.path, default);
                Ok(true)
            }
            "remove" => {
                let k = self.key(key)?;
                remove(&mut self.section, k.path);
                Ok(true)
            }
            "toggle" => {
                let k = self.key(key)?;
                let v: Value = match k.field {
                    Field::Flag { on, off, .. } => (if value == "true" { on } else { off }).into(),
                    _ => (value == "true").into(),
                };
                set(&mut self.section, k.path, v);
                Ok(false)
            }
            "text" => {
                let k = self.key(key)?;
                let v: Value = match k.field {
                    // A number left unparsable shows as an issue until fixed.
                    Field::Number { .. } => value.trim().parse::<i64>().map(Value::from).unwrap_or_else(|_| value.into()),
                    _ => value.trim().into(),
                };
                set(&mut self.section, k.path, v);
                Ok(false)
            }
            "map" => {
                let k = self.key(key)?;
                // Lines of `key: value`, split at the first colon-space: a
                // key such as geosite:cn has no space after its colon, and a
                // server's own colons (tls://, ports) come later.
                let mut map = Mapping::new();
                for line in value.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    if let Some((domain, server)) = line.split_once(": ").or_else(|| line.split_once('=')) {
                        map.insert(domain.trim().into(), server.trim().into());
                    }
                }
                set(&mut self.section, k.path, map.into());
                Ok(false)
            }
            "list" => {
                let items: Vec<Value> = value.lines().map(str::trim).filter(|l| !l.is_empty()).map(Value::from).collect();
                let k = self.key(key)?;
                if matches!(k.field, Field::Sniff) {
                    let mut inner = get(&self.section, k.path).and_then(Value::as_mapping).cloned().unwrap_or_default();
                    inner.insert("ports".into(), Value::Sequence(items));
                    set(&mut self.section, k.path, inner.into());
                } else {
                    set(&mut self.section, k.path, Value::Sequence(items));
                }
                Ok(false)
            }
            "choice" => {
                if let Some(path) = key.strip_suffix(":destination") {
                    let k = self.key(path)?;
                    let mut inner = get(&self.section, k.path).and_then(Value::as_mapping).cloned().unwrap_or_default();
                    match value {
                        "已开启" => {
                            inner.insert("override-destination".into(), true.into());
                        }
                        "已关闭" => {
                            inner.insert("override-destination".into(), false.into());
                        }
                        _ => {
                            inner.shift_remove("override-destination");
                        }
                    }
                    set(&mut self.section, k.path, inner.into());
                    return Ok(false);
                }
                let k = self.key(key)?;
                match k.field {
                    Field::Options { choices, .. } if choices.contains(&value) => set(&mut self.section, k.path, value.into()),
                    _ => bail!("未知选项"),
                }
                Ok(false)
            }
            _ => bail!("未知操作"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_add_from_defaults_and_remove_whole() {
        let mut form = OverrideForm::open(&NTP, "").unwrap();
        assert_eq!(form.code(), "");
        let add = form.rows().pop().unwrap();
        assert_eq!(add.keys.len(), NTP.keys.len());
        form.edit("add", "", "server").unwrap();
        form.edit("add", "", "port").unwrap();
        form.edit("add", "", "enable").unwrap();
        let y: Value = serde_yaml::from_str(&form.code()).unwrap();
        assert_eq!((y["server"].as_str(), y["port"].as_i64(), y["enable"].as_bool()), (Some("time.apple.com"), Some(123), Some(false)));
        // Rows follow the spec's order, not the order keys were added in.
        let keys: Vec<_> = form.rows().into_iter().filter(|r| r.removable).map(|r| r.key).collect();
        assert_eq!(keys, ["enable", "server", "port"]);
        form.edit("text", "port", "70000").unwrap();
        assert_eq!(form.issues(), ["端口必须在 1 到 65535 之间"]);
        form.edit("text", "port", "x").unwrap();
        assert_eq!(form.issues(), ["端口必须是数字"]);
        form.edit("text", "port", "124").unwrap();
        form.edit("text", "server", "bad host").unwrap();
        assert_eq!(form.issues(), ["请输入域名或 IP 地址"]);
        form.edit("remove", "server", "").unwrap();
        form.edit("toggle", "enable", "true").unwrap();
        assert!(form.issues().is_empty());
        assert_eq!(OverrideForm::summary(&NTP, &form.code()), "已开启 · 2 项设置");
        assert_eq!(OverrideForm::summary(&NTP, ""), "默认");
    }
    #[test]
    fn dns_and_tun_follow_their_specs() {
        let mut form = OverrideForm::open(&DNS, "").unwrap();
        form.edit("add", "", "nameserver").unwrap();
        form.edit("add", "", "fake-ip-range").unwrap();
        form.edit("add", "", "fallback-filter.geoip").unwrap();
        form.edit("add", "", "nameserver-policy").unwrap();
        form.edit("map", "nameserver-policy", "geosite:cn: 223.5.5.5\n+.example.invalid: https://dns.invalid/dns-query\n").unwrap();
        let y: Value = serde_yaml::from_str(&form.code()).unwrap();
        assert_eq!(y["nameserver"], serde_yaml::from_str::<Value>("[https://doh.pub/dns-query, 'tls://223.5.5.5:853']").unwrap());
        assert_eq!(y["fake-ip-range"], "198.18.0.1/16");
        assert_eq!(y["fallback-filter"]["geoip"], true);
        assert_eq!(y["nameserver-policy"]["geosite:cn"], "223.5.5.5");
        assert_eq!(y["nameserver-policy"]["+.example.invalid"], "https://dns.invalid/dns-query");
        let rows = form.rows();
        assert!(rows.iter().any(|r| r.kind == "map" && r.value.contains("geosite:cn: 223.5.5.5")));
        let sections: Vec<_> = rows.iter().filter(|r| r.kind == "header").map(|r| r.title.as_str()).collect();
        assert_eq!(sections, ["Fake-IP", "Nameserver", "Fallback过滤"]);
        form.edit("text", "fake-ip-range", "198.18.0.1/40").unwrap();
        form.edit("add", "", "listen").unwrap();
        form.edit("text", "listen", "0.0.0.0").unwrap();
        assert_eq!(form.issues(), ["请输入地址和端口，如 0.0.0.0:1053", "Fake-IP范围不是有效的网段，如 198.18.0.1/16"]);
        form.edit("text", "listen", "0.0.0.0:1053").unwrap();
        form.edit("text", "fake-ip-range", "fdfe:dcba:9876::1/64").unwrap();
        assert!(form.issues().is_empty());
        let mut tun = OverrideForm::open(&TUN, "").unwrap();
        let add = tun.rows().pop().unwrap();
        assert_eq!(add.keys.len(), 8, "the keys sing-tun reads on Windows");
        tun.edit("add", "", "dns-hijack").unwrap();
        tun.edit("add", "", "route-exclude-address").unwrap();
        tun.edit("list", "route-exclude-address", "192.168.0.0/16\nbogus").unwrap();
        assert_eq!(tun.issues(), ["排除路由地址：bogus 不是有效的网段"]);
        tun.edit("add", "", "mtu").unwrap();
        tun.edit("text", "mtu", "1000").unwrap();
        assert!(tun.issues().contains(&"MTU必须在 1280 到 65535 之间".to_string()));
        let y: Value = serde_yaml::from_str(&tun.code()).unwrap();
        assert_eq!(y["dns-hijack"][0], "any:53");
    }
    #[test]
    fn sniffer_lists_and_protocols_follow_the_sniff_field() {
        let mut form = OverrideForm::open(&SNIFFER, "enable: true\nsniff: {TLS: {ports: [443]}}\nunknown: kept\n").unwrap();
        let rows = form.rows();
        assert!(rows.iter().any(|r| r.key == "sniff.TLS" && r.value == "443"));
        assert!(rows.iter().any(|r| r.key == "sniff.TLS:destination" && r.value == "默认"));
        form.edit("add", "", "skip-domain").unwrap();
        form.edit("list", "skip-domain", "a.invalid\n\n+.b.invalid\n").unwrap();
        form.edit("add", "", "sniff.HTTP").unwrap();
        form.edit("list", "sniff.HTTP", "80\n8080-8090").unwrap();
        form.edit("choice", "sniff.HTTP:destination", "已关闭").unwrap();
        let y: Value = serde_yaml::from_str(&form.code()).unwrap();
        assert_eq!(y["skip-domain"], serde_yaml::from_str::<Value>("[a.invalid, +.b.invalid]").unwrap());
        assert_eq!(y["sniff"]["HTTP"]["ports"], serde_yaml::from_str::<Value>("['80', '8080-8090']").unwrap());
        assert_eq!(y["sniff"]["HTTP"]["override-destination"], false);
        assert_eq!(y["unknown"], "kept");
        form.edit("remove", "sniff.HTTP", "").unwrap();
        form.edit("remove", "sniff.TLS", "").unwrap();
        let y: Value = serde_yaml::from_str(&form.code()).unwrap();
        assert!(y.get("sniff").is_none(), "an emptied parent goes too");
    }

    #[test]
    fn app_pages_follow_patch_override_target() {
        // DnsView(): normalProfileKeys only, as override entries.
        let tun = OverrideForm::open(&APP_TUN, "mtu: 1500
").unwrap();
        assert_eq!(tun.rows()[0].title, "覆写项");
        let form = OverrideForm::open(&APP_DNS, "").unwrap();
        let add = form.rows().pop().unwrap();
        assert_eq!(add.title, "添加覆写项");
        assert_eq!(add.keys.len(), 15);
        assert!(!add.keys.contains(&"nameserver-policy".to_string()));
        assert!(add.keys.contains(&"respect-rules".to_string()) && add.keys.contains(&"cache-algorithm".to_string()));
        let mut form = OverrideForm::open(&APP_DNS, "hosts-file: x
").unwrap();
        assert!(form.edit("add", "", "nameserver-policy").is_err(), "not offered app-wide");
        form.edit("add", "", "enhanced-mode").unwrap();
        assert_eq!(form.code(), "hosts-file: x
enhanced-mode: redir-host
", "unknown keys stay");

        // The general page: geodata-loader is a toggle of two strings.
        let mut form = OverrideForm::open(&GENERAL, "").unwrap();
        form.edit("add", "", "geodata-loader").unwrap();
        assert_eq!(form.code(), "geodata-loader: memconservative
");
        form.edit("toggle", "geodata-loader", "false").unwrap();
        assert_eq!(form.code(), "geodata-loader: standard
");
        assert_eq!(form.rows()[1].value, "false");
        form.edit("add", "", "test-url").unwrap();
        assert!(form.issues().is_empty());
        form.edit("text", "test-url", "not a url").unwrap();
        assert_eq!(form.issues(), vec!["测速链接不是有效的链接".to_string()]);

        // Reading and writing the app overrides.
        let mut all: Value = serde_yaml::from_str("ipv6: true
mode: rule
dns:
  enable: true
").unwrap();
        assert_eq!(app_section(&GENERAL, &all), "ipv6: true
");
        assert_eq!(app_section(&APP_DNS, &all), "enable: true
");
        put_app_section(&GENERAL, &mut all, "tcp-concurrent: false
mode: global
").unwrap();
        assert_eq!(serde_yaml::to_string(&all).unwrap(), "mode: rule
dns:
  enable: true
tcp-concurrent: false
");
        put_app_section(&APP_DNS, &mut all, "{}
").unwrap();
        put_app_section(&APP_TUN, &mut all, "mtu: 1500
").unwrap();
        assert_eq!(serde_yaml::to_string(&all).unwrap(), "mode: rule
tcp-concurrent: false
tun:
  mtu: 1500
");
    }
}
