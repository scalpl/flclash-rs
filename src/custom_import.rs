//! Port of FlClash be847366 `lib/providers/state/custom_import.dart`
//! (readCustomProfileImport / importProxy) with the helpers it calls:
//! `common/string.dart:uniqueLabelFor`, `providers/state/custom.dart:
//! linkProxyName / freeProxyName / reservedCustomProxyNames`, the
//! `ProxyGroup` decoder / `definition` and `ProxyProviderOptions.definition`
//! of `models/clash_config.dart`, and the override key tables of
//! `enum/enum.dart`. This is the planning layer only: it reads a config and
//! says what a custom profile and the app gain; applying it is the caller's.
//!
//! Adaptation: upstream decodes overrides into typed models; here a section
//! keeps the raw values of the keys upstream knows, and the real core check
//! that every custom profile save runs validates them.
use crate::proxy_schema::{scalar_text, CustomProxy};
use serde_yaml::{Mapping, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub enum ImportIssue {
    Unreadable,
    RuleType(String),
    Entry { item: String, detail: String },
}
impl std::fmt::Display for ImportIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // importConfigInvalid / failedItem(item, ruleTextInvalid)
            Self::Unreadable => write!(f, "此文件不是可导入的配置"),
            Self::RuleType(item) => {
                write!(f, "{item}：规则必须以受支持的类型开头，例如 DOMAIN,example.com,DIRECT")
            }
            Self::Entry { item, detail } => write!(f, "{item}：{detail}"),
        }
    }
}
impl std::error::Error for ImportIssue {}
type Result<T> = std::result::Result<T, ImportIssue>;

/// An empty `url` is a local provider, saved with `content`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedProvider {
    pub label: String,
    pub url: String,
    pub age_secret_key: String,
    pub content: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProviderSource {
    pub url: String,
    pub age_secret_key: String,
}
/// CustomImportApp: what the app already holds.
#[derive(Clone, Debug, Default)]
pub struct ImportApp {
    pub profile_labels: HashSet<String>,
    pub profile_sources: Vec<(ProviderSource, String)>,
    pub rule_provider_labels: HashSet<String>,
    pub rule_provider_sources: Vec<(ProviderSource, String)>,
    pub proxies: Vec<Value>,
    pub group_names: HashSet<String>,
}
/// CustomProfileImport. Ordered vectors stand in for Dart's insertion-ordered maps.
#[derive(Clone, Debug, Default)]
pub struct CustomProfileImport {
    pub proxy_providers: Vec<ImportedProvider>,
    pub rule_providers: Vec<ImportedProvider>,
    pub proxies: Vec<Mapping>,
    pub dialers: Vec<(String, String)>,
    pub proxy_groups: Vec<Mapping>,
    pub rules: Vec<String>,
    /// ProfileOverrides.proxyProviders as each label's provider definition.
    pub proxy_provider_options: Vec<(String, Mapping)>,
    /// dns / ntp / sniffer / tun sections holding only upstream's known keys.
    pub overrides: Mapping,
    pub dropped_sub_rules: usize,
    /// Adapter: the source mapping of each added rule provider, by label,
    /// since this app keeps rule sets inside the custom profile.
    pub rule_provider_definitions: Vec<(String, Mapping)>,
}

const IMPORTED_SECTIONS: &[&str] = &[
    "proxies",
    "proxy-groups",
    "proxy-providers",
    "rule-providers",
    "rules",
    "dns",
    "ntp",
    "sniffer",
];
const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";
/// common/input_limits.dart TextInputLimits.name, in UTF-16 units as Dart counts.
const NAME_LIMIT: usize = 64;

fn text(value: &Value) -> String {
    scalar_text(value).unwrap_or_else(|| match value {
        Value::Null => "null".into(),
        other => serde_yaml::to_string(other).unwrap_or_default().trim().into(),
    })
}
fn list_of(value: &Value) -> &[Value] {
    value.as_sequence().map(Vec::as_slice).unwrap_or(&[])
}
fn entries(value: &Value) -> Vec<(String, &Value)> {
    value
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((scalar_text(k)?, v)))
        .collect()
}
fn name_of(item: &Value) -> String {
    item.get("name").filter(|v| !v.is_null()).map(text).unwrap_or_default()
}
fn take_utf16(s: &str, limit: usize) -> String {
    let mut used = 0;
    s.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= limit
        })
        .collect()
}

