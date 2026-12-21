//! general.dart HostsItem on features/form/map_edit_view.dart: the app's
//! hosts (patchClashConfig.hosts) as a list to search, select and delete,
//! add or edit one entry at a time (_MapEntryForm), quick edit as
//! `key: value` lines (showMapQuickEdit / parseMapInput) and reorder. Each
//! change is saved with the `core-hosts` tool action as JSON pairs.
use crate::AppWindow;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::BTreeSet;

/// input_limits.dart: TextInputLimits.domain and hostValue (url).
pub const KEY_MAX: usize = 512;
pub const VALUE_MAX: usize = 2048;
/// widgets/input.dart BatchInput.maxShownIssues.
const SHOWN_ISSUES: usize = 3;

pub type Entry = (String, String);

#[derive(Default)]
struct Hosts {
    entries: Vec<Entry>,
    /// mitmTakeover.hosts: the module that replaces each host.
    taken: Vec<(String, String)>,
    query: String,
    selected: BTreeSet<String>,
}

thread_local! {
    static STATE: RefCell<Hosts> = RefCell::new(Hosts::default());
}

fn unquote(value: &str) -> &str {
    let first = value.chars().next();
    if value.len() >= 2 && matches!(first, Some('"' | '\'')) && value.ends_with(first.unwrap()) {
        value[1..value.len() - 1].trim()
    } else {
        value
    }
}

/// _stripLineMarkup: a YAML `- ` marker and a trailing comma.
fn strip_markup(line: &str) -> &str {
    let mut value = line.trim();
    if let Some(rest) = value.strip_prefix("- ") {
        value = rest.trim();
    }
    if let Some(rest) = value.strip_suffix(',') {
        value = rest.trim();
    }
    value
}

/// _splitMapLine: the first whitespace splits a line (a bare `:` never
/// does), else `=`; a key may end in `:` or `=` and a value start with `=`.
fn split_line(line: &str) -> Option<Entry> {
    let (mut key, mut value) = match line.find(char::is_whitespace) {
        None => {
            let (k, v) = line.split_once('=')?;
            (k, v)
        }
        Some(i) => {
            let (k, rest) = line.split_at(i);
            let mut v = rest.trim();
            if let Some(after) = v.strip_prefix('=') {
                v = after.trim();
            } else if v.starts_with(": ") {
                v = v[1..].trim();
            }
            (k, v)
        }
    };
    if let Some(k) = key.strip_suffix(':').or_else(|| key.strip_suffix('=')) {
        key = k;
    }
    key = unquote(key.trim());
    value = unquote(value);
    (!key.is_empty() && !value.is_empty()).then(|| (key.to_string(), value.to_string()))
}

/// parseMapInput for showMapQuickEdit: the entries, or the first issues as
/// "第 N 行：…" lines.
pub fn parse_map(text: &str) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut issues = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        let line = strip_markup(line);
        if line.is_empty() {
            continue;
        }
        let message = match split_line(line) {
            None => "值不能为空".to_string(),
            Some((key, _)) if key.chars().count() > KEY_MAX => format!("键最多{KEY_MAX}个字符"),
            Some((_, value)) if value.chars().count() > VALUE_MAX => format!("值最多{VALUE_MAX}个字符"),
            Some(entry) => {
                if !entries.iter().any(|(k, _)| *k == entry.0) {
                    entries.push(entry);
                }
                continue;
            }
        };
        issues.push(format!("第 {} 行：{message}", index + 1));
    }
    if issues.is_empty() {
        Ok(entries)
    } else {
        Err(issues.into_iter().take(SHOWN_ISSUES).collect::<Vec<_>>().join("\n"))
    }
}

