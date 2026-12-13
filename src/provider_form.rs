//! A custom profile's proxy-provider options, ported from FlClash be847366
//! `lib/views/profiles/custom/providers.dart` (_ProviderOption,
//! _ProxyProviderOptionsView), `members.dart` (_ProviderFilters) and
//! `models/clash_config.dart` (ProxyProviderOptions.definition). The
//! options are kept in the profile's `proxy-providers` entry under the
//! provider's name, which the runtime merges into the injected provider.
//!
//! Adaptation: the filter members are rows here (one per backtick part,
//! include then exclude, titled by the 筛选 preset they come from) without
//! the display-only reordering (`memberLayout`, which no config carries),
//! and keys this form does not manage (a profile's own `type` / `path` /
//! `dialer-proxy` / `exclude-type`) stay in the entry.
use crate::proxy_form::Row;
use anyhow::{bail, Result};
use serde_yaml::{Mapping, Value};

pub const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";
const IP_VERSIONS: &[&str] = &["dual", "ipv4", "ipv6", "ipv4-prefer", "ipv6-prefer"];

/// `_ProviderOption`, in upstream order with its key, label and section.
const OPTIONS: &[(&str, &str, &str)] = &[
    ("url", "测速链接", "健康检查"),
    ("interval", "测试间隔", "健康检查"),
    ("timeout", "超时", "健康检查"),
    ("lazy", "使用时测试", "健康检查"),
    ("expected-status", "预期状态", "健康检查"),
    ("additional-prefix", "名称前缀", "名称"),
    ("additional-suffix", "名称后缀", "名称"),
    ("udp", "UDP", "连接"),
    ("skip-cert-verify", "跳过证书验证", "连接"),
    ("ip-version", "IP 版本", "连接"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub url: Option<String>,
    pub interval: Option<i64>,
    pub timeout: Option<i64>,
    pub lazy: Option<bool>,
    pub expected_status: Option<String>,
    pub filter: Vec<String>,
    pub exclude_filter: Vec<String>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub udp: Option<bool>,
    pub skip_cert_verify: Option<bool>,
    pub ip_version: Option<String>,
}

impl Options {
    /// ProxyProviderOptions.fromJson over a stored entry.
    pub fn parse(entry: &Mapping) -> Self {
        let text = |v: &Value| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let hc = entry.get("health-check").and_then(Value::as_mapping).cloned().unwrap_or_default();
        let ov = entry.get("override").and_then(Value::as_mapping).cloned().unwrap_or_default();
        Self {
            url: hc.get("url").and_then(text),
            interval: hc.get("interval").and_then(Value::as_i64),
            timeout: hc.get("timeout").and_then(Value::as_i64),
            lazy: hc.get("lazy").and_then(Value::as_bool),
            expected_status: hc.get("expected-status").and_then(text),
            filter: entry.get("filter").and_then(text).map(|f| crate::filters::parts(&f)).unwrap_or_default(),
            exclude_filter: entry.get("exclude-filter").and_then(text).map(|f| crate::filters::parts(&f)).unwrap_or_default(),
            prefix: ov.get("additional-prefix").and_then(text),
            suffix: ov.get("additional-suffix").and_then(text),
            udp: ov.get("udp").and_then(Value::as_bool),
            skip_cert_verify: ov.get("skip-cert-verify").and_then(Value::as_bool),
            ip_version: ov.get("ip-version").and_then(text).filter(|v| IP_VERSIONS.contains(&v.as_str())),
        }
    }

    /// `_ProviderOption.isSetIn`.
    fn is_set(&self, key: &str) -> bool {
        match key {
            "url" => self.url.is_some(),
            "interval" => self.interval.is_some(),
            "timeout" => self.timeout.is_some(),
            "lazy" => self.lazy.is_some(),
            "expected-status" => self.expected_status.is_some(),
            "additional-prefix" => self.prefix.is_some(),
            "additional-suffix" => self.suffix.is_some(),
            "udp" => self.udp.is_some(),
            "skip-cert-verify" => self.skip_cert_verify.is_some(),
            "ip-version" => self.ip_version.is_some(),
            _ => false,
        }
    }

    /// `_ProviderOption.reset`: the value an added option starts from.
    fn reset(&mut self, key: &str) {
        match key {
            "url" => self.url = Some(DEFAULT_TEST_URL.into()),
            "interval" => self.interval = Some(300),
            "timeout" => self.timeout = Some(5000),
            "lazy" => self.lazy = Some(true),
            "expected-status" => self.expected_status = Some(String::new()),
            "additional-prefix" => self.prefix = Some(String::new()),
            "additional-suffix" => self.suffix = Some(String::new()),
            "udp" => self.udp = Some(true),
            "skip-cert-verify" => self.skip_cert_verify = Some(true),
            "ip-version" => self.ip_version = Some("dual".into()),
            _ => {}
        }
    }

    /// `_ProviderOption.clear`.
    fn clear(&mut self, key: &str) {
        match key {
            "url" => self.url = None,
            "interval" => self.interval = None,
            "timeout" => self.timeout = None,
            "lazy" => self.lazy = None,
            "expected-status" => self.expected_status = None,
            "additional-prefix" => self.prefix = None,
            "additional-suffix" => self.suffix = None,
            "udp" => self.udp = None,
            "skip-cert-verify" => self.skip_cert_verify = None,
            "ip-version" => self.ip_version = None,
            _ => {}
        }
    }

    /// ProxyProviderOptions.definition: a health check always carries a url,
    /// and a text option added but left empty stays out.
    pub fn definition(&self) -> Mapping {
        let text = |v: &Option<String>| v.clone().filter(|s| !s.is_empty());
        let mut out = Mapping::new();
        let (url, expected) = (text(&self.url), text(&self.expected_status));
        if url.is_some() || self.interval.is_some() || self.timeout.is_some() || self.lazy.is_some() || expected.is_some() {
            let mut hc = Mapping::new();
            hc.insert("enable".into(), true.into());
            hc.insert("url".into(), url.unwrap_or_else(|| DEFAULT_TEST_URL.into()).into());
            if let Some(v) = self.interval {
                hc.insert("interval".into(), v.into());
            }
            if let Some(v) = self.timeout {
                hc.insert("timeout".into(), v.into());
            }
            if let Some(v) = self.lazy {
                hc.insert("lazy".into(), v.into());
            }
            if let Some(v) = expected {
                hc.insert("expected-status".into(), v.into());
            }
            out.insert("health-check".into(), Value::Mapping(hc));
        }
        if let Some(v) = crate::filters::join(&self.filter) {
            out.insert("filter".into(), v.into());
        }
        if let Some(v) = crate::filters::join(&self.exclude_filter) {
            out.insert("exclude-filter".into(), v.into());
        }
        let mut ov = Mapping::new();
        if let Some(v) = text(&self.prefix) {
            ov.insert("additional-prefix".into(), v.into());
        }
        if let Some(v) = text(&self.suffix) {
            ov.insert("additional-suffix".into(), v.into());
        }
        if let Some(v) = self.udp {
            ov.insert("udp".into(), v.into());
        }
        if let Some(v) = self.skip_cert_verify {
            ov.insert("skip-cert-verify".into(), v.into());
        }
        if let Some(v) = &self.ip_version {
            ov.insert("ip-version".into(), v.clone().into());
        }
        if !ov.is_empty() {
            out.insert("override".into(), Value::Mapping(ov));
        }
        out
    }
}

/// The keys this form writes; the rest of an entry is kept as it was.
const MANAGED: &[&str] = &["health-check", "filter", "exclude-filter", "override"];

/// The stored entry after a save: kept keys, then the form's definition.
pub fn merged(previous: &Mapping, options: &Options) -> Mapping {
    let mut out: Mapping = previous
        .iter()
        .filter(|(k, _)| !k.as_str().is_some_and(|k| MANAGED.contains(&k)))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    out.extend(options.definition());
    out
}

pub struct ProviderForm {
    pub options: Options,
    previous: Mapping,
    /// `_shown`: options listed even when added but still empty.
    shown: Vec<&'static str>,
    /// App filters offered as presets (label, regex).
    presets: Vec<crate::filters::Filter>,
}

impl ProviderForm {
    /// `_name` is the provider's, which the caller saves the entry under.
    pub fn open(_name: &str, entry_yaml: &str, presets: Vec<crate::filters::Filter>) -> Result<Self> {
        let previous = match serde_yaml::from_str::<Value>(entry_yaml)? {
            Value::Mapping(m) => m,
            Value::Null => Mapping::new(),
            _ => bail!("代理集合选项需要 YAML 对象"),
        };
        let options = Options::parse(&previous);
        let shown = OPTIONS.iter().map(|(k, _, _)| *k).filter(|k| options.is_set(k)).collect();
        Ok(Self { options, previous, shown, presets })
    }

    /// The entry to store, as YAML.
    pub fn code(&self) -> String {
        serde_yaml::to_string(&Value::Mapping(merged(&self.previous, &self.options))).unwrap_or_default()
    }

    fn title_of(key: &str) -> &'static str {
        OPTIONS.iter().find(|(k, _, _)| *k == key).map(|(_, t, _)| *t).unwrap_or("")
    }

    pub fn rows(&self) -> Vec<Row> {
        let header = |title: &str| Row { kind: "header".into(), title: title.into(), ..Default::default() };
        let mut rows = vec![header("筛选")];
        // _MemberRow: a part shows its preset's label, chipped by its run.
        let preset_of = |part: &str| self.presets.iter().find(|f| f.regex == part).map(|f| f.label.clone());
        for (kind, chip, parts) in [("filter", "筛选", &self.options.filter), ("exclude", "排除筛选", &self.options.exclude_filter)] {
            for (i, part) in parts.iter().enumerate() {
                rows.push(Row {
                    kind: "member".into(),
                    key: format!("{kind}:{i}"),
                    title: preset_of(part).unwrap_or_else(|| part.clone()),
                    value: chip.into(),
                    removable: true,
                    sort: (kind, i, parts.len()),
                    ..Default::default()
                });
            }
        }
        // _MemberPicker: the 筛选 presets each run does not apply yet.
        let mut choices = vec!["添加筛选".to_string()];
        let mut keys = Vec::new();
        for (kind, chip, applied) in [("filter", "筛选", &self.options.filter), ("exclude", "排除筛选", &self.options.exclude_filter)] {
            let value = applied.join("`");
            for preset in self.presets.iter().filter(|p| !p.is_applied_to(&value)) {
                choices.push(format!("{chip} · {}", preset.label));
                keys.push(format!("{kind}-preset:{}", preset.label));
            }
        }
        rows.push(Row { kind: "add".into(), title: "添加筛选".into(), choices, keys, ..Default::default() });

        rows.push(header("选项"));
        let o = &self.options;
        for key in OPTIONS.iter().map(|(k, _, _)| *k).filter(|k| self.shown.contains(k)) {
            let title = Self::title_of(key).to_string();
            let row = |kind: &str, value: String, hint: &str| Row {
                kind: kind.into(),
                key: key.into(),
                title: title.clone(),
                value,
                hint: hint.into(),
                removable: true,
                ..Default::default()
            };
            rows.push(match key {
                "url" => row("text", o.url.clone().unwrap_or_default(), "可选"),
                "interval" => Row { title: "测试间隔 (s)".into(), ..row("number", o.interval.map(|v| v.to_string()).unwrap_or_default(), "可选") },
                "timeout" => Row { title: "超时 (ms)".into(), ..row("number", o.timeout.map(|v| v.to_string()).unwrap_or_default(), "可选") },
                "lazy" => row("toggle", o.lazy.unwrap_or(true).to_string(), ""),
                "expected-status" => row("text", o.expected_status.clone().unwrap_or_default(), "可选"),
                "additional-prefix" => row("text", o.prefix.clone().unwrap_or_default(), "可选"),
                "additional-suffix" => row("text", o.suffix.clone().unwrap_or_default(), "可选"),
                "udp" => row("toggle", o.udp.unwrap_or(true).to_string(), ""),
                "skip-cert-verify" => row("toggle", o.skip_cert_verify.unwrap_or(true).to_string(), ""),
                _ => Row {
                    choices: IP_VERSIONS.iter().map(|v| v.to_string()).collect(),
                    ..row("choice", o.ip_version.clone().unwrap_or_else(|| "dual".into()), "")
                },
            });
        }
        let remaining: Vec<_> = OPTIONS.iter().filter(|(k, _, _)| !self.shown.contains(k)).collect();
        if !remaining.is_empty() {
            let mut choices = vec!["添加设置项".to_string()];
            choices.extend(remaining.iter().map(|(_, t, s)| format!("{s} · {t}")));
            rows.push(Row {
                kind: "add".into(),
                title: "添加设置项".into(),
                choices,
                keys: remaining.iter().map(|(k, _, _)| k.to_string()).collect(),
                ..Default::default()
            });
        }
        rows
    }

    /// Applies a row edit; true when rows were added or removed.
    pub fn edit(&mut self, action: &str, key: &str, value: &str) -> Result<bool> {
        let part = |key: &str| -> Option<(bool, usize)> {
            let (kind, index) = key.split_once(':')?;
            Some((kind == "exclude", index.parse().ok()?))
        };
        match action {
            "add" => {
                if let Some(label) = value.strip_prefix("filter-preset:").or(value.strip_prefix("exclude-preset:")) {
                    let preset = self.presets.iter().find(|p| p.label == label).cloned();
                    let parts = if value.starts_with("exclude") { &mut self.options.exclude_filter } else { &mut self.options.filter };
                    for p in preset.map(|p| crate::filters::parts(&p.regex)).unwrap_or_default() {
                        if !parts.contains(&p) {
                            parts.push(p);
                        }
                    }
                } else if let Some((k, _, _)) = OPTIONS.iter().find(|(k, _, _)| *k == value) {
                    self.options.reset(k);
                    if !self.shown.contains(k) {
                        self.shown.push(k);
                        self.shown.sort_by_key(|s| OPTIONS.iter().position(|(o, _, _)| o == s));
                    }
                }
                Ok(true)
            }
            "remove" => {
                if let Some((exclude, i)) = part(key) {
                    let parts = if exclude { &mut self.options.exclude_filter } else { &mut self.options.filter };
                    if i < parts.len() {
                        parts.remove(i);
                    }
                } else {
                    self.options.clear(key);
                    self.shown.retain(|k| *k != key);
                }
                Ok(true)
            }
            // members.dart _handleReorder, within the part's run.
            "move" => {
                let moved = part(key).zip(value.parse::<usize>().ok()).is_some_and(|((exclude, from), to)| {
                    let parts = if exclude { &mut self.options.exclude_filter } else { &mut self.options.filter };
                    let valid = from < parts.len() && to < parts.len();
                    if valid {
                        let item = parts.remove(from);
                        parts.insert(to, item);
                    }
                    valid
                });
                if !moved {
                    bail!("无效的位置");
                }
                Ok(true)
            }
            "text" => {
                let number = |v: &str| v.trim().parse::<i64>().ok();
                match key {
                    "url" => self.options.url = Some(value.into()),
                    "expected-status" => self.options.expected_status = Some(value.into()),
                    "additional-prefix" => self.options.prefix = Some(value.into()),
                    "additional-suffix" => self.options.suffix = Some(value.into()),
                    // An unparsable number leaves the option added but empty.
                    "interval" => self.options.interval = number(value),
                    "timeout" => self.options.timeout = number(value),
                    _ => bail!("未知选项"),
                }
                Ok(false)
            }
            "toggle" => {
                let on = value == "true";
                match key {
                    "lazy" => self.options.lazy = Some(on),
                    "udp" => self.options.udp = Some(on),
                    "skip-cert-verify" => self.options.skip_cert_verify = Some(on),
                    _ => bail!("未知选项"),
                }
                Ok(false)
            }
            "choice" if key == "ip-version" && IP_VERSIONS.contains(&value) => {
                self.options.ip_version = Some(value.into());
                Ok(false)
            }
            _ => bail!("未知操作"),
        }
    }

    /// The form saves as it is; the core check of the save covers filters.
    pub fn issues(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn presets() -> Vec<crate::filters::Filter> {
        vec![crate::filters::Filter { label: "香港".into(), regex: "(?i)hk`hong kong".into() }]
    }
    #[test]
    fn definition_follows_proxy_provider_options() {
        let entry: Mapping = serde_yaml::from_str(
            "type: file\nhealth-check: {enable: true, url: '', interval: 60}\nfilter: 'a`b'\noverride: {additional-prefix: '', udp: false, ip-version: bogus}\n",
        )
        .unwrap();
        let options = Options::parse(&entry);
        assert_eq!(options.filter, ["a", "b"]);
        assert_eq!(options.ip_version, None);
        let def = options.definition();
        // A check without a url takes the default; empty text stays out.
        assert_eq!(def["health-check"]["url"], DEFAULT_TEST_URL);
        assert_eq!(def["health-check"]["interval"], 60);
        assert_eq!(def["filter"], "a`b");
        assert_eq!(serde_yaml::to_string(&def["override"]).unwrap().trim(), "udp: false");
        let merged = merged(&entry, &options);
        assert_eq!(merged["type"], "file", "keys the form does not manage stay");
        assert!(Options::default().definition().is_empty());
    }
    #[test]
    fn rows_add_remove_and_presets_follow_the_upstream_form() {
        let mut form = ProviderForm::open("sub", "", presets()).unwrap();
        let rows = form.rows();
        let kinds: Vec<_> = rows.iter().map(|r| r.kind.as_str()).collect();
        assert_eq!(kinds, ["header", "add", "header", "add"]);
        assert_eq!(rows[1].keys, ["filter-preset:香港", "exclude-preset:香港"]);
        assert_eq!(rows[3].keys.len(), OPTIONS.len());
        assert!(form.edit("add", "", "filter-preset:香港").unwrap());
        assert_eq!(form.options.filter, ["(?i)hk", "hong kong"]);
        let rows = form.rows();
        assert_eq!((rows[1].kind.as_str(), rows[1].title.as_str(), rows[1].value.as_str()), ("member", "(?i)hk", "筛选"));
        assert_eq!(rows[3].keys, ["exclude-preset:香港"], "an applied preset is not offered again");
        form.edit("add", "", "exclude-preset:香港").unwrap();
        assert_eq!(form.options.exclude_filter, ["(?i)hk", "hong kong"]);
        form.edit("remove", "exclude:1", "").unwrap();
        // A part named by a preset shows the preset's label.
        let presets = vec![crate::filters::Filter { label: "港".into(), regex: "(?i)hk".into() }];
        let labelled = ProviderForm::open("sub", "filter: '(?i)hk'", presets).unwrap();
        assert_eq!(labelled.rows()[1].title, "港");
        form.edit("add", "", "interval").unwrap();
        form.edit("add", "", "url").unwrap();
        let keys: Vec<_> = form.rows().iter().filter(|r| r.removable && !r.key.contains(':')).map(|r| r.key.clone()).collect();
        assert_eq!(keys, ["url", "interval"], "shown options keep upstream order");
        form.edit("text", "interval", "abc").unwrap();
        assert_eq!(form.options.interval, None);
        form.edit("text", "interval", "120").unwrap();
        form.edit("choice", "ip-version", "ipv4-prefer").unwrap();
        // Added options stay listed until removed, even when empty.
        form.edit("add", "", "additional-prefix").unwrap();
        assert!(form.rows().iter().any(|r| r.key == "additional-prefix"));
        let code: Mapping = serde_yaml::from_str(&form.code()).unwrap();
        assert_eq!(code["health-check"]["interval"], 120);
        assert_eq!(code["override"]["ip-version"], "ipv4-prefer");
        assert!(code["override"].get("additional-prefix").is_none());
        form.edit("remove", "filter:0", "").unwrap();
        form.edit("remove", "url", "").unwrap();
        assert_eq!(form.options.filter, ["hong kong"]);
        assert!(form.options.url.is_none());
        assert!(form.edit("bogus", "", "").is_err());
    }
}