/// uniqueLabelFor.
pub fn unique_label(name: &str, fallback: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = if name.trim().is_empty() { fallback.trim() } else { name.trim() };
    let label = take_utf16(first, NAME_LIMIT).trim().to_string();
    if !taken(&label) {
        return label;
    }
    let counter = regex_counter(&label);
    let (stem, start) = match counter {
        Some((at, n)) => (&label[..at], n + 1),
        None => (label.as_str(), 1),
    };
    let mut index = start;
    loop {
        let suffix = format!("({index})");
        let candidate = take_utf16(stem, NAME_LIMIT.saturating_sub(suffix.len())) + &suffix;
        if !taken(&candidate) {
            return candidate;
        }
        index += 1;
    }
}
/// `\((\d{1,9})\)$`: byte offset of the bracket and its number.
fn regex_counter(label: &str) -> Option<(usize, u64)> {
    let body = label.strip_suffix(')')?;
    let open = body.rfind('(')?;
    let digits = &body[open + 1..];
    (!digits.is_empty() && digits.len() <= 9 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| (open, digits.parse().unwrap()))
}

/// providers/state/custom.dart linkProxyName: `^(-\d+)?$` names fall back.
pub fn link_proxy_name(definition: &Value) -> String {
    let name = name_of(definition).trim().to_string();
    let unnamed = name.is_empty()
        || name
            .strip_prefix('-')
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    if !unnamed {
        return name;
    }
    match definition.get("server").filter(|v| !v.is_null()) {
        Some(server) => text(server),
        None => text(definition.get("type").unwrap_or(&Value::Null)),
    }
}
/// freeProxyName: takes the first free `base`, `base-01`, ... into `taken`.
pub fn free_proxy_name(base: &str, taken: &mut HashSet<String>) -> String {
    let mut name = base.to_string();
    let mut index = 1;
    while !taken.insert(name.clone()) {
        name = format!("{base}-{index:02}");
        index += 1;
    }
    name
}

fn without(definition: &Value, keys: &[&str]) -> Value {
    let mut map = definition.as_mapping().cloned().unwrap_or_default();
    for key in keys {
        map.shift_remove(*key);
    }
    Value::Mapping(map)
}
/// _weaklyTyped: numbers compare as text, map keys as text.
fn weakly_typed(value: &Value) -> Value {
    match value {
        Value::Number(n) => Value::String(n.to_string()),
        Value::Sequence(items) => Value::Sequence(items.iter().map(weakly_typed).collect()),
        Value::Mapping(map) => Value::Mapping(
            map.iter()
                .map(|(k, v)| (Value::String(text(k)), weakly_typed(v)))
                .collect(),
        ),
        Value::Tagged(t) => weakly_typed(&t.value),
        other => other.clone(),
    }
}
/// _comparable. serde_yaml mappings compare without regard to order, like
/// DeepCollectionEquality.
fn comparable(definition: &Value) -> Value {
    weakly_typed(&without(definition, &["name", "dialer-proxy"]))
}
/// _identityOf: name, type, server, port and the type's account keys.
fn identity_of(definition: &Value) -> Option<Vec<Option<String>>> {
    let proxy = CustomProxy::from_value(definition);
    let server = proxy.server().filter(|s| !s.is_empty())?;
    let keys = proxy.account_keys();
    if keys.is_empty() {
        return None;
    }
    let mut id = vec![
        Some(proxy.name()),
        Some(proxy.kind()),
        Some(server),
        proxy.port().map(|p| p.to_string()),
    ];
    id.extend(keys.into_iter().map(|k| proxy.value_of(k).map(|v| text(&v))));
    Some(id)
}

struct ImportedProxies {
    names: HashMap<String, String>,
    imported_group_names: Vec<String>,
    added: Vec<Mapping>,
    dialers: Vec<(String, String)>,
}

