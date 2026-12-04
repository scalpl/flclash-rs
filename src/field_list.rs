//! custom_proxies.dart _ProxyValuesView / _ProxyEntriesView on
//! ListEditorPage: a node's list and map fields as a page of their own,
//! one entry at a time (showListEntryDialog / showMapEntryForm), quick edit
//! (showListQuickEdit / showMapQuickEdit), search, select and reorder. Each
//! change goes straight into the form, as upstream writes into the
//! customProxyProvider, so the page keeps no copy to save or discard.
//!
//! The view holds the field as the form's row text: one value a line for a
//! list, `key: value` a line for a map. Picks are row indexes.
use crate::proxy_schema::{CustomProxy, ProxyField};

/// input_limits.dart TextInputLimits.
const NAME: usize = 64;
const URL: usize = 2048;
const DOMAIN: usize = 512;
const CIDR: usize = 64;
const GEO_SITE: usize = 128;
const DNS_LISTEN: usize = 255;
const PORT_RANGE: usize = 11;
/// widgets/input.dart BatchInput.maxShownIssues.
const SHOWN_ISSUES: usize = 3;

pub type Entry = (String, String);

/// What one field's page allows: the item (or value) limit, the key limit
/// and case folding of a map, the keys other fields own, and the item check.
pub struct Spec {
    pub item_max: usize,
    pub key_max: usize,
    pub ignore_case: bool,
    pub reserved: Vec<String>,
    pub check: fn(&str) -> Option<&'static str>,
}

fn any(_: &str) -> Option<&'static str> {
    None
}

/// validateCidr.
fn cidr(value: &str) -> Option<&'static str> {
    let ok = value.trim().split_once('/').is_some_and(|(address, prefix)| match (address.parse::<std::net::IpAddr>(), prefix.parse::<u8>()) {
        (Ok(std::net::IpAddr::V4(_)), Ok(p)) => p <= 32,
        (Ok(std::net::IpAddr::V6(_)), Ok(p)) => p <= 128,
        _ => false,
    });
    (!ok).then_some("请输入 CIDR 格式的 IP 段，如 192.168.0.0/16")
}

/// validateIpMatcher: the sniffer's address lists also take geoip: and
/// rule-set: items.
fn ip_matcher(value: &str) -> Option<&'static str> {
    let lower = value.to_lowercase();
    if lower.starts_with("geoip:") || lower.starts_with("rule-set:") {
        None
    } else {
        cidr(value)
    }
}

/// validatePortRange: a port or `start-end`, each at most 65535.
fn port_range(value: &str) -> Option<&'static str> {
    let part = |p: &str| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().is_ok_and(|n| n <= 65535);
    let ok = match value.split_once('-') {
        Some((a, b)) => part(a) && part(b),
        None => part(value),
    };
    (!ok).then_some("请输入端口或范围，如 443 或 8000-9000")
}

/// `form|key`: custom_proxies.dart ProxyField.maxLength (and the EasyTier
/// rows' uri / cidr) for a node, and the ListOverrideField / _PolicyField /
/// _SniffView limits and validators of dns.dart, tun.dart and sniffer.dart.
pub fn spec(id: &str) -> Spec {
    let (form, key) = id.split_once('|').unwrap_or(("proxy", id));
    let mut spec = Spec { item_max: DOMAIN, key_max: NAME, ignore_case: false, reserved: Vec::new(), check: any };
    if form == "override" {
        match key {
            "default-nameserver" | "nameserver" | "fallback" | "proxy-server-nameserver" | "direct-nameserver" => spec.item_max = URL,
            "nameserver-policy" | "proxy-server-nameserver-policy" => (spec.key_max, spec.item_max) = (DOMAIN, URL),
            "fallback-filter.geosite" => spec.item_max = GEO_SITE,
            "fallback-filter.ipcidr" | "route-address" | "route-exclude-address" => (spec.item_max, spec.check) = (CIDR, cidr),
            "skip-src-address" | "skip-dst-address" => (spec.item_max, spec.check) = (CIDR, ip_matcher),
            "dns-hijack" => spec.item_max = DNS_LISTEN,
            k if k.starts_with("sniff.") => (spec.item_max, spec.check) = (PORT_RANGE, port_range),
            _ => {}
        }
        return spec;
    }
    spec.item_max = match key {
        "peers" | "http-opts.path" | "dns" => URL,
        "exit-nodes" | "allowed-ips" => CIDR,
        "alpn" => NAME,
        _ => DOMAIN,
    };
    spec.ignore_case = true;
    spec.reserved = reserved(key);
    spec
}

