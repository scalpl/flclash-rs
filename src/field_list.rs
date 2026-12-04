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
/// widgets/input.dart BatchInput.maxShownIssues.
const SHOWN_ISSUES: usize = 3;

pub type Entry = (String, String);

/// ProxyField.maxLength for the list fields, and the EasyTier rows'
/// TextInputLimits.uri / cidr.
pub fn item_max(key: &str) -> usize {
    match key {
        "peers" | "http-opts.path" | "dns" => URL,
        "exit-nodes" | "allowed-ips" => CIDR,
        "alpn" => NAME,
        _ => DOMAIN,
    }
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

pub fn entries(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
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
pub fn issue(kind: &str, key: &str, text: &str, index: i32, entry_key: &str, entry_value: &str) -> String {
    let current = usize::try_from(index).ok();
    if kind == "map" {
        let (k, v) = (entry_key.trim(), entry_value.trim());
        let list = entries(text);
        let own = current.and_then(|i| list.get(i)).map(|(k, _)| k.as_str());
        if k.is_empty() {
            return "键不能为空".into();
        }
        let fold = k.to_lowercase();
        if reserved(key).contains(&fold) || list.iter().any(|(e, _)| Some(e.as_str()) != own && e.to_lowercase() == fold) {
            return "键当前已存在".into();
        }
        if k.chars().count() > NAME {
            return too_long("键", NAME);
        }
        if v.is_empty() {
            return "值不能为空".into();
        }
        let max = item_max(key);
        if v.chars().count() > max {
            return too_long("值", max);
        }
        return String::new();
    }
    let list = values(text);
    let own = current.and_then(|i| list.get(i));
    let parsed = crate::mitm_hosts_ui::parse_list(entry_value);
    let max = item_max(key);
    match parsed.as_slice() {
        [] => "值不能为空".into(),
        [value] if value.chars().count() > max => too_long("值", max),
        [value] if Some(value) != own && list.contains(value) => "值当前已存在".into(),
        [_] => String::new(),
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
pub fn quick(kind: &str, key: &str, input: &str) -> String {
    let max = item_max(key);
    let mut issues = Vec::new();
    if kind == "map" {
        let mut list: Vec<Entry> = Vec::new();
        let reserved = reserved(key);
        for (index, line) in input.split('\n').enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let message = match crate::hosts_ui::parse_map(line) {
                Ok(parsed) => match parsed.into_iter().next() {
                    Some((k, _)) if k.chars().count() > NAME => too_long("键", NAME),
                    Some((_, v)) if v.chars().count() > max => too_long("值", max),
                    Some(entry) => {
                        if reserved.contains(&entry.0.to_lowercase()) {
                            return format!("!{}当前已存在", entry.0);
                        }
                        // parseMapInput(ignoreKeyCase): the first of a key stays.
                        if !list.iter().any(|(k, _)| k.to_lowercase() == entry.0.to_lowercase()) {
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
            if crate::mitm_hosts_ui::parse_list(line).iter().any(|v| v.chars().count() > max) {
                issues.push(format!("第 {} 行：{}", index + 1, too_long("值", max)));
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
        assert_eq!(issue("list", "alpn", text, -1, "", "h3"), "");
        assert_eq!(issue("list", "alpn", text, -1, "", "h2"), "值当前已存在");
        assert_eq!(issue("list", "alpn", text, 0, "", "h2"), "", "editing keeps its own value");
        assert_eq!(issue("list", "alpn", text, -1, "", "a, b"), "值只能是一项");
        assert_eq!(issue("list", "alpn", text, -1, "", " "), "值不能为空");
        assert_eq!(issue("list", "alpn", text, -1, "", &"x".repeat(65)), "值最多64个字符");
        assert_eq!(put("list", text, -1, "", " h3 "), "h2\nhttp/1.1\nh3");
        assert_eq!(put("list", text, 1, "", "h3"), "h2\nh3");
        assert_eq!(shift("list", "a\nb\nc", 0, 2), "b\nc\na");
        assert_eq!(remove("list", "a\nb\nab", "0,1", "a"), "b\nab", "a hidden pick stays");
        assert_eq!(select_all("list", "a\nb\nab", "", "a"), "0,2");
        assert_eq!(select_all("list", "a\nb\nab", "0,2", "a"), "");
        assert_eq!(quick("list", "alpn", "- h2\nh3, h3\n"), "h2\nh3");
        assert!(quick("list", "alpn", &"y".repeat(65)).starts_with("!第 1 行：值最多64个字符"));
    }

    #[test]
    fn map_entries_fold_case_and_keep_owned_keys_out() {
        let text = "User-Agent: x\nX-Id: 1";
        let key = "ws-opts.headers";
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
}