/// _importProxies. Proxies and groups share one namespace in mihomo.
fn import_proxies(
    proxies: &[Value],
    groups: &[Value],
    existing: &[Value],
    group_names: &HashSet<String>,
) -> ImportedProxies {
    let mut held: Vec<(Value, String)> = Vec::new();
    let mut identities: Vec<Vec<Option<String>>> = Vec::new();
    for definition in existing {
        let name = name_of(definition);
        if !name.is_empty() {
            let c = comparable(definition);
            if !held.iter().any(|(h, _)| *h == c) {
                held.push((c, name));
            }
            if let Some(id) = identity_of(definition) {
                identities.push(id);
            }
        }
    }
    let existing_names: HashSet<String> = existing.iter().map(name_of).collect();
    let reserved: HashSet<&str> = crate::configuration::RESERVED.iter().copied().collect();
    let mut kept = HashSet::new();
    for proxy in proxies {
        let name = link_proxy_name(proxy);
        if !existing_names.contains(&name) && !group_names.contains(&name) {
            kept.insert(name);
        }
    }
    for group in groups {
        let name = name_of(group).trim().to_string();
        if !existing_names.contains(&name) {
            kept.insert(name);
        }
    }
    let mut taken: HashSet<String> = reserved.iter().map(|s| s.to_string()).collect();
    taken.extend(existing_names.iter().cloned());
    taken.extend(group_names.iter().cloned());
    taken.extend(kept.iter().cloned());
    let mut used = HashSet::new();
    let mut free_name = |name: &str, taken: &mut HashSet<String>| {
        if kept.contains(name) && used.insert(name.to_string()) {
            name.to_string()
        } else {
            free_proxy_name(name, taken)
        }
    };
    let mut names = HashMap::new();
    let mut proxy_names = Vec::new();
    let mut added = Vec::new();
    let mut repeats: Vec<((String, Value), String)> = Vec::new();
    for proxy in proxies {
        let name = link_proxy_name(proxy);
        let mut definition = without(proxy, &["dialer-proxy"]);
        definition["name"] = name.clone().into();
        let comparable = comparable(&definition);
        let imported = if let Some((_, same)) = held.iter().find(|(h, _)| *h == comparable) {
            same.clone()
        } else if identity_of(&definition).is_some_and(|id| identities.contains(&id)) {
            name.clone()
        } else if let Some((_, first)) =
            repeats.iter().find(|((n, c), _)| *n == name && *c == comparable)
        {
            first.clone()
        } else {
            let imported = if reserved.contains(name.as_str()) || group_names.contains(&name) {
                free_proxy_name(&name, &mut taken)
            } else {
                free_name(&name, &mut taken)
            };
            repeats.push(((name.clone(), comparable), imported.clone()));
            let mut map = definition.as_mapping().cloned().unwrap_or_default();
            map.insert("name".into(), imported.clone().into());
            added.push(map);
            imported
        };
        names.entry(name_of(proxy)).or_insert_with(|| imported.clone());
        proxy_names.push(imported);
    }
    let mut imported_group_names = Vec::new();
    for group in groups {
        let imported = free_name(name_of(group).trim(), &mut taken);
        names.entry(name_of(group)).or_insert_with(|| imported.clone());
        imported_group_names.push(imported);
    }
    let mut dialers: Vec<(String, String)> = Vec::new();
    for (index, proxy) in proxies.iter().enumerate() {
        if let Some(dialer) = proxy.get("dialer-proxy").filter(|v| !v.is_null()).map(text) {
            if !dialer.is_empty() && !dialers.iter().any(|(k, _)| *k == proxy_names[index]) {
                let target = names.get(&dialer).cloned().unwrap_or(dialer);
                dialers.push((proxy_names[index].clone(), target));
            }
        }
    }
    ImportedProxies { names, imported_group_names, added, dialers }
}

/// importProxy: the name an app proxy is imported as, and what it adds.
pub fn import_proxy(
    definition: &Value,
    existing: &[Value],
    group_names: &HashSet<String>,
) -> (String, Option<Mapping>) {
    let imported = import_proxies(std::slice::from_ref(definition), &[], existing, group_names);
    let name = imported.names.into_values().next().unwrap_or_default();
    (name, imported.added.into_iter().next())
}

struct ImportedProviders {
    names: Vec<(String, String)>,
    added: Vec<ImportedProvider>,
    /// Each added provider's own mapping, by label (adapter: see `apply`).
    definitions: Vec<(String, Mapping)>,
}
impl ImportedProviders {
    fn get(&self, key: &str) -> Option<&String> {
        self.names.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn map(&self) -> HashMap<String, String> {
        self.names.iter().cloned().collect()
    }
}
fn import_providers(
    section: &Value,
    labels: &HashSet<String>,
    sources: &[(ProviderSource, String)],
    payload_key: &str,
    reads_age_secret_key: bool,
) -> ImportedProviders {
    let mut taken = labels.clone();
    let mut by_source: Vec<(ProviderSource, String)> = sources.to_vec();
    let mut by_url: Vec<(String, String)> = Vec::new();
    for (source, label) in sources {
        if !by_url.iter().any(|(u, _)| *u == source.url) {
            by_url.push((source.url.clone(), label.clone()));
        }
    }
    let mut result = ImportedProviders { names: vec![], added: vec![], definitions: vec![] };
    for (key, provider) in entries(section) {
        if !provider.is_mapping() || key.trim().is_empty() {
            continue;
        }
        let kind = provider.get("type").filter(|v| !v.is_null()).map(text);
        let url = if kind.as_deref() == Some("http") {
            provider.get("url").filter(|v| !v.is_null()).map(text).unwrap_or_default().trim().to_string()
        } else {
            String::new()
        };
        let source = ProviderSource {
            age_secret_key: if reads_age_secret_key && !url.is_empty() {
                provider
                    .get("age-secret-key")
                    .filter(|v| !v.is_null())
                    .map(text)
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            } else {
                String::new()
            },
            url: url.clone(),
        };
        let mut label = if url.is_empty() {
            None
        } else if source.age_secret_key.is_empty() {
            by_url.iter().find(|(u, _)| *u == url).map(|(_, l)| l.clone())
        } else {
            by_source.iter().find(|(s, _)| *s == source).map(|(_, l)| l.clone())
        };
        if label.is_none() {
            let fresh = unique_label(&key, &key, |l| taken.contains(l));
            taken.insert(fresh.clone());
            if !url.is_empty() {
                by_source.push((source.clone(), fresh.clone()));
                if !by_url.iter().any(|(u, _)| *u == url) {
                    by_url.push((url.clone(), fresh.clone()));
                }
            }
            let payload = provider.get("payload");
            let content = match (kind.as_deref(), payload) {
                (Some("inline"), Some(Value::Sequence(items))) => {
                    let mut m = Mapping::new();
                    m.insert(payload_key.into(), Value::Sequence(items.clone()));
                    serde_yaml::to_string(&m).unwrap_or_default()
                }
                _ => String::new(),
            };
            result.definitions.push((fresh.clone(), provider.as_mapping().cloned().unwrap_or_default()));
            result.added.push(ImportedProvider {
                label: fresh.clone(),
                url,
                age_secret_key: source.age_secret_key,
                content,
            });
            label = Some(fresh);
        }
        let label = label.unwrap();
        if let Some(slot) = result.names.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = label;
        } else {
            result.names.push((key, label));
        }
    }
    result
}