/// _MapEntryForm._issue: trimmed key and value, the key not taken by
/// another entry.
pub fn entry(key: &str, value: &str, entries: &[Entry], current: Option<&str>) -> Result<Entry, String> {
    let (key, value) = (key.trim(), value.trim());
    if key.is_empty() {
        return Err("键不能为空".into());
    }
    if Some(key) != current && entries.iter().any(|(k, _)| k == key) {
        return Err("键当前已存在".into());
    }
    if value.is_empty() {
        return Err("值不能为空".into());
    }
    if key.chars().count() > KEY_MAX {
        return Err(format!("键最多{KEY_MAX}个字符"));
    }
    if value.chars().count() > VALUE_MAX {
        return Err(format!("值最多{VALUE_MAX}个字符"));
    }
    Ok((key.to_string(), value.to_string()))
}

/// String.splitByMultipleSeparators: several targets become a list.
pub fn yaml_value(value: &str) -> serde_yaml::Value {
    let parts: Vec<&str> = value.split([',', ' ', ';']).filter(|p| !p.is_empty()).collect();
    if parts.len() > 1 {
        serde_yaml::Value::Sequence(parts.into_iter().map(|p| p.into()).collect())
    } else {
        value.into()
    }
}

/// task.dart: the app's hosts written over the profile's, entry by entry.
pub fn apply(yaml: &mut serde_yaml::Value, hosts: &[Entry]) {
    if hosts.is_empty() && yaml.get("hosts").is_some() {
        return;
    }
    if !yaml["hosts"].is_mapping() {
        yaml["hosts"] = serde_yaml::Mapping::new().into();
    }
    for (key, value) in hosts {
        yaml["hosts"][key.as_str()] = yaml_value(value);
    }
}

/// Concord keys.rs dns_defaults: the servers a DNS section without `nameserver` resolves with.
const CORE_NAMESERVERS: [&str; 2] = ["https://doh.pub/dns-query", "tls://223.5.5.5:853"];

/// recipe.dart _dnsAndNtpEntries (v0.9.7 38c1140, f3cf8dc): with the profile's DNS on,
/// `system://` is appended after the core defaults when the list is omitted, to an
/// explicit null or empty list as it stands, and even beside a `system://` already there.
/// It goes after the app's nameserver override and before modules, whose list replaces it.
pub fn append_system_dns(yaml: &mut serde_yaml::Value) {
    if yaml["dns"]["enable"].as_bool() != Some(true) {
        return;
    }
    let mut list: Vec<serde_yaml::Value> = match yaml["dns"].as_mapping().and_then(|dns| dns.get("nameserver")) {
        None => CORE_NAMESERVERS.iter().map(|&s| s.into()).collect(),
        Some(servers) => servers.as_sequence().cloned().unwrap_or_default(),
    };
    list.push("system://".into());
    yaml["dns"]["nameserver"] = serde_yaml::Value::Sequence(list);
}

pub fn validate(hosts: &[Entry]) -> anyhow::Result<()> {
    for (i, (key, value)) in hosts.iter().enumerate() {
        if let Err(error) = entry(key, value, &hosts[..i], None) {
            anyhow::bail!("Hosts 无效：{error}");
        }
    }
    Ok(())
}

pub fn matches(query: &str, text: &str) -> bool {
    crate::mitm_hosts_ui::matches(query, text)
}

impl Hosts {
    fn shown(&self, (key, value): &Entry) -> bool {
        matches(&self.query, key) || matches(&self.query, value)
    }

