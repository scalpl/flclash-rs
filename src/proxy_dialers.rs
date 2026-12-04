//! FlClash `views/profiles/custom/dialers.dart` (CustomProxyDialersView,
//! _ProxyDialerItem) and `providers/state/custom.dart` (_DialerGraph,
//! dialerLoop, proxyDialerIssues, appProxiesPayload): a custom profile's
//! dialer-proxy for each local proxy one of its groups names.
use serde_yaml::Value;
use std::collections::{HashMap, HashSet};

pub struct Group {
    pub name: String,
    pub kind: String,
    pub proxies: Vec<String>,
    /// _takesInEveryProxy: include-all proxies with no filter narrowing it.
    pub takes_all: bool,
}

pub fn groups(y: &Value) -> Vec<Group> {
    y["proxy-groups"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let flag = |k: &str| g[k].as_bool() == Some(true);
            let empty = |k: &str| g[k].as_str().map_or(true, str::is_empty);
            Some(Group {
                name: g["name"].as_str()?.into(),
                kind: g["type"].as_str().unwrap_or_default().into(),
                proxies: g["proxies"].as_sequence().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect(),
                takes_all: (flag("include-all") || flag("include-all-proxies"))
                    && empty("filter")
                    && empty("exclude-filter")
                    && empty("exclude-type"),
            })
        })
        .collect()
}

/// namedProxies: the local proxies a group lists, in the pool's order.
pub fn named<'a>(groups: &[Group], local: &'a [(String, String)]) -> Vec<&'a (String, String)> {
    let declared: HashSet<&str> = groups.iter().flat_map(|g| g.proxies.iter().map(String::as_str)).collect();
    local.iter().filter(|(name, _)| declared.contains(name.as_str())).collect()
}

/// dialerLoop: whether dialing `proxy` through `target` comes back to
/// `proxy`, through a group's own list, a group taking in every proxy, or
/// another listed proxy's dialer. What filters and providers pick is left to
/// the core, as upstream does.
pub fn loops(groups: &[Group], dialers: &HashMap<String, String>, proxy: &str, target: &str) -> bool {
    let declared: HashSet<&str> = groups.iter().flat_map(|g| g.proxies.iter().map(String::as_str)).collect();
    if !declared.contains(proxy) {
        return false;
    }
    if target == proxy {
        return true;
    }
    // The proxy's own dialer is the dial being checked, never a way back.
    let chained: HashMap<&str, &str> = dialers
        .iter()
        .filter(|(name, _)| declared.contains(name.as_str()) && name.as_str() != proxy)
        .map(|(name, dialer)| (name.as_str(), dialer.as_str()))
        .collect();
    let mut seen = HashSet::new();
    let mut pending = vec![target];
    while let Some(name) = pending.pop() {
        if name == proxy {
            return true;
        }
        if !seen.insert(name) {
            continue;
        }
        if let Some(dialer) = chained.get(name) {
            pending.push(dialer);
        }
        for group in groups.iter().filter(|g| g.name == name) {
            pending.extend(group.proxies.iter().map(String::as_str));
            if group.takes_all {
                pending.extend(chained.keys().copied());
                pending.push(proxy);
            }
        }
    }
    false
}

/// proxyDialerIssues (customIssueMissingDialer / customIssueDialerLoop).
pub fn issue(groups: &[Group], local: &[(String, String)], dialers: &HashMap<String, String>, proxy: &str, target: &str) -> Option<String> {
    let known = crate::configuration::RULE_TARGETS.contains(&target)
        || groups.iter().any(|g| g.name == target)
        || named(groups, local).iter().any(|(name, _)| name == target);
    if !known {
        return Some(format!("拨号代理 {target} 不存在"));
    }
    loops(groups, dialers, proxy, target)
        .then(|| format!("{proxy} 经 {target} 拨号，而 {target} 又会回到 {proxy}，形成环路"))
}

/// The page's rows: key / name = the proxy, kind = its dialer (with the
/// issue when there is one, `members` = "invalid"), providers = the dialer
/// alone, yaml = its [options] packed by [pack].
pub fn rows(y: &Value, local: &[(String, String)], dialers: &HashMap<String, String>, token: &str) -> Vec<crate::ConfigurationCustomRow> {
    let groups = groups(y);
    named(&groups, local)
        .into_iter()
        .map(|(name, _)| {
            let target = dialers.get(name).map(String::as_str).unwrap_or_default();
            let issue = if target.is_empty() { None } else { issue(&groups, local, dialers, name, target) };
            crate::ConfigurationCustomRow {
                key: name.as_str().into(),
                name: name.as_str().into(),
                kind: match &issue {
                    Some(issue) => format!("{target} · {issue}"),
                    None => target.into(),
                }
                .into(),
                members: if issue.is_some() { "invalid" } else { "" }.into(),
                providers: target.into(),
                yaml: pack(&options(y, local, dialers, name)).into(),
                token: token.into(),
                ..Default::default()
            }
        })
        .collect()
}