/// _stringified: the given keys' non-text values become text.
fn stringified(map: &mut Mapping, keys: &[&str]) {
    for key in keys {
        if let Some(value) = map.get_mut(*key) {
            if !value.is_null() && !value.is_string() {
                *value = text(value).into();
            }
        }
    }
}
fn entry_error(item: &str, detail: impl Into<String>) -> ImportIssue {
    ImportIssue::Entry { item: item.into(), detail: detail.into() }
}
/// json_serializable reads: `as String?`, `as bool?`, `(as num?)?.toInt()`.
fn opt_str(map: &Mapping, key: &str, item: &str) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(entry_error(item, format!("{key} 应为文本"))),
    }
}
fn opt_bool(map: &Mapping, key: &str, item: &str) -> Result<Option<bool>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(entry_error(item, format!("{key} 应为布尔值"))),
    }
}
fn opt_int(map: &Mapping, key: &str, item: &str) -> Result<Option<i64>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(Some(n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0).trunc() as i64))),
        Some(_) => Err(entry_error(item, format!("{key} 应为数字"))),
    }
}
fn opt_enum(map: &Mapping, key: &str, values: &[&str], item: &str) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if values.contains(&s.as_str()) => Ok(Some(s.clone())),
        Some(other) => Err(entry_error(item, format!("{key} 不支持 {}", text(other)))),
    }
}
fn opt_strings(map: &Mapping, key: &str, item: &str) -> Result<Option<Vec<String>>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| entry_error(item, format!("{key} 应为文本列表"))))
            .collect::<Result<Vec<_>>>()
            .map(Some),
        Some(_) => Err(entry_error(item, format!("{key} 应为列表"))),
    }
}

/// models/clash_config.dart proxyGroupTextKeys.
const PROXY_GROUP_TEXT_KEYS: &[&str] = &[
    "name",
    "url",
    "filter",
    "exclude-filter",
    "exclude-type",
    "expected-status",
    "hash-key",
    "default-selected",
    "empty-fallback",
    "icon",
];
const GROUP_TYPES: &[&str] = &["select", "url-test", "fallback", "load-balance", "relay"];
const LOAD_BALANCE_STRATEGIES: &[&str] = &["consistent-hashing", "round-robin", "sticky-sessions"];

fn renamed_list(value: &Value, names: &HashMap<String, String>) -> Vec<String> {
    let mut seen = Vec::new();
    for item in list_of(value) {
        let item = text(item);
        let renamed = names.get(&item).cloned().unwrap_or(item);
        if !seen.contains(&renamed) {
            seen.push(renamed);
        }
    }
    seen
}
/// usePositionOf.
fn use_position_of(value: &Value, names: &HashMap<String, String>) -> Option<Vec<(String, i64)>> {
    let map = value.as_mapping()?;
    let mut result: Vec<(String, i64)> = Vec::new();
    for (k, v) in map {
        let key = text(k);
        let key = names.get(&key).cloned().unwrap_or(key);
        if let Ok(position) = text(v).parse::<i64>() {
            if let Some(slot) = result.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = position;
            } else {
                result.push((key, position));
            }
        }
    }
    Some(result)
}