fn field(key: &str) -> Option<ProxyField> {
    ProxyField::VALUES.iter().copied().find(|f| f.path().join(".") == key)
}

/// ownedKeysOf: the map's keys that fields of their own edit.
fn reserved(key: &str) -> Vec<String> {
    field(key).map(|f| CustomProxy::owned_keys_of(f).iter().map(|k| k.to_lowercase()).collect()).unwrap_or_default()
}

pub fn values(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// The form's `key: value` lines, split at the first colon-space so a key
/// such as geosite:cn keeps its colon.
pub fn entries(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| {
            let (k, v) = line.split_once(": ").or_else(|| line.split_once(':'))?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
        })
        .collect()
}

fn join_entries(entries: &[Entry]) -> String {
    entries.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n")
}

/// The rows of either kind as (key, value); a list row has no value.
pub fn rows(kind: &str, text: &str) -> Vec<Entry> {
    if kind == "map" {
        entries(text)
    } else {
        values(text).into_iter().map(|v| (v, String::new())).collect()
    }
}

/// SearchQuery over the value, or the key and value.
pub fn visible(kind: &str, text: &str, query: &str) -> Vec<(usize, Entry)> {
    rows(kind, text)
        .into_iter()
        .enumerate()
        .filter(|(_, (k, v))| crate::mitm_hosts_ui::matches(query, &format!("{k}\n{v}")))
        .collect()
}

fn too_long(label: &str, max: usize) -> String {
    format!("{label}最多{max}个字符")
}

/// showListEntryDialog's validator (one value, within the limit, not one
/// already listed) and _MapEntryForm._issue (keys compared ignoring case,
/// with the keys other fields own).
pub fn issue(kind: &str, id: &str, text: &str, index: i32, entry_key: &str, entry_value: &str) -> String {
    let spec = spec(id);
    let current = usize::try_from(index).ok();
    if kind == "map" {
        let (k, v) = (entry_key.trim(), entry_value.trim());
        let list = entries(text);
        let own = current.and_then(|i| list.get(i)).map(|(k, _)| k.as_str());
        if k.is_empty() {
            return "键不能为空".into();
        }
        let fold = |s: &str| if spec.ignore_case { s.to_lowercase() } else { s.to_string() };
        if spec.reserved.contains(&k.to_lowercase()) || list.iter().any(|(e, _)| Some(e.as_str()) != own && fold(e) == fold(k)) {
            return "键当前已存在".into();
        }
        if k.chars().count() > spec.key_max {
            return too_long("键", spec.key_max);
        }
        if v.is_empty() {
            return "值不能为空".into();
        }
        let max = spec.item_max;
        if v.chars().count() > max {
            return too_long("值", max);
        }
        return String::new();
    }
    let list = values(text);
    let own = current.and_then(|i| list.get(i));
    let parsed = crate::mitm_hosts_ui::parse_list(entry_value);
    let max = spec.item_max;
    match parsed.as_slice() {
        [] => "值不能为空".into(),
        [value] if value.chars().count() > max => too_long("值", max),
        [value] if Some(value) != own && list.contains(value) => "值当前已存在".into(),
        [value] => (spec.check)(value).unwrap_or_default().into(),
        _ => "值只能是一项".into(),
    }
}

/// Adds (index -1) or replaces the entry at `index`; checked by `issue`.
pub fn put(kind: &str, text: &str, index: i32, entry_key: &str, entry_value: &str) -> String {
    let at = usize::try_from(index).ok();
    if kind == "map" {
        let mut list = entries(text);
        let next = (entry_key.trim().to_string(), entry_value.trim().to_string());
        match at.filter(|i| *i < list.len()) {
            Some(i) => list[i] = next,
            None => list.push(next),
        }
        return join_entries(&list);
    }
    let mut list = values(text);
    let Some(next) = crate::mitm_hosts_ui::parse_list(entry_value).into_iter().next() else {
        return text.into();
    };
    match at.filter(|i| *i < list.len()) {
        Some(i) => list[i] = next,
        None => list.push(next),
    }
    list.join("\n")
}

