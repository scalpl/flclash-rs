//! profiles/actions/profiles.dart proxyUsers / groupsInUse, not cascade deletion.
use crate::store::{Profile, Store};
use anyhow::{Context, Result};
use serde_yaml::Value;

fn server_used(text: &str, name: &str) -> bool {
    crate::config_proxy_references::dns_proxies(text)
        .iter()
        .any(|p| p == name)
}
pub fn in_use(
    y: &Value,
    profile: &Profile,
    name: &str,
    excluded_group: Option<usize>,
) -> Result<bool> {
    for (i, group) in y["proxy-groups"]
        .as_sequence()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if Some(i) == excluded_group {
            continue;
        }
        if group["default-selected"].as_str() == Some(name)
            || group["proxies"]
                .as_sequence()
                .into_iter()
                .flatten()
                .any(|p| p.as_str() == Some(name))
        {
            return Ok(true);
        }
    }
    for rule in y["rules"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let rule = crate::configuration::Rule::parse(rule)?;
        if rule.action != "SUB-RULE" && rule.target == name {
            return Ok(true);
        }
    }
    // Authorized sub-rules extension; upstream custom profiles have none.
    if crate::custom_sub_rules::targets(y, name)? {
        return Ok(true);
    }
    if profile.proxy_dialers.values().any(|v| v == name)
        || y["proxies"]
            .as_sequence()
            .into_iter()
            .flatten()
            .any(|p| p["dialer-proxy"].as_str() == Some(name))
        || y["ntp"]["dialer-proxy"].as_str() == Some(name)
    {
        return Ok(true);
    }
    let dns = &y["dns"];
    for key in [
        "nameserver",
        "default-nameserver",
        "fallback",
        "proxy-server-nameserver",
        "direct-nameserver",
    ] {
        if dns[key]
            .as_sequence()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|s| server_used(s, name))
        {
            return Ok(true);
        }
    }
    for key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
        for value in dns[key].as_mapping().into_iter().flat_map(|m| m.values()) {
            let servers: Vec<&str> = match value {
                Value::String(text) => {
                    let parts: Vec<_> = text
                        .split([',', ' ', ';'])
                        .filter(|p| !p.is_empty())
                        .collect();
                    if parts.len() > 1 {
                        parts
                    } else {
                        vec![text]
                    }
                }
                Value::Sequence(list) => list.iter().filter_map(Value::as_str).collect(),
                _ => vec![],
            };
            if servers.iter().any(|s| server_used(s, name)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
pub fn delete_message(
    store: &Store,
    current: &str,
    section: &str,
    key: &str,
    raw: &[u8],
) -> Result<String> {
    let y: Value = serde_yaml::from_slice(raw)?;
    let item = crate::custom_profiles::items(raw, section)?
        .into_iter()
        .find(|(k, _, _)| k == key)
        .context("项目已不存在，请重新打开")?;
    let name = &item.1;
    let profiles = store.profiles()?;
    if section == "sub-rules" && crate::custom_sub_rules::sub_rule_in_use(&y, name)? {
        return Ok(format!(
            "{name} 仍被当前配置的 SUB-RULE 规则使用，删除后这些规则会失效。确定删除吗？"
        ));
    }
    if matches!(section, "rule-providers" | "proxy-providers") && provider_in_use(&y, section, name)
    {
        let profile = profiles
            .iter()
            .find(|p| p.id == current)
            .context("配置不存在")?;
        return Ok(format!(
            "{name} 仍被 {} 使用，删除后这些配置会异常。确定删除吗？",
            profile.name
        ));
    }
    if section == "proxy-groups" {
        let profile = profiles
            .iter()
            .find(|p| p.id == current)
            .context("配置不存在")?;
        if in_use(&y, profile, name, Some(key.parse()?))? {
            return Ok(format!("{name} 仍被当前配置的规则、策略组、拨号代理、DNS 或 NTP 引用，删除后这些引用会失效。确定删除吗？"));
        }
    } else if section == "proxies" {
        let mut users = Vec::new();
        for profile in profiles.iter().filter(|p| p.custom) {
            let source = if profile.id == current {
                y.clone()
            } else {
                serde_yaml::from_slice(&crate::profile_ops::raw(store, &profile.id)?)?
            };
            if crate::config_proxy_references::can_rename_node(&source, name, name)
                && in_use(&source, profile, name, None)?
            {
                users.push(profile.name.clone());
            }
        }
        if !users.is_empty() {
            return Ok(format!(
                "{name} 仍被 {} 使用，删除后这些配置会异常。确定删除吗？",
                users.join(", ")
            ));
        }
    }
    Ok(format!("确定删除 {name}？"))
}
fn provider_in_use(y: &Value, section: &str, name: &str) -> bool {
    match section {
        "rule-providers" => {
            crate::config_references::rule_sets(y).contains(name)
                || crate::custom_sub_rules::rule_sets(y).contains(name)
        }
        "proxy-providers" => y["proxy-groups"]
            .as_sequence()
            .into_iter()
            .flatten()
            .any(|g| {
                g["use"]
                    .as_sequence()
                    .into_iter()
                    .flatten()
                    .any(|v| v.as_str() == Some(name))
            }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_users_do_not_confuse_group_members_or_policy_values() {
        let value: Value = serde_yaml::from_str("proxy-groups: [{name: G, use: [Pool], proxies: [Member]}]\nrules: ['NOT,((RULE-SET,Rules)),G']\ndns: {nameserver-policy: {'rule-set:DnsRules': 'rule-set:ServerValue'}}").unwrap();
        assert!(provider_in_use(&value, "proxy-providers", "Pool"));
        assert!(!provider_in_use(&value, "proxy-providers", "Member"));
        assert!(provider_in_use(&value, "rule-providers", "Rules"));
        assert!(provider_in_use(&value, "rule-providers", "DnsRules"));
        assert!(!provider_in_use(&value, "rule-providers", "ServerValue"));
        let sub: Value =
            serde_yaml::from_str("sub-rules: {child: ['AND,((RULE-SET,Inner),(NETWORK,TCP)),x']}")
                .unwrap();
        assert!(provider_in_use(&sub, "rule-providers", "Inner"));
    }
    #[test]
    fn effective_dns_fragment_and_proxy_hosts_follow_upstream() {
        use crate::config_proxy_references::dns_proxies;
        assert_eq!(dns_proxies("tls://1#old&ecs=old&last"), vec!["last"]);
        assert_eq!(dns_proxies("1#old&"), Vec::<String>::new());
        assert_eq!(dns_proxies("1#first%26last"), vec!["last"]);
        assert_eq!(
            dns_proxies("ts://Tail%201/path#Out%201"),
            vec!["Tail 1", "Out 1"]
        );
        assert_eq!(dns_proxies("EasyTier://net/path"), vec!["net"]);
    }
    #[test]
    fn excludes_own_group_and_nonreferences_but_reads_every_upstream_site() {
        let p = Profile::default();
        let own: Value =
            serde_yaml::from_str("proxy-groups: [{name: x, proxies: [x], default-selected: x}]")
                .unwrap();
        assert!(!in_use(&own, &p, "x", Some(0)).unwrap());
        let no: Value = serde_yaml::from_str("proxy-groups: [{name: G, empty-fallback: x, use: [x]}]\nrules: ['SUB-RULE,(NETWORK,TCP),x']\ndns: {nameserver: ['https://x/path#x&last'], nameserver-policy: {x: '1'}}\nunknown: x").unwrap();
        assert!(!in_use(&no, &p, "x", None).unwrap());
        for yaml in [
            "proxy-groups: [{name: G, proxies: [x]}]",
            "proxy-groups: [{name: G, default-selected: x}]",
            "rules: ['AND,((NETWORK,TCP),(DST-PORT,80)),x']",
            "proxies: [{name: a, dialer-proxy: x}]",
            "ntp: {dialer-proxy: x}",
            "sub-rules: {child: ['DOMAIN,a.invalid,x']}",
            "dns: {nameserver-policy: {a: '1; 2#x'}}",
            "dns: {proxy-server-nameserver-policy: {a: ['1', '2#x']}}",
        ] {
            assert!(
                in_use(&serde_yaml::from_str(yaml).unwrap(), &p, "x", None).unwrap(),
                "{yaml}"
            );
        }
        for key in [
            "nameserver",
            "fallback",
            "default-nameserver",
            "proxy-server-nameserver",
            "direct-nameserver",
        ] {
            let yaml = format!("dns: {{{key}: ['1#x']}}");
            assert!(in_use(&serde_yaml::from_str(&yaml).unwrap(), &p, "x", None).unwrap());
        }
        let mut p = p;
        p.proxy_dialers.insert("a".into(), "x".into());
        assert!(in_use(&Value::Null, &p, "x", None).unwrap());
    }
}