/// _importGroup, then ProxyGroup.fromJson and ProxyGroupExt.definition.
fn import_group(
    group: &Value,
    name: &str,
    names: &HashMap<String, String>,
    use_names: &HashMap<String, String>,
) -> Result<Mapping> {
    let item = name_of(group);
    let mut json = group.as_mapping().cloned().unwrap_or_default();
    json.insert("id".into(), 0.into());
    json.insert("name".into(), name.into());
    if json.contains_key("proxies") {
        let list = renamed_list(&json["proxies"], names);
        json.insert("proxies".into(), list.into_iter().map(Value::from).collect());
    }
    if json.contains_key("use") {
        let list = renamed_list(&json["use"], use_names);
        json.insert("use".into(), list.into_iter().map(Value::from).collect());
    }
    let mut use_position = None;
    if json.contains_key("use-position") {
        use_position = use_position_of(&json["use-position"], use_names);
        json.shift_remove("use-position");
    }
    if let Some(selected) = json.get("default-selected").filter(|v| !v.is_null()).map(text) {
        let renamed = names.get(&selected).cloned().unwrap_or(selected);
        json.insert("default-selected".into(), renamed.into());
    }
    stringified(&mut json, PROXY_GROUP_TEXT_KEYS);
    // Decode as ProxyGroup.fromJson would, failing on any mistyped field.
    let name = opt_str(&json, "name", &item)?.ok_or_else(|| entry_error(&item, "缺少名称"))?;
    let kind = opt_enum(&json, "type", GROUP_TYPES, &item)?
        .ok_or_else(|| entry_error(&item, "缺少策略组类型"))?;
    let proxies = opt_strings(&json, "proxies", &item)?;
    let use_list = opt_strings(&json, "use", &item)?;
    let interval = opt_int(&json, "interval", &item)?;
    let lazy = opt_bool(&json, "lazy", &item)?;
    let disable_udp = opt_bool(&json, "disable-udp", &item)?;
    let url = opt_str(&json, "url", &item)?;
    let timeout = opt_int(&json, "timeout", &item)?;
    let max_failed = opt_int(&json, "max-failed-times", &item)?;
    let filter = opt_str(&json, "filter", &item)?;
    let exclude_filter = opt_str(&json, "exclude-filter", &item)?;
    let exclude_type = opt_str(&json, "exclude-type", &item)?;
    let expected_status = opt_str(&json, "expected-status", &item)?;
    let tolerance = opt_int(&json, "tolerance", &item)?;
    let strategy = opt_enum(&json, "strategy", LOAD_BALANCE_STRATEGIES, &item)?;
    let hash_key = opt_str(&json, "hash-key", &item)?;
    let default_selected = opt_str(&json, "default-selected", &item)?;
    let empty_fallback = opt_str(&json, "empty-fallback", &item)?;
    let include_all = json.get("include-all") == Some(&Value::Bool(true));
    let include_all_proxies =
        if include_all { Some(true) } else { opt_bool(&json, "include-all-proxies", &item)? };
    let include_all_providers =
        if include_all { Some(true) } else { opt_bool(&json, "include-all-providers", &item)? };
    let hidden = opt_bool(&json, "hidden", &item)?;
    let icon = opt_str(&json, "icon", &item)?;
    opt_int(&json, "profileId", &item)?;
    opt_str(&json, "order", &item)?;
    opt_strings(&json, "memberLayout", &item)?;

    let mut out = Mapping::new();
    let some_text = |v: &Option<String>| v.as_ref().filter(|s| !s.is_empty()).cloned();
    out.insert("name".into(), name.into());
    out.insert("type".into(), kind.clone().into());
    let count = proxies.as_ref().map_or(0, Vec::len) as i64;
    if let Some(p) = proxies.filter(|p| !p.is_empty()) {
        out.insert("proxies".into(), p.into_iter().map(Value::from).collect());
    }
    // effectiveUsePosition: drop providers the core would list last anyway.
    let effective: Vec<(String, i64)> = use_list
        .iter()
        .flatten()
        .filter_map(|name| {
            let position = use_position.as_ref()?.iter().find(|(k, _)| k == name)?.1;
            (position < count).then(|| (name.clone(), position.max(0)))
        })
        .collect();
    if let Some(u) = use_list.filter(|u| !u.is_empty()) {
        out.insert("use".into(), u.into_iter().map(Value::from).collect());
    }
    if !effective.is_empty() {
        out.insert(
            "use-position".into(),
            Value::Mapping(effective.into_iter().map(|(k, v)| (k.into(), v.into())).collect()),
        );
    }
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(v) = value {
            out.insert(key.into(), v);
        }
    };
    put("url", some_text(&url).map(Into::into));
    put("interval", interval.map(Into::into));
    put("timeout", timeout.map(Into::into));
    put("max-failed-times", max_failed.map(Into::into));
    put("empty-fallback", some_text(&empty_fallback).map(Into::into));
    put("lazy", lazy.map(Into::into));
    put("disable-udp", disable_udp.map(Into::into));
    put("filter", some_text(&filter).map(Into::into));
    put("exclude-filter", some_text(&exclude_filter).map(Into::into));
    put("exclude-type", some_text(&exclude_type).map(Into::into));
    put("expected-status", some_text(&expected_status).map(Into::into));
    put("include-all-proxies", (include_all_proxies == Some(true)).then(|| true.into()));
    put("include-all-providers", (include_all_providers == Some(true)).then(|| true.into()));
    put("hidden", hidden.map(Into::into));
    put("icon", some_text(&icon).map(Into::into));
    if kind == "url-test" {
        put("tolerance", tolerance.map(Into::into));
    }
    if kind == "select" {
        put("default-selected", some_text(&default_selected).map(Into::into));
    }
    if kind == "load-balance" {
        put("strategy", strategy.clone().map(Into::into));
        if strategy.as_deref() != Some("round-robin") {
            put("hash-key", some_text(&hash_key).map(Into::into));
        }
    }
    Ok(out)
}