fn picked(picks: &str) -> Vec<usize> {
    picks.split(',').filter_map(|p| p.parse().ok()).collect()
}

fn keep(kind: &str, text: &str, mut retain: impl FnMut(usize) -> bool) -> String {
    let list: Vec<Entry> = rows(kind, text).into_iter().enumerate().filter(|(i, _)| retain(*i)).map(|(_, e)| e).collect();
    if kind == "map" {
        join_entries(&list)
    } else {
        list.into_iter().map(|(v, _)| v).collect::<Vec<_>>().join("\n")
    }
}

/// ListEditorPage._handleDelete: the selected rows the search shows.
pub fn remove(kind: &str, text: &str, picks: &str, query: &str) -> String {
    let picks = picked(picks);
    let gone: Vec<usize> = visible(kind, text, query).into_iter().map(|(i, _)| i).filter(|i| picks.contains(i)).collect();
    keep(kind, text, |i| !gone.contains(&i))
}

/// ListEditorPage._handleSelectAll over the visible rows, or none when all
/// of them are selected.
pub fn select_all(kind: &str, text: &str, picks: &str, query: &str) -> String {
    let picks = picked(picks);
    let shown: Vec<usize> = visible(kind, text, query).into_iter().map(|(i, _)| i).collect();
    if shown.iter().all(|i| picks.contains(i)) {
        String::new()
    } else {
        shown.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
    }
}

/// copyAndReorder: the row at `from` moved to `to`.
pub fn shift(kind: &str, text: &str, from: i32, to: i32) -> String {
    let mut list = rows(kind, text);
    let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
        return text.into();
    };
    if from >= list.len() || to >= list.len() || from == to {
        return text.into();
    }
    let row = list.remove(from);
    list.insert(to, row);
    if kind == "map" {
        join_entries(&list)
    } else {
        list.into_iter().map(|(v, _)| v).collect::<Vec<_>>().join("\n")
    }
}