    fn apply(&mut self, kind: &str, a: &str, b: &str) -> (String, Option<Vec<Entry>>) {
        let mut save = false;
        let mut result = String::new();
        let index = |s: &str| s.parse::<usize>().ok();
        match kind {
            "search" => self.query = a.to_string(),
            "toggle" => {
                if let Some(key) = index(a).and_then(|i| self.entries.get(i)).map(|e| e.0.clone()) {
                    if !self.selected.remove(&key) {
                        self.selected.insert(key);
                    }
                }
            }
            "select-all" => {
                let visible: BTreeSet<String> = self.entries.iter().filter(|e| self.shown(e)).map(|e| e.0.clone()).collect();
                self.selected = if visible.is_subset(&self.selected) { BTreeSet::new() } else { visible };
            }
            "clear" => self.selected.clear(),
            "delete" => {
                let gone: BTreeSet<String> = self.entries.iter().filter(|e| self.shown(e) && self.selected.contains(&e.0)).map(|e| e.0.clone()).collect();
                self.entries.retain(|e| !gone.contains(&e.0));
                save = true;
            }
            // a: the index being edited, or -1; b: "key\nvalue".
            "save" => {
                let (key, value) = b.split_once('\n').unwrap_or((b, ""));
                let at = index(a).filter(|i| *i < self.entries.len());
                let current = at.map(|i| self.entries[i].0.clone());
                match entry(key, value, &self.entries, current.as_deref()) {
                    Ok(new) => {
                        match at {
                            Some(i) => {
                                let old = std::mem::replace(&mut self.entries[i], new.clone());
                                if self.selected.remove(&old.0) {
                                    self.selected.insert(new.0);
                                }
                            }
                            None => self.entries.push(new),
                        }
                        save = true;
                    }
                    Err(error) => result = error,
                }
            }
            "quick" => match parse_map(a) {
                Ok(entries) => {
                    self.entries = entries;
                    save = true;
                }
                Err(error) => result = error,
            },
            "move" => {
                let len = self.entries.len();
                if let (Some(i), Some(j)) = (index(a).filter(|i| *i < len), index(b).filter(|j| *j < len)) {
                    let entry = self.entries.remove(i);
                    self.entries.insert(j, entry);
                    save = i != j;
                }
            }
            "text" => result = self.entries.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"),
            _ => {}
        }
        let entries = &self.entries;
        self.selected.retain(|s| entries.iter().any(|e| &e.0 == s));
        (result, save.then(|| self.entries.clone()))
    }
}

fn render(window: &AppWindow, hosts: &Hosts) {
    let rows: Vec<crate::HostsRow> = hosts
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| hosts.shown(e))
        .map(|(index, (key, value))| {
            let taken = hosts.taken.iter().find(|(k, _)| k == key).map(|(_, m)| format!("\n已被模块 {m} 覆盖")).unwrap_or_default();
            crate::HostsRow {
                key: key.as_str().into(),
                value: value.as_str().into(),
                detail: format!("{value}{taken}").into(),
                index: index as i32,
                selected: hosts.selected.contains(key),
            }
        })
        .collect();
    window.set_hosts_rows(ModelRc::new(VecModel::from(rows)));
    window.set_hosts_selected(hosts.selected.len() as i32);
    window.set_hosts_count(hosts.entries.len() as i32);
}

/// The saved entries and the modules' takeover, as the snapshot carries them.
pub fn set_entries(window: &AppWindow, entries: &[Entry], taken: &[(String, String)]) {
    STATE.with(|state| {
        let mut hosts = state.borrow_mut();
        if hosts.entries == entries && hosts.taken == taken {
            return;
        }
        hosts.entries = entries.to_vec();
        hosts.taken = taken.to_vec();
        let kept: BTreeSet<String> = hosts.selected.iter().filter(|s| entries.iter().any(|e| &e.0 == *s)).cloned().collect();
        hosts.selected = kept;
        render(window, &hosts);
    });
}