/// _importRule: `None` marks a SUB-RULE line, which a custom profile drops.
fn import_rule(
    value: &str,
    names: &HashMap<String, String>,
    rule_sets: &HashMap<String, String>,
) -> Result<Option<String>> {
    let kind = value.split(',').next().unwrap_or("").trim().to_uppercase();
    if !crate::configuration::ACTIONS.contains(&kind.as_str()) {
        return Err(ImportIssue::RuleType(value.into()));
    }
    let rule = crate::configuration::Rule::parse(value)
        .map_err(|_| ImportIssue::RuleType(value.into()))?;
    let renamed = crate::config_references::renamed_rule(&rule.raw(), rule_sets);
    let mut rule = crate::configuration::Rule::parse(&renamed)
        .map_err(|_| ImportIssue::RuleType(value.into()))?;
    if rule.action == "SUB-RULE" {
        return Ok(None);
    }
    if let Some(target) = names.get(&rule.target) {
        rule.target = target.clone();
    }
    Ok(Some(rule.raw()))
}

/// _proxyProviderOptions and ProxyProviderOptions.definition.
fn proxy_provider_options(name: &str, provider: &Value) -> Result<Mapping> {
    let mut out = Mapping::new();
    if let Some(Value::Mapping(check)) = provider.get("health-check") {
        if check.get("enable") == Some(&Value::Bool(true)) {
            let mut check = check.clone();
            stringified(&mut check, &["url", "expected-status"]);
            let url = opt_str(&check, "url", name)?.filter(|s| !s.is_empty());
            let interval = opt_int(&check, "interval", name)?;
            let timeout = opt_int(&check, "timeout", name)?;
            let lazy = opt_bool(&check, "lazy", name)?;
            let expected = opt_str(&check, "expected-status", name)?.filter(|s| !s.is_empty());
            if url.is_some() || interval.is_some() || timeout.is_some() || lazy.is_some() || expected.is_some() {
                let mut hc = Mapping::new();
                hc.insert("enable".into(), true.into());
                hc.insert("url".into(), url.unwrap_or_else(|| DEFAULT_TEST_URL.into()).into());
                if let Some(v) = interval { hc.insert("interval".into(), v.into()); }
                if let Some(v) = timeout { hc.insert("timeout".into(), v.into()); }
                if let Some(v) = lazy { hc.insert("lazy".into(), v.into()); }
                if let Some(v) = expected { hc.insert("expected-status".into(), v.into()); }
                out.insert("health-check".into(), Value::Mapping(hc));
            }
        }
    }
    let mut top = provider.as_mapping().cloned().unwrap_or_default();
    stringified(&mut top, &["filter", "exclude-filter"]);
    for key in ["filter", "exclude-filter"] {
        if let Some(v) = opt_str(&top, key, name)? {
            out.insert(key.into(), v.into());
        }
    }
    if let Some(Value::Mapping(o)) = provider.get("override") {
        let mut o = o.clone();
        stringified(&mut o, &["additional-prefix", "additional-suffix", "ip-version"]);
        let prefix = opt_str(&o, "additional-prefix", name)?.filter(|s| !s.is_empty());
        let suffix = opt_str(&o, "additional-suffix", name)?.filter(|s| !s.is_empty());
        let udp = opt_bool(&o, "udp", name)?;
        let skip = opt_bool(&o, "skip-cert-verify", name)?;
        let ip = opt_enum(&o, "ip-version", &["dual", "ipv4", "ipv6", "ipv4-prefer", "ipv6-prefer"], name)?;
        let mut ov = Mapping::new();
        if let Some(v) = prefix { ov.insert("additional-prefix".into(), v.into()); }
        if let Some(v) = suffix { ov.insert("additional-suffix".into(), v.into()); }
        if let Some(v) = udp { ov.insert("udp".into(), v.into()); }
        if let Some(v) = skip { ov.insert("skip-cert-verify".into(), v.into()); }
        if let Some(v) = ip { ov.insert("ip-version".into(), v.into()); }
        if !ov.is_empty() {
            out.insert("override".into(), Value::Mapping(ov));
        }
    }
    Ok(out)
}