/// showListQuickEdit / showMapQuickEdit: the field's text, or the issues
/// prefixed with "!" ("第 N 行：…", at most three; a reserved key alone).
pub fn quick(kind: &str, id: &str, input: &str) -> String {
    let spec = spec(id);
    let max = spec.item_max;
    let mut issues = Vec::new();
    if kind == "map" {
        let mut list: Vec<Entry> = Vec::new();
        let fold = |s: &str| if spec.ignore_case { s.to_lowercase() } else { s.to_string() };
        for (index, line) in input.split('\n').enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let message = match crate::hosts_ui::parse_map(line) {
                Ok(parsed) => match parsed.into_iter().next() {
                    Some((k, _)) if k.chars().count() > spec.key_max => too_long("键", spec.key_max),
                    Some((_, v)) if v.chars().count() > max => too_long("值", max),
                    Some(entry) => {
                        if spec.reserved.contains(&entry.0.to_lowercase()) {
                            return format!("!{}当前已存在", entry.0);
                        }
                        // parseMapInput(ignoreKeyCase): the first of a key stays.
                        if !list.iter().any(|(k, _)| fold(k) == fold(&entry.0)) {
                            list.push(entry);
                        }
                        continue;
                    }
                    None => continue,
                },
                Err(_) => "值不能为空".to_string(),
            };
            issues.push(format!("第 {} 行：{message}", index + 1));
        }
        if issues.is_empty() {
            return join_entries(&list);
        }
    } else {
        for (index, line) in input.split('\n').enumerate() {
            for value in crate::mitm_hosts_ui::parse_list(line) {
                let message = if value.chars().count() > max { Some(too_long("值", max)) } else { (spec.check)(&value).map(str::to_string) };
                if let Some(message) = message {
                    issues.push(format!("第 {} 行：{message}", index + 1));
                    break;
                }
            }
        }
        if issues.is_empty() {
            return crate::mitm_hosts_ui::parse_list(input).join("\n");
        }
    }
    format!("!{}", issues.into_iter().take(SHOWN_ISSUES).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_entries_follow_the_entry_dialog() {
        let text = "h2\nhttp/1.1";
        let id = "proxy|alpn";
        assert_eq!(issue("list", id, text, -1, "", "h3"), "");
        assert_eq!(issue("list", id, text, -1, "", "h2"), "值当前已存在");
        assert_eq!(issue("list", id, text, 0, "", "h2"), "", "editing keeps its own value");
        assert_eq!(issue("list", id, text, -1, "", "a, b"), "值只能是一项");
        assert_eq!(issue("list", id, text, -1, "", " "), "值不能为空");
        assert_eq!(issue("list", id, text, -1, "", &"x".repeat(65)), "值最多64个字符");
        assert_eq!(put("list", text, -1, "", " h3 "), "h2\nhttp/1.1\nh3");
        assert_eq!(put("list", text, 1, "", "h3"), "h2\nh3");
        assert_eq!(shift("list", "a\nb\nc", 0, 2), "b\nc\na");
        assert_eq!(remove("list", "a\nb\nab", "0,1", "a"), "b\nab", "a hidden pick stays");
        assert_eq!(select_all("list", "a\nb\nab", "", "a"), "0,2");
        assert_eq!(select_all("list", "a\nb\nab", "0,2", "a"), "");
        assert_eq!(quick("list", id, "- h2\nh3, h3\n"), "h2\nh3");
        assert!(quick("list", id, &"y".repeat(65)).starts_with("!第 1 行：值最多64个字符"));
    }

    #[test]
    fn map_entries_fold_case_and_keep_owned_keys_out() {
        let text = "User-Agent: x\nX-Id: 1";
        let key = "proxy|ws-opts.headers";
        assert_eq!(issue("map", key, text, -1, "Accept", "a"), "");
        assert_eq!(issue("map", key, text, -1, "user-agent", "a"), "键当前已存在");
        assert_eq!(issue("map", key, text, 0, "user-agent", "a"), "", "its own key in another case");
        // ws-opts.headers.Host is a field of its own.
        assert_eq!(issue("map", key, text, -1, "host", "a"), "键当前已存在");
        assert_eq!(issue("map", key, text, -1, "A", " "), "值不能为空");
        assert_eq!(issue("map", key, text, -1, " ", "a"), "键不能为空");
        assert_eq!(put("map", text, 1, "X-Id", "2"), "User-Agent: x\nX-Id: 2");
        assert_eq!(remove("map", text, "1", ""), "User-Agent: x");
        assert_eq!(visible("map", text, "id 1").len(), 1, "searches the key and the value");
        assert_eq!(quick("map", key, "A: 1\na: 2\nB=3"), "A: 1\nB: 3");
        assert_eq!(quick("map", key, "Host: x"), "!Host当前已存在");
        assert!(quick("map", key, "lonely").starts_with("!第 1 行：值不能为空"));
    }

    #[test]
    fn override_fields_check_their_items() {
        assert_eq!(issue("list", "override|route-address", "", -1, "", "10.0.0.0/8"), "");
        assert_eq!(issue("list", "override|route-address", "", -1, "", "10.0.0.0"), "请输入 CIDR 格式的 IP 段，如 192.168.0.0/16");
        assert_eq!(issue("list", "override|skip-dst-address", "", -1, "", "geoip:cn"), "");
        assert_eq!(issue("list", "override|sniff.HTTP", "", -1, "", "8000-9000"), "");
        assert_eq!(issue("list", "override|sniff.HTTP", "", -1, "", "70000"), "请输入端口或范围，如 443 或 8000-9000");
        assert!(quick("list", "override|sniff.TLS", "443\nx").starts_with("!第 2 行：请输入端口"));
        // dns.dart _PolicyField: a key such as geosite:cn keeps its colon,
        // and keys compare as written.
        let policy = "geosite:cn: 223.5.5.5";
        assert_eq!(entries(policy), [("geosite:cn".to_string(), "223.5.5.5".to_string())]);
        assert_eq!(issue("map", "override|nameserver-policy", policy, -1, "GEOSITE:CN", "1.1.1.1"), "");
        assert_eq!(issue("map", "override|nameserver-policy", policy, -1, "geosite:cn", "1.1.1.1"), "键当前已存在");
        assert_eq!(quick("map", "override|nameserver-policy", "geosite:cn: tls://1.1.1.1:853"), "geosite:cn: tls://1.1.1.1:853");
    }
}