pub fn install(window: &AppWindow) {
    let weak = window.as_weak();
    window.on_hosts(move |kind, a, b| {
        let Some(window) = weak.upgrade() else { return SharedString::new() };
        let (result, save) = STATE.with(|state| {
            let mut hosts = state.borrow_mut();
            let out = hosts.apply(&kind, &a, &b);
            render(&window, &hosts);
            out
        });
        if let Some(entries) = save {
            let json = serde_json::to_string(&entries).unwrap_or_default();
            window.invoke_tool_action("core-hosts".into(), json.into(), "".into(), "".into(), "".into());
        }
        result.into()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_lines_parse_as_upstream() {
        let parsed = parse_map("- a.com: 1.1.1.1,\nb.com = 2.2.2.2\nc.com=tls://1.1.1.1:853\n'd.com' \"::1\"\na.com 9.9.9.9\n\n").unwrap();
        assert_eq!(parsed, vec![
            ("a.com".into(), "1.1.1.1".into()),
            ("b.com".into(), "2.2.2.2".into()),
            ("c.com".into(), "tls://1.1.1.1:853".into()),
            ("d.com".into(), "::1".into()),
        ]);
        assert_eq!(parse_map("ok 1\nbad\nworse:\nx y\nz").unwrap_err(), "第 2 行：值不能为空\n第 3 行：值不能为空\n第 5 行：值不能为空");
    }

    #[test]
    fn entries_validate_and_values_split_into_lists() {
        let list = vec![("a.com".to_string(), "1.1.1.1".to_string())];
        assert_eq!(entry(" ", "x", &list, None), Err("键不能为空".into()));
        assert_eq!(entry("a.com", "x", &list, None), Err("键当前已存在".into()));
        assert_eq!(entry("a.com", " ", &list, Some("a.com")), Err("值不能为空".into()));
        assert_eq!(entry("b.com", " 2.2.2.2 ", &list, None), Ok(("b.com".into(), "2.2.2.2".into())));
        assert_eq!(yaml_value("1.1.1.1, 2.2.2.2;3.3.3.3"), serde_yaml::from_str::<serde_yaml::Value>("[1.1.1.1, 2.2.2.2, 3.3.3.3]").unwrap());
        let mut yaml: serde_yaml::Value = serde_yaml::from_str("hosts: {keep.com: 1.2.3.4, a.com: 0.0.0.0}\ndns: {nameserver: [1.1.1.1]}").unwrap();
        apply(&mut yaml, &list);
        assert_eq!(yaml["hosts"]["a.com"], "1.1.1.1");
        assert_eq!(yaml["hosts"]["keep.com"], "1.2.3.4");
    }

    /// task_dns_override_test.dart (v0.9.7): what appending the system resolver gives.
    #[test]
    fn the_system_resolver_follows_the_profile_dns() {
        let appended = |dns: &str| {
            let mut yaml: serde_yaml::Value = serde_yaml::from_str(&format!("dns: {dns}")).unwrap();
            append_system_dns(&mut yaml);
            yaml["dns"]["nameserver"].clone()
        };
        let list = |text: &str| serde_yaml::from_str::<serde_yaml::Value>(text).unwrap();
        assert_eq!(appended("{enable: true, nameserver: ['system://', 9.9.9.9]}"), list("['system://', 9.9.9.9, 'system://']"));
        assert_eq!(appended("{enable: true}"), list("[https://doh.pub/dns-query, 'tls://223.5.5.5:853', 'system://']"));
        assert_eq!(appended("{enable: true, nameserver: null}"), list("['system://']"));
        assert_eq!(appended("{enable: true, nameserver: []}"), list("['system://']"));
        assert_eq!(appended("{enable: false, nameserver: [1.1.1.1]}"), list("[1.1.1.1]"));
        assert_eq!(appended("{nameserver: [1.1.1.1]}"), list("[1.1.1.1]"));
    }

    #[test]
    fn the_page_edits_selects_and_saves_entries() {
        let mut hosts = Hosts { entries: vec![("a.com".into(), "1".into()), ("b.com".into(), "2".into())], ..Default::default() };
        assert_eq!(hosts.apply("save", "-1", "a.com\n3").0, "键当前已存在");
        assert_eq!(hosts.apply("save", "-1", "c.com\n3").1.unwrap().len(), 3);
        assert_eq!(hosts.apply("save", "0", "a.org\n1").1.unwrap()[0], ("a.org".to_string(), "1".to_string()));
        assert_eq!(hosts.apply("move", "2", "1").1.unwrap()[1].0, "c.com");
        hosts.apply("search", "com", "");
        hosts.apply("select-all", "", "");
        assert_eq!(hosts.selected.len(), 2);
        assert_eq!(hosts.apply("delete", "", "").1.unwrap(), vec![("a.org".to_string(), "1".to_string())]);
        assert_eq!(hosts.apply("text", "", "").0, "a.org: 1");
        assert!(hosts.apply("quick", "bad", "").1.is_none());
        assert_eq!(hosts.apply("quick", "x.com: 1\ny.com: 2", "").1.unwrap().len(), 2);
    }
}