/// enum.dart DnsOverrideKey / NtpOverrideKey / SnifferOverrideKey / TunOverrideKey paths.
const DNS_KEYS: &[&str] = &[
    "enable", "listen", "listen-routing-mark", "use-hosts", "use-system-hosts", "ipv6",
    "ipv6-timeout", "respect-rules", "prefer-h3", "cache-algorithm", "cache-max-size",
    "enhanced-mode", "fake-ip-range", "fake-ip-range6", "fake-ip-filter", "fake-ip-filter-mode",
    "fake-ip-ttl", "default-nameserver", "nameserver-policy", "nameserver", "fallback",
    "fallback-lazy-query", "proxy-server-nameserver", "proxy-server-nameserver-policy",
    "direct-nameserver", "direct-nameserver-follow-policy", "fallback-filter.geoip",
    "fallback-filter.geoip-code", "fallback-filter.geosite", "fallback-filter.ipcidr",
    "fallback-filter.domain",
];
const NTP_KEYS: &[&str] = &["enable", "server", "port", "interval", "dialer-proxy", "write-to-system"];
const SNIFFER_KEYS: &[&str] = &[
    "enable", "override-destination", "force-dns-mapping", "parse-pure-ip", "force-domain",
    "skip-domain", "skip-src-address", "skip-dst-address", "sniff.HTTP", "sniff.TLS", "sniff.QUIC",
];
const TUN_KEYS: &[&str] = &[
    "mtu", "congestion-controller", "strict-route", "route-address", "route-exclude-address",
    "dns-hijack", "udp-timeout", "disable-icmp-forwarding", "gso", "include-interface",
    "exclude-interface", "include-uid", "exclude-uid", "exclude-src-port", "exclude-dst-port",
];

/// _knownKeys: leaves out what the keys cannot hold.
fn known_keys(section: &Value, keys: &[&str], upper_field: bool) -> Mapping {
    let parents: HashSet<&str> = keys.iter().filter_map(|k| k.split_once('.').map(|p| p.0)).collect();
    let mut known = Mapping::new();
    for (key, value) in entries(section) {
        if !parents.contains(key.as_str()) {
            if keys.contains(&key.as_str()) {
                known.insert(key.into(), value.clone());
            }
        } else if let Value::Mapping(inner) = value {
            let mut kept = Mapping::new();
            for (field, v) in inner {
                let field_text = text(field);
                let normalized = if upper_field { field_text.to_uppercase() } else { field_text };
                if keys.contains(&format!("{key}.{normalized}").as_str()) {
                    kept.insert(field.clone(), v.clone());
                }
            }
            known.insert(key.into(), Value::Mapping(kept));
        }
    }
    known
}

/// readCustomProfileImport.
pub fn read(bytes: &[u8], app: &ImportApp) -> Result<CustomProfileImport> {
    let text_input = std::str::from_utf8(bytes).map_err(|_| ImportIssue::Unreadable)?;
    let mut document: Value = serde_yaml::from_str(text_input).map_err(|_| ImportIssue::Unreadable)?;
    document.apply_merge().map_err(|_| ImportIssue::Unreadable)?;
    if !document.is_mapping() || !IMPORTED_SECTIONS.iter().any(|k| document.get(*k).is_some()) {
        return Err(ImportIssue::Unreadable);
    }
    let null = Value::Null;
    let section = |key: &str| document.get(key).unwrap_or(&null);
    let proxy_providers = import_providers(
        section("proxy-providers"),
        &app.profile_labels,
        &app.profile_sources,
        "proxies",
        true,
    );
    let rule_providers = import_providers(
        section("rule-providers"),
        &app.rule_provider_labels,
        &app.rule_provider_sources,
        "payload",
        false,
    );
    let groups: Vec<Value> = list_of(section("proxy-groups")).iter().filter(|v| v.is_mapping()).cloned().collect();
    let proxies: Vec<Value> = list_of(section("proxies")).iter().filter(|v| v.is_mapping()).cloned().collect();
    let imported = import_proxies(&proxies, &groups, &app.proxies, &app.group_names);
    let rule_sets = rule_providers.map();
    let mut rules = Vec::new();
    let mut dropped = 0;
    for item in list_of(section("rules")) {
        match import_rule(&text(item), &imported.names, &rule_sets)? {
            Some(rule) => rules.push(rule),
            None => dropped += 1,
        }
    }
    let use_names = proxy_providers.map();
    let mut proxy_groups = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        proxy_groups.push(import_group(group, &imported.imported_group_names[index], &imported.names, &use_names)?);
    }
    let mut options: Vec<(String, Mapping)> = Vec::new();
    for (key, provider) in entries(section("proxy-providers")) {
        let (Some(label), true) = (proxy_providers.get(&key), provider.is_mapping()) else {
            continue;
        };
        let definition = proxy_provider_options(&key, provider)?;
        // `!= const ProxyProviderOptions()`; an option that renders nothing adds nothing here.
        if definition.is_empty() {
            continue;
        }
        if let Some(slot) = options.iter_mut().find(|(l, _)| l == label) {
            slot.1 = definition;
        } else {
            options.push((label.clone(), definition));
        }
    }
    let mut overrides = Mapping::new();
    for (key, keys, upper) in [
        ("dns", DNS_KEYS, false),
        ("ntp", NTP_KEYS, false),
        ("sniffer", SNIFFER_KEYS, true),
        ("tun", TUN_KEYS, false),
    ] {
        if section(key).is_mapping() {
            overrides.insert(key.into(), Value::Mapping(known_keys(section(key), keys, upper)));
        }
    }
    let changed = |names: &HashMap<String, String>| -> HashMap<String, String> {
        names.iter().filter(|(k, v)| k != v).map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    let mut value = Value::Mapping(overrides);
    crate::config_proxy_references::rename_overrides(&mut value, &changed(&imported.names));
    crate::config_references::rename_rule_sets(&mut value, &changed(&rule_sets));
    let Value::Mapping(overrides) = value else { unreachable!() };
    Ok(CustomProfileImport {
        proxy_providers: proxy_providers.added,
        rule_providers: rule_providers.added,
        proxies: imported.added,
        dialers: imported.dialers,
        proxy_groups,
        rules,
        proxy_provider_options: options,
        overrides,
        dropped_sub_rules: dropped,
        rule_provider_definitions: rule_providers.definitions,
    })
}

