//! The settings pages of a custom profile, ported from FlClash be847366
//! `lib/views/config/override.dart` (OverrideView / OverrideSpec / the
//! Toggle / Number / Text / Options / List fields), with the specs of
//! `ntp.dart` (NtpOverrideKey, defaultNtp) and `sniffer.dart`
//! (SnifferOverrideKey, defaultSniffer, _SniffField). A page lists the keys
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
    Text { default: &'static str, host: bool },
    Options { default: &'static str, choices: &'static [&'static str] },
    List,
    /// sniffer.dart _SniffField: `sniff.<PROTOCOL>` ports and its own
    /// override-destination (default / on / off).
    Sniff,
}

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
        key("server", "服务器", "设置项", Field::Text { default: "time.apple.com", host: true }, ""),
        key("port", "端口", "设置项", Field::Number { default: 123, min: 1, max: 65535 }, ""),
        key("interval", "同步间隔（分钟）", "设置项", Field::Number { default: 30, min: 1, max: i64::MAX }, ""),
        key("dialer-proxy", "拨号代理", "设置项", Field::Text { default: "", host: false }, ""),
        key("write-to-system", "写入系统", "设置项", Field::Toggle(false), "写入系统会同时设置系统时钟，Android 上不生效。"),
    ],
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
        key("force-domain", "强制嗅探域名", "选项", Field::List, "强制嗅探域名中的域名同样会被嗅探，其余已有域名的连接不嗅探。"),
        key("skip-domain", "跳过域名", "选项", Field::List, ""),
        key("skip-src-address", "跳过来源地址", "选项", Field::List, ""),
        key("skip-dst-address", "跳过目标地址", "选项", Field::List, ""),
        key("sniff.HTTP", "HTTP", "协议", Field::Sniff, ""),
        key("sniff.TLS", "TLS", "协议", Field::Sniff, ""),
        key("sniff.QUIC", "QUIC", "协议", Field::Sniff, ""),
    ],
};

pub fn spec(id: &str) -> Option<&'static Spec> {
    [&NTP, &SNIFFER].into_iter().find(|s| s.id == id)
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
        let count = spec.keys.iter().filter(|k| get(&section, k.path).is_some()).count();
        let enabled = spec.keys.iter().any(|k| k.path == "enable") && section.get("enable").and_then(Value::as_bool) == Some(true);
        match (count, enabled) {
            (0, _) => "默认".into(),
            (_, true) => format!("已开启 · {count} 项设置"),
            _ => format!("{count} 项设置"),
        }
    }

    /// The field checks of NumberOverrideField / TextOverrideField.
    pub fn issues(&self) -> Vec<String> {
        let mut issues = Vec::new();
        for key in self.spec.keys.iter().filter(|k| self.shown(k)) {
            let value = get(&self.section, key.path).unwrap();
            match key.field {
                Field::Number { min, max, .. } => match value.as_i64() {
                    None => issues.push(format!("{}必须是数字", key.label)),
                    Some(n) if n < min || n > max => issues.push(if max == i64::MAX {
                        format!("{}不能小于 {min}", key.label)
                    } else {
                        format!("{}必须在 {min} 到 {max} 之间", key.label)
                    }),
                    _ => {}
                },
                Field::Text { host: true, .. } => {
                    let v = text(value);
                    if v.trim().is_empty() || v.contains(char::is_whitespace) || v.contains('/') {
                        issues.push("请输入域名或 IP 地址".into());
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
        for key in self.spec.keys.iter().filter(|k| self.shown(k)) {
            if key.section != section {
                section = key.section;
                rows.push(Row { kind: "header".into(), title: section.into(), ..Default::default() });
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
                Field::Number { .. } => rows.push(row("number", value.map(text).unwrap_or_default())),
                Field::Text { .. } => rows.push(Row { hint: "可选".into(), ..row("text", value.map(text).unwrap_or_default()) }),
                Field::Options { default, choices } => rows.push(Row {
                    choices: choices.iter().map(|c| c.to_string()).collect(),
                    ..row("choice", value.map(text).filter(|v| !v.is_empty()).unwrap_or_else(|| default.into()))
                }),
                Field::List => rows.push(row("list", lines(value))),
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
        let remaining: Vec<&Key> = self.spec.keys.iter().filter(|k| !self.shown(k)).collect();
        if !remaining.is_empty() {
            let mut choices = vec!["添加设置项".to_string()];
            choices.extend(remaining.iter().map(|k| format!("{} · {}", k.section, k.label)));
            rows.push(Row {
                kind: "add".into(),
                title: "添加设置项".into(),
                choices,
                keys: remaining.iter().map(|k| k.path.to_string()).collect(),
                ..Default::default()
            });
        }
        rows
    }

    fn key(&self, path: &str) -> Result<&'static Key> {
        match self.spec.keys.iter().find(|k| k.path == path) {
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
                    Field::Number { default, .. } => default.into(),
                    Field::Text { default, .. } => default.into(),
                    Field::Options { default, .. } => default.into(),
                    Field::List => Value::Sequence(Vec::new()),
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
                set(&mut self.section, k.path, (value == "true").into());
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
}