/// The selection sheet for `proxy`: 无, then 本地代理 and 策略组 that do not
/// lead back to it, each with its type. Rows carry `providers` = "header"
/// for a section label, `key` = the target ("" for 无), `kind` = the type.
pub fn options(y: &Value, local: &[(String, String)], dialers: &HashMap<String, String>, proxy: &str) -> Vec<crate::ConfigurationCustomRow> {
    let groups = groups(y);
    let row = |key: &str, name: &str, kind: &str, header: bool| crate::ConfigurationCustomRow {
        key: key.into(),
        name: name.into(),
        kind: kind.into(),
        providers: if header { "header" } else { "" }.into(),
        ..Default::default()
    };
    let mut out = vec![row("", "无", "", false)];
    let nodes: Vec<_> = named(&groups, local).into_iter().filter(|(name, _)| !loops(&groups, dialers, proxy, name)).collect();
    if !nodes.is_empty() {
        out.push(row("", "本地代理", "", true));
        out.extend(nodes.iter().map(|(name, kind)| row(name, name, kind, false)));
    }
    let picks: Vec<_> = groups.iter().filter(|g| !loops(&groups, dialers, proxy, &g.name)).collect();
    if !picks.is_empty() {
        out.push(row("", "策略组", "", true));
        out.extend(picks.iter().map(|g| row(&g.name, &g.name, &g.kind, false)));
    }
    out
}

/// The options as JSON rows of [key, name, kind, header], for [unpack].
pub fn pack(options: &[crate::ConfigurationCustomRow]) -> String {
    let rows: Vec<_> = options.iter().map(|r| (r.key.as_str(), r.name.as_str(), r.kind.as_str(), r.providers == "header")).collect();
    serde_json::to_string(&rows).unwrap_or_default()
}

pub fn unpack(text: &str) -> Vec<crate::ConfigurationCustomRow> {
    serde_json::from_str::<Vec<(String, String, String, bool)>>(text)
        .unwrap_or_default()
        .into_iter()
        .map(|(key, name, kind, header)| crate::ConfigurationCustomRow {
            key: key.into(),
            name: name.into(),
            kind: kind.into(),
            providers: if header { "header" } else { "" }.into(),
            ..Default::default()
        })
        .collect()
}

/// appProxiesPayload: drops a dialer that leads back to its proxy, since
/// mihomo would follow that loop on every dial.
pub fn drop_loops(config: &mut Value) {
    let groups = groups(config);
    let dialers: HashMap<String, String> = config["proxies"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["dialer-proxy"].as_str()?.to_owned())))
        .collect();
    if dialers.is_empty() {
        return;
    }
    for node in config["proxies"].as_sequence_mut().into_iter().flatten() {
        let Some(name) = node["name"].as_str().map(str::to_owned) else { continue };
        let Some(dialer) = dialers.get(&name) else { continue };
        if loops(&groups, &dialers, &name, dialer) {
            if let Some(map) = node.as_mapping_mut() {
                map.shift_remove("dialer-proxy");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(yaml: &str) -> (Value, Vec<(String, String)>) {
        let y: Value = serde_yaml::from_str(yaml).unwrap();
        let local = ["a", "b", "c", "unused"].iter().map(|n| (n.to_string(), "ss".to_string())).collect();
        (y, local)
    }

    #[test]
    fn lists_only_named_proxies_and_offers_targets_that_do_not_loop() {
        let (y, local) = setup("proxy-groups: [{name: g1, type: select, proxies: [a, b]}, {name: g2, type: url-test, proxies: [c]}]");
        let dialers = HashMap::from([("b".to_string(), "a".to_string())]);
        let rows = rows(&y, &local, &dialers, "t");
        assert_eq!(rows.iter().map(|r| r.name.to_string()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(rows[1].kind, "a");
        assert_eq!(rows[1].members, "");
        // a: itself, g1 (lists a) and b (dials through a) lead back.
        let keys: Vec<String> = options(&y, &local, &dialers, "a").iter().filter(|r| r.providers != "header").map(|r| r.key.to_string()).collect();
        assert_eq!(keys, ["", "c", "g2"]);
        let packed = unpack(&rows[0].yaml);
        assert_eq!(packed.iter().map(|r| (r.key.to_string(), r.providers.to_string())).collect::<Vec<_>>(), [
            ("".into(), "".into()), ("".into(), "header".into()), ("c".into(), "".into()), ("".into(), "header".into()), ("g2".into(), "".into()),
        ]);
    }

    #[test]
    fn reports_missing_and_looping_dialers() {
        let (y, local) = setup("proxy-groups: [{name: g1, type: select, proxies: [a, b]}, {name: all, type: select, include-all: true}]");
        let dialers = HashMap::from([
            ("a".to_string(), "g1".to_string()),
            ("b".to_string(), "gone".to_string()),
        ]);
        let rows = rows(&y, &local, &dialers, "t");
        assert_eq!(rows[0].members, "invalid");
        assert_eq!(rows[0].kind, "g1 · a 经 g1 拨号，而 g1 又会回到 a，形成环路");
        assert_eq!(rows[1].kind, "gone · 拨号代理 gone 不存在");
        let groups = groups(&y);
        // A group taking in every proxy reaches the proxy too.
        assert!(loops(&groups, &dialers, "b", "all"));
        assert!(!loops(&groups, &dialers, "b", "DIRECT"));
        // A proxy no group names never loops.
        assert!(!loops(&groups, &dialers, "unused", "unused"));
    }

    #[test]
    fn runtime_drops_only_the_looping_dialer() {
        let mut y: Value = serde_yaml::from_str(
            "proxies: [{name: a, type: ss, dialer-proxy: g1}, {name: b, type: ss, dialer-proxy: c}, {name: c, type: ss}]\nproxy-groups: [{name: g1, type: select, proxies: [a, b, c]}]",
        )
        .unwrap();
        drop_loops(&mut y);
        assert!(y["proxies"][0].get("dialer-proxy").is_none());
        assert_eq!(y["proxies"][1]["dialer-proxy"], "c");
    }
}