/// Adapter for the in-profile rule sets: upstream keeps a shared provider and
/// loads its URL or content; here the custom profile holds the definition.
/// A remote set keeps its source mapping less `path`, which named a file on
/// the source machine; an inline set keeps its payload; any other local set
/// starts empty, as upstream adds a local provider with empty content.
fn rule_provider_definition(provider: &ImportedProvider, source: &Mapping) -> Mapping {
    if !provider.url.is_empty() {
        let mut map = source.clone();
        map.shift_remove("path");
        return map;
    }
    if source.get("type").and_then(Value::as_str) == Some("inline") {
        return source.clone();
    }
    let mut map = Mapping::new();
    map.insert("type".into(), "inline".into());
    map.insert(
        "behavior".into(),
        source.get("behavior").cloned().unwrap_or_else(|| "classical".into()),
    );
    if let Some(format) = source.get("format") {
        map.insert("format".into(), format.clone());
    }
    map.insert("payload".into(), Value::Sequence(vec![]));
    map
}

/// profiles.dart importCustomProfile for the custom profile file: groups,
/// rules, provider options, rule sets and override sections are replaced,
/// as upstream replaces the profile's groups, rules and overrides. The
/// shared proxies and dialers are the caller's (they live outside the file).
pub fn apply(raw: &Value, plan: &CustomProfileImport) -> Value {
    let mut y = raw.clone();
    if !y.is_mapping() {
        y = Value::Mapping(Mapping::new());
    }
    let map = y.as_mapping_mut().unwrap();
    for key in ["dns", "ntp", "sniffer", "tun", "sub-rules"] {
        map.shift_remove(key);
    }
    map.insert(
        "proxy-groups".into(),
        Value::Sequence(plan.proxy_groups.iter().cloned().map(Value::Mapping).collect()),
    );
    map.insert(
        "rules".into(),
        Value::Sequence(plan.rules.iter().cloned().map(Value::from).collect()),
    );
    map.insert(
        "proxy-providers".into(),
        Value::Mapping(
            plan.proxy_provider_options
                .iter()
                .map(|(label, options)| (label.clone().into(), Value::Mapping(options.clone())))
                .collect(),
        ),
    );
    map.insert(
        "rule-providers".into(),
        Value::Mapping(
            plan.rule_providers
                .iter()
                .map(|provider| {
                    let source = plan
                        .rule_provider_definitions
                        .iter()
                        .find(|(label, _)| *label == provider.label)
                        .map(|(_, m)| m.clone())
                        .unwrap_or_default();
                    (provider.label.clone().into(), Value::Mapping(rule_provider_definition(provider, &source)))
                })
                .collect(),
        ),
    );
    if !map.contains_key("proxies") {
        map.insert("proxies".into(), Value::Sequence(vec![]));
    }
    for (key, section) in &plan.overrides {
        map.insert(key.clone(), section.clone());
    }
    y
}

/// Whether a custom profile holds anything an import would replace
/// (custom.dart `_isEmpty`: overrides, groups, rules and dialers).
pub fn is_empty(raw: &Value, dialers: usize) -> bool {
    let empty = |key: &str| match raw.get(key) {
        None | Some(Value::Null) => true,
        Some(Value::Sequence(s)) => s.is_empty(),
        Some(Value::Mapping(m)) => m.is_empty(),
        _ => false,
    };
    dialers == 0
        && ["proxy-groups", "rules", "dns", "ntp", "sniffer", "tun", "proxy-providers", "rule-providers"]
            .iter()
            .all(|k| empty(k))
}

#[cfg(test)]
#[path = "custom_import_tests.rs"]
mod tests;
