//! Custom profile quick editors, following profiles/custom/* quick-edit paths.
pub fn row(code: &str) -> Result<crate::ConfigurationCustomRow> {
    let y: serde_yaml::Value = serde_yaml::from_str(code)?;
    let lines = |key: &str| {
        y[key]
            .as_sequence()
            .into_iter()
            .flatten()
            .filter_map(serde_yaml::Value::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(crate::ConfigurationCustomRow {
        name: y["name"].as_str().unwrap_or("").into(),
        kind: y["type"].as_str().unwrap_or("").into(),
        members: lines("proxies").into(),
        providers: lines("use").into(),
        yaml: code.into(),
        ..Default::default()
    })
}
pub fn view(raw: &[u8], section: &str) -> Result<Vec<crate::ConfigurationCustomRow>> {
    let token = token(raw);
    items(raw, section)?
        .into_iter()
        .map(|(key, name, code)| {
            let mut item = row(&code)?;
            item.key = key.into();
            item.name = name.into();
            item.token = token.as_str().into();
            let y: Value = serde_yaml::from_str(&code)?;
            if section == "rules" {
                if let Some(s) = y.as_str() {
                    item.yaml = s.into();
                    let action = s.split(',').next().unwrap_or_default();
                    item.search = format!("{action}
{s}").to_lowercase().into();
                }
            } else if section == "proxies" {
                let server = y["server"].as_str().map(str::to_owned).or_else(|| y["server"].as_u64().map(|n| n.to_string()));
                let fields = [Some(item.name.to_string()), Some(item.kind.to_string()), server];
                item.search = fields.into_iter().flatten().collect::<Vec<_>>().join("
").to_lowercase().into();
            }
            Ok(item)
        })
        .collect()
}
use anyhow::{bail, Context, Result};
use serde_yaml::Value;
use std::hash::{Hash, Hasher};
pub const SECTIONS: &[&str] = &[
    "proxy-groups",
    "proxies",
    "rules",
    "providers",
    "dialers",
    "ntp",
    "sniffer",
    "dns",
    "tun",
    // custom.dart _MoreSectionsView: rows that open the four above, no list.
    "more",
];
/// A settings section (custom.dart _MoreSectionsView: NTP, sniffer) as one
/// row, its YAML and a summary.
pub fn override_rows(raw: &[u8], section: &str) -> Result<Vec<crate::ConfigurationCustomRow>> {
    let spec = crate::override_form::spec(section).context("未知设置分类")?;
    let y = crate::store::validate_profile(raw)?;
    let yaml = match y.get(section) {
        Some(Value::Mapping(m)) if !m.is_empty() => serde_yaml::to_string(&Value::Mapping(m.clone()))?,
        _ => String::new(),
    };
    Ok(vec![crate::ConfigurationCustomRow {
        key: section.into(),
        name: spec.title.into(),
        kind: crate::override_form::OverrideForm::summary(spec, &yaml).into(),
        yaml: yaml.into(),
        token: token(raw).into(),
        ..Default::default()
    }])
}
/// The page's section, removed when nothing is set.
pub fn save_section(raw: &[u8], section: &str, yaml: &str) -> Result<Vec<u8>> {
    let mut y = crate::store::validate_profile(raw)?;
    let value: Value = if yaml.trim().is_empty() { Value::Null } else { serde_yaml::from_str(yaml)? };
    let map = y.as_mapping_mut().context("配置不是 YAML 对象")?;
    match value {
        Value::Mapping(m) if !m.is_empty() => {
            map.insert(section.into(), Value::Mapping(m));
        }
        Value::Mapping(_) | Value::Null => {
            map.shift_remove(section);
        }
        _ => bail!("设置需要 YAML 对象"),
    }
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
/// providers.dart CustomProvidersView: the proxy providers the groups `use`
/// (subscriptions, or a provider the profile defines itself) and the rule
/// sets the profile references, each marked invalid when nothing provides
/// it. Rows carry `providers` = "header" | "proxy" | "rule", `members` =
/// "invalid" and the stored options entry in `yaml`.
pub fn provider_rows(
    raw: &[u8],
    profiles: &[crate::store::Profile],
    rule_sets: &[crate::rule_sets::RuleProvider],
    home: &std::path::Path,
) -> Result<Vec<crate::ConfigurationCustomRow>> {
    let y = crate::store::validate_profile(raw)?;
    let token = token(raw);
    let mut proxy = Vec::<String>::new();
    for group in y["proxy-groups"].as_sequence().into_iter().flatten() {
        for name in group["use"].as_sequence().into_iter().flatten().filter_map(Value::as_str) {
            if !proxy.iter().any(|p| p == name) {
                proxy.push(name.into());
            }
        }
    }
    let mut rule: Vec<String> = crate::config_references::rule_sets(&y).into_iter().collect();
    rule.sort();
    let row = |key: String, name: &str, kind: String, providers: &str, invalid: bool, yaml: String| crate::ConfigurationCustomRow {
        key: key.into(),
        name: name.into(),
        yaml: yaml.into(),
        token: token.as_str().into(),
        kind: kind.into(),
        members: if invalid { "invalid" } else { "" }.into(),
        providers: providers.into(),
        search: Default::default(),
    };
    let mut rows = Vec::new();
    if !proxy.is_empty() {
        rows.push(row("header:proxy".into(), "代理", String::new(), "header", false, String::new()));
    }
    for name in &proxy {
        let own = y["proxy-providers"].get(name.as_str()).filter(|d| d.get("type").is_some()).is_some();
        let subscription = profiles.iter().find(|p| !p.custom && p.name == *name);
        let entry = y["proxy-providers"].get(name.as_str()).cloned().unwrap_or(Value::Null);
        let yaml = if entry.is_null() { String::new() } else { serde_yaml::to_string(&entry)? };
        let (kind, invalid) = match subscription {
            Some(p) => (format!("订阅 · {}", p.last_update.map(crate::rule_sets::ago).unwrap_or_else(|| "未更新".into())), false),
            None if own => ("配置内定义".into(), false),
            None => (format!("{name} 是一个无效的代理集"), true),
        };
        rows.push(row(format!("proxy:{name}"), name, kind, "proxy", invalid, yaml));
    }
    if !rule.is_empty() {
        rows.push(row("header:rule".into(), "规则", String::new(), "header", false, String::new()));
    }
    for name in &rule {
        let own = y["rule-providers"].get(name.as_str()).is_some();
        let (kind, invalid) = match rule_sets.iter().find(|p| p.label == *name) {
            Some(set) => (
                format!("规则集合 · {}", crate::rule_sets::updated(set, home).map(crate::rule_sets::ago).unwrap_or_else(|| "未下载".into())),
                false,
            ),
            None if own => ("配置内定义".into(), false),
            None => (format!("{name} 不是有效的规则集"), true),
        };
        rows.push(row(format!("rule:{name}"), name, kind, "rule", invalid, String::new()));
    }
    Ok(rows)
}
/// _ProxyProviderItem._handleSave: the options entry under the provider's
/// name, removed when nothing is left in it.
pub fn save_provider_options(raw: &[u8], name: &str, entry: &str) -> Result<Vec<u8>> {
    let mut y: Value = serde_yaml::from_slice(raw)?;
    let entry: Value = serde_yaml::from_str(entry)?;
    let entry = match entry {
        Value::Mapping(m) => m,
        Value::Null => serde_yaml::Mapping::new(),
        _ => bail!("代理集合选项需要 YAML 对象"),
    };
    if !y["proxy-providers"].is_mapping() {
        y["proxy-providers"] = serde_yaml::Mapping::new().into();
    }
    let map = y["proxy-providers"].as_mapping_mut().unwrap();
    if entry.is_empty() {
        map.shift_remove(name);
    } else {
        map.insert(name.into(), Value::Mapping(entry));
    }
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
pub fn token(raw: &[u8]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    raw.hash(&mut h);
    format!("{:016x}", h.finish())
}
pub fn items(raw: &[u8], section: &str) -> Result<Vec<(String, String, String)>> {
    let y = crate::store::validate_profile(raw)?;
    let mut items = Vec::new();
    if let Some(rows) = y[section].as_sequence() {
        for (i, value) in rows.iter().enumerate() {
            items.push((
                i.to_string(),
                value["name"]
                    .as_str()
                    .or_else(|| value.as_str())
                    .unwrap_or("未命名")
                    .into(),
                serde_yaml::to_string(value)?,
            ));
        }
    }
    if let Some(rows) = y[section].as_mapping() {
        for (key, value) in rows {
            let key = key.as_str().context("资源名称必须为文本")?;
            items.push((key.into(), key.into(), serde_yaml::to_string(value)?));
        }
    }
    Ok(items)
}
/// ProfileRules.putAll (presets go first) and setAll (quick edit).
pub fn put_rules(raw: &[u8], lines: Vec<String>, replace: bool) -> Result<Vec<u8>> {
    let mut y = crate::store::validate_profile(raw)?;
    let mut rules: Vec<Value> = lines.into_iter().map(Value::from).collect();
    if !replace {
        rules.extend(y["rules"].as_sequence().cloned().unwrap_or_default());
    }
    y["rules"] = Value::Sequence(rules);
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
/// CustomRulesView._handleDuplicate: a copy right after the rule.
pub fn duplicate_rule(raw: &[u8], index: usize) -> Result<Vec<u8>> {
    let mut y = crate::store::validate_profile(raw)?;
    let rules = y["rules"].as_sequence_mut().context("配置分类不是列表")?;
    let rule = rules.get(index).cloned().context("项目已变化，请重新打开")?;
    rules.insert(index + 1, rule);
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
/// delAll: removes the listed rows of a list section at once.
pub fn delete_all(raw: &[u8], section: &str, keys: &[&str]) -> Result<Vec<u8>> {
    if !matches!(section, "proxies" | "proxy-groups" | "rules") {
        bail!("未知自定义配置分类");
    }
    let mut y = crate::store::validate_profile(raw)?;
    let rows = y[section].as_sequence_mut().context("配置分类不是列表")?;
    let mut indices = keys
        .iter()
        .map(|k| k.parse::<usize>().context("无效项目位置"))
        .collect::<Result<Vec<_>>>()?;
    indices.sort_unstable();
    indices.dedup();
    if indices.last().is_some_and(|&i| i >= rows.len()) {
        bail!("项目已变化，请重新打开");
    }
    for i in indices.into_iter().rev() {
        rows.remove(i);
    }
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
/// groups.dart _handleDuplicate: a copy named by copiedProxyName right after
/// the group.
pub fn duplicate_group(raw: &[u8], index: usize) -> Result<Vec<u8>> {
    let mut y = crate::store::validate_profile(raw)?;
    // reservedProxyNames, the proxies and the groups.
    let mut taken: std::collections::HashSet<String> =
        ["DIRECT", "REJECT", "REJECT-DROP", "COMPATIBLE", "PASS", "PASS-RULE"]
            .into_iter()
            .map(String::from)
            .collect();
    for section in ["proxies", "proxy-groups"] {
        for row in y[section].as_sequence().into_iter().flatten() {
            if let Some(name) = row["name"].as_str() {
                taken.insert(name.into());
            }
        }
    }
    let groups = y["proxy-groups"].as_sequence_mut().context("配置分类不是列表")?;
    let mut copy = groups.get(index).cloned().context("项目已变化，请重新打开")?;
    let name = copy["name"].as_str().unwrap_or_default().to_string();
    copy["name"] = copied_proxy_name(&name, &mut taken).into();
    groups.insert(index + 1, copy);
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
/// providers/state/custom.dart copiedProxyName: `base-01`, `base-02`, ...
/// after dropping a `-NN` suffix.
fn copied_proxy_name(name: &str, taken: &mut std::collections::HashSet<String>) -> String {
    let base = match name.rfind('-') {
        Some(i) if name.len() - i > 2 && name[i + 1..].bytes().all(|b| b.is_ascii_digit()) => &name[..i],
        _ => name,
    };
    let mut index = 1;
    loop {
        let candidate = format!("{base}-{index:02}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        index += 1;
    }
}
pub fn edit(raw: &[u8], section: &str, key: &str, text: Option<&str>) -> Result<Vec<u8>> {
    if !SECTIONS.contains(&section) {
        bail!("未知自定义配置分类");
    }
    let mut y = crate::store::validate_profile(raw)?;
    if matches!(section, "proxies" | "proxy-groups" | "rules") {
        if y.get(section).is_none() {
            y[section] = Value::Sequence(Vec::new());
        }
        let rows = y[section].as_sequence_mut().context("配置分类不是列表")?;
        let index = if key.is_empty() {
            None
        } else {
            Some(key.parse::<usize>().context("无效项目位置")?)
        };
        if index.is_some_and(|i| i >= rows.len()) {
            bail!("项目已变化，请重新打开");
        }
        let mut rename = None;
        if let Some(text) = text {
            let value = if section == "rules" {
                crate::configuration::Rule::parse(text.trim())?.raw().into()
            } else {
                let value: Value = serde_yaml::from_str(text)?;
                let name = value["name"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .context("名称不能为空")?;
                if rows
                    .iter()
                    .enumerate()
                    .any(|(i, r)| Some(i) != index && r["name"].as_str() == Some(name))
                {
                    bail!("名称重复");
                }
                if let Some(old) = index.and_then(|i| rows[i]["name"].as_str()) {
                    if old != name {
                        rename = Some((old.to_string(), name.to_string()));
                    }
                }
                value
            };
            if let Some(i) = index {
                rows[i] = value;
            } else {
                rows.push(value);
            }
        } else if let Some(i) = index {
            rows.remove(i);
        } else {
            bail!("项目不存在");
        }
        if let Some((old, new)) = rename {
            if section == "proxy-groups" || crate::config_proxy_references::can_rename_node(&y, &old, &new) {
                rename_target(&mut y, &old, &new)?;
            }
        }
    } else {
        if key.trim().is_empty() {
            bail!("资源名称不能为空");
        }
        if y.get(section).is_none() {
            y[section] = serde_yaml::Mapping::new().into();
        }
        let rows = y[section].as_mapping_mut().context("配置分类不是对象")?;
        if let Some(text) = text {
            let value: Value = serde_yaml::from_str(text)?;
            if !value.is_mapping() {
                bail!("集合定义必须为 YAML 对象");
            }
            rows.insert(key.into(), value);
        } else {
            rows.shift_remove(Value::String(key.into()));
        }
    }
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
pub fn rename_target(y: &mut Value, old: &str, new: &str) -> Result<()> {
    crate::config_proxy_references::rename_overrides(y, &std::collections::HashMap::from([(old.into(), new.into())]));
    if let Some(groups) = y["proxy-groups"].as_sequence_mut() {
        for group in groups {
            if let Some(members) = group["proxies"].as_sequence_mut() {
                for member in members {
                    if member.as_str() == Some(old) {
                        *member = new.into();
                    }
                }
            }
        }
    }
    if let Some(proxies) = y["proxies"].as_sequence_mut() {
        for p in proxies {
            if p["dialer-proxy"].as_str() == Some(old) {
                p["dialer-proxy"] = new.into();
            }
        }
    }
    if let Some(rules) = y["rules"].as_sequence_mut() {
        for rule in rules {
            if let Some(raw) = rule.as_str() {
                let mut r = crate::configuration::Rule::parse(raw)?;
                if r.action != "SUB-RULE" && r.target == old {
                    r.target = new.into();
                    *rule = r.raw().into();
                }
            }
        }
    }
    Ok(())
}
pub fn rename_targets(
    y: &mut Value,
    names: &std::collections::HashMap<String, String>,
) -> Result<()> {
    crate::config_proxy_references::rename_overrides(y, names);
    if let Some(groups) = y["proxy-groups"].as_sequence_mut() {
        for group in groups {
            if let Some(members) = group["proxies"].as_sequence_mut() {
                for member in members {
                    if let Some(new) = member.as_str().and_then(|s| names.get(s)) {
                        *member = new.as_str().into();
                    }
                }
            }
        }
    }
    if let Some(nodes) = y["proxies"].as_sequence_mut() {
        for node in nodes {
            for key in ["name", "dialer-proxy"] {
                if let Some(new) = node[key].as_str().and_then(|s| names.get(s)) {
                    node[key] = new.as_str().into();
                }
            }
        }
    }
    if let Some(rules) = y["rules"].as_sequence_mut() {
        for rule in rules {
            if let Some(raw) = rule.as_str() {
                let mut r = crate::configuration::Rule::parse(raw)?;
                if r.action != "SUB-RULE" {
                    if let Some(new) = names.get(&r.target) {
                        r.target = new.clone();
                        *rule = r.raw().into();
                    }
                }
            }
        }
    }
    Ok(())
}
pub fn move_item(raw: &[u8], section: &str, from: usize, to: usize) -> Result<Vec<u8>> {
    if !matches!(section, "proxies" | "proxy-groups" | "rules") {
        bail!("此分类不支持列表排序");
    }
    let mut y = crate::store::validate_profile(raw)?;
    let rows = y[section].as_sequence_mut().context("分类不是列表")?;
    if from >= rows.len() || to >= rows.len() {
        bail!("排序位置越界");
    }
    let value = rows.remove(from);
    rows.insert(to, value);
    Ok(serde_yaml::to_string(&y)?.into_bytes())
}
pub fn inject_profiles(
    y: &mut Value,
    profiles: &[crate::store::Profile],
    home: &std::path::Path,
) -> Result<()> {
    let used: Vec<String> = y["proxy-groups"]
        .as_sequence()
        .into_iter()
        .flatten()
        .flat_map(|g| g["use"].as_sequence().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for profile in profiles
        .iter()
        .filter(|p| !p.custom && used.contains(&p.name))
    {
        if !y["proxy-providers"].is_mapping() {
            y["proxy-providers"] = serde_yaml::Mapping::new().into();
        }
        let path = std::path::absolute(home.join(format!("profiles/{}.yaml", profile.id)))?;
        let mut definition = serde_yaml::Mapping::new();
        definition.insert("type".into(), "file".into());
        definition.insert(
            "path".into(),
            path.to_string_lossy().replace('\\', "/").into(),
        );
        if let Some(old) = y["proxy-providers"][&profile.name].as_mapping() {
            for key in [
                "filter",
                "exclude-filter",
                "exclude-type",
                "override",
                "health-check",
                "dialer-proxy",
            ] {
                if let Some(v) = old.get(Value::String(key.into())) {
                    definition.insert(key.into(), v.clone());
                }
            }
        }
        y["proxy-providers"][&profile.name] = definition.into();
    }
    Ok(())
}
/// ProfilesNotifier.put / ProxyGroupsDao.renameUse: subscription labels follow
/// renames into custom groups and provider overrides in the same transaction.
pub fn rename_subscription(raw: &[u8], old: &str, new: &str) -> Result<Option<Vec<u8>>> {
    let mut y = crate::store::validate_profile(raw)?;
    let before = y.clone();
    if let Some(groups) = y["proxy-groups"].as_sequence_mut() {
        for group in groups {
            if let Some(used) = group["use"].as_sequence_mut() {
                for label in used {
                    if label.as_str() == Some(old) {
                        *label = new.into();
                    }
                }
            }
        }
    }
    if let Some(providers) = y["proxy-providers"].as_mapping_mut() {
        if providers.contains_key(Value::String(old.into()))
            && providers.contains_key(Value::String(new.into()))
        {
            bail!("新名称与自定义配置中的代理集合重名，请先重命名该集合");
        }
        if let Some(value) = providers.remove(Value::String(old.into())) {
            providers.insert(new.into(), value);
        }
    }
    if y == before {
        Ok(None)
    } else {
        Ok(Some(serde_yaml::to_string(&y)?.into_bytes()))
    }
}
/// custom.dart `_Overview` and `_MoreSectionsView`: the counts beside the
/// rows and customProfileIssuesProvider's issues (state/custom.dart
/// `_collectIssues`), counted as the overview shows them.
pub fn overview(
    y: &Value,
    context: &crate::group_form::Context,
    providers: &[crate::ConfigurationCustomRow],
    dialers: &[crate::ConfigurationCustomRow],
) -> crate::CustomOverview {
    let section = |key: &str| y.get(key).and_then(Value::as_mapping);
    let enabled = |key: &str| section(key).and_then(|m| m.get("enable")).and_then(Value::as_bool) == Some(true);
    let groups = y["proxy-groups"].as_sequence().cloned().unwrap_or_default();
    let group_issues = groups
        .iter()
        .filter(|g| {
            let name = g["name"].as_str().unwrap_or_default();
            serde_yaml::to_string(g)
                .ok()
                .and_then(|code| crate::group_form::GroupForm::open(name, &code, context.clone(), Vec::new()).ok())
                .is_some_and(|form| !form.issues(true).is_empty())
        })
        .count();
    let rules = y["rules"].as_sequence().cloned().unwrap_or_default();
    let rule_issues = rules
        .iter()
        .filter_map(Value::as_str)
        .filter(|rule| crate::rule_form::issue(rule, context).is_some())
        .count();
    // data.isRuleTarget: a group, a local node or a built-in policy.
    let target = |name: &str| {
        crate::group_form::RESERVED.contains(&name)
            || context.groups.iter().any(|(g, _, _)| g == name)
            || context.nodes.iter().any(|(n, _)| n == name)
    };
    // overrides.dnsProxies: the proxies DNS servers name after `#`.
    // customDnsEnabled: on by the default section unless the profile turns it off.
    let dns = section("dns").and_then(|m| m.get("enable")).and_then(Value::as_bool) != Some(false);
    let dns_issue = dns
        && section("dns").into_iter().flat_map(|m| m.values()).any(|v| {
            v.as_sequence().into_iter().flatten().chain(v.as_mapping().into_iter().flat_map(|m| m.values())).any(|server| {
                let servers: Vec<&str> = match server {
                    Value::String(s) => vec![s.as_str()],
                    Value::Sequence(list) => list.iter().filter_map(Value::as_str).collect(),
                    _ => Vec::new(),
                };
                servers.into_iter().any(|s| {
                    s.split_once('#').map(|(_, rest)| rest.split('&').next().unwrap_or_default()).is_some_and(|name| {
                        !name.is_empty() && name != "RULES" && !name.contains('=') && !target(name)
                    })
                })
            })
        });
    let ntp = enabled("ntp");
    let ntp_issue = ntp
        && section("ntp").and_then(|m| m.get("dialer-proxy")).and_then(Value::as_str).is_some_and(|name| !name.is_empty() && !target(name));
    let sniffer = enabled("sniffer");
    let tun = section("tun").map_or(0, |m| m.len()) as i32;
    let dialed = dialers.iter().filter(|row| !row.providers.is_empty()).count() as i32;
    let dialer_issues = dialers.iter().filter(|row| row.members == "invalid").count() as i32;
    let missing = providers.iter().filter(|row| row.members == "invalid").count() as i32;
    let more = [dialed > 0, ntp, sniffer, tun > 0].into_iter().filter(|on| *on).count() as i32;
    crate::CustomOverview {
        rules: rules.len() as i32,
        rule_issues: rule_issues as i32,
        providers: providers.len() as i32,
        missing_providers: missing,
        dns,
        dns_issue,
        more,
        dialers: dialed,
        dialer_issue: dialer_issues > 0,
        ntp,
        ntp_issue,
        sniffer,
        tun,
        group_issues: group_issues as i32,
        issues: group_issues as i32 + rule_issues as i32 + dialer_issues + i32::from(dns_issue) + i32::from(ntp_issue),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rows_carry_upstream_search_fields() {
        // CustomProxy.searchFields: name, type, server; Rule: action, raw.
        let raw = b"proxies: [{name: Tokyo, type: vmess, server: JP.example, port: 1}]
rules: ['DOMAIN-SUFFIX,a.invalid,DIRECT']
";
        let nodes = view(raw, "proxies").unwrap();
        assert_eq!(nodes[0].search, "tokyo
vmess
jp.example");
        let rules = view(raw, "rules").unwrap();
        assert_eq!(rules[0].search, "domain-suffix
domain-suffix,a.invalid,direct");
    }
    #[test]
    fn several_rows_go_at_once_and_a_group_copy_follows_it() {
        let raw = b"proxies: [{name: N, type: direct}]
proxy-groups: [{name: A, type: select, proxies: [N]}, {name: B-01, type: select, proxies: [N]}, {name: C, type: select, proxies: [N]}]
rules: ['MATCH,A']
";
        let next = delete_all(raw, "proxy-groups", &["2", "0"]).unwrap();
        let y: Value = serde_yaml::from_slice(&next).unwrap();
        assert_eq!(y["proxy-groups"].as_sequence().unwrap().len(), 1);
        assert_eq!(y["proxy-groups"][0]["name"], "B-01");
        assert!(delete_all(raw, "proxy-groups", &["0", "3"]).is_err());
        // copiedProxyName: B-01 becomes B-02, A becomes A-01, right after.
        let y: Value = serde_yaml::from_slice(&duplicate_group(raw, 1).unwrap()).unwrap();
        assert_eq!(y["proxy-groups"][2]["name"], "B-02");
        assert_eq!(y["proxy-groups"][2]["proxies"][0], "N");
        let y: Value = serde_yaml::from_slice(&duplicate_group(raw, 0).unwrap()).unwrap();
        assert_eq!(y["proxy-groups"][1]["name"], "A-01");
        let mut taken: std::collections::HashSet<String> = ["DIRECT-01".to_string()].into();
        assert_eq!(copied_proxy_name("DIRECT", &mut taken), "DIRECT-02");
        assert_eq!(copied_proxy_name("x-1", &mut taken), "x-1-01");
    }
    #[test]
    fn provider_rows_mark_sources_and_options_save_by_name() {
        let raw = b"proxies: []\nproxy-groups: [{name: A, type: select, use: [Sub, Own, Gone]}, {name: B, type: select, use: [Sub]}]\nproxy-providers:\n  Sub: {health-check: {enable: true, url: 'https://a.invalid'}}\n  Own: {type: http, url: 'https://own.invalid/p.yaml'}\nrule-providers: {mine: {type: inline, behavior: domain, payload: []}}\nrules: ['RULE-SET,shared,DIRECT', 'RULE-SET,mine,DIRECT', 'RULE-SET,lost,DIRECT', 'MATCH,A']\n";
        let profiles = vec![crate::store::Profile { id: "9".into(), name: "Sub".into(), last_update: Some(crate::subscriptions::unix_now()), ..Default::default() }];
        let sets = vec![crate::rule_sets::RuleProvider { label: "shared".into(), ..Default::default() }];
        let rows = provider_rows(raw, &profiles, &sets, std::path::Path::new("/nowhere")).unwrap();
        let summary: Vec<_> = rows.iter().map(|r| (r.name.to_string(), r.providers.to_string(), r.members == "invalid")).collect();
        let expected = [
            ("代理", "header", false), ("Sub", "proxy", false), ("Own", "proxy", false), ("Gone", "proxy", true),
            ("规则", "header", false), ("lost", "rule", true), ("mine", "rule", false), ("shared", "rule", false),
        ];
        assert_eq!(summary, expected.map(|(a, b, c)| (a.to_string(), b.to_string(), c)));
        assert_eq!(rows[1].kind, "订阅 · 刚刚");
        assert!(rows[1].yaml.contains("health-check"));
        assert_eq!(rows[3].kind, "Gone 是一个无效的代理集");
        assert_eq!(rows[5].kind, "lost 不是有效的规则集");
        assert_eq!(rows[7].kind, "规则集合 · 未下载");
        let saved = save_provider_options(raw, "Gone", "filter: hk\n").unwrap();
        let y: Value = serde_yaml::from_slice(&saved).unwrap();
        assert_eq!(y["proxy-providers"]["Gone"]["filter"], "hk");
        let cleared = save_provider_options(&saved, "Sub", "{}").unwrap();
        let y: Value = serde_yaml::from_slice(&cleared).unwrap();
        assert!(y["proxy-providers"].get("Sub").is_none(), "an empty entry is removed");
        assert!(save_provider_options(raw, "Sub", "[1]").is_err());
    }
    #[test]
    fn rename_keeps_unknown_fields_and_updates_group_rule_and_dialer_references() {
        let raw=b"proxies: [{name: old, type: direct}, {name: second, type: direct, dialer-proxy: old}]\nproxy-groups: [{name: group, type: select, proxies: [old]}]\nrules: ['DOMAIN,a.invalid,old']\ncustom-key: keep\n";
        let next = edit(
            raw,
            "proxies",
            "0",
            Some("name: new\ntype: direct\nextra: retained\n"),
        )
        .unwrap();
        let y: Value = serde_yaml::from_slice(&next).unwrap();
        assert_eq!(y["proxy-groups"][0]["proxies"][0], "new");
        assert_eq!(y["proxies"][1]["dialer-proxy"], "new");
        assert_eq!(y["rules"][0], "DOMAIN,a.invalid,new");
        assert_eq!(y["custom-key"], "keep");
        assert_eq!(y["proxies"][0]["extra"], "retained");
        assert!(edit(&next, "proxies", "1", Some("name: new\ntype: direct")).is_err());
        assert_ne!(token(raw), token(&next));
    }

    #[test]
    fn the_overview_counts_what_custom_dart_shows() {
        let y: Value = serde_yaml::from_str(
            "proxy-groups:\n- {name: Main, type: select, proxies: [Gone]}\n- {name: Auto, type: select, proxies: [DIRECT]}\n\
             rules: ['DOMAIN,a.invalid,Main', 'DOMAIN,b.invalid,Nowhere', 'MATCH,DIRECT']\n\
             dns: {enable: true, nameserver: ['https://1.1.1.1/dns-query#Missing', 'https://8.8.8.8/dns-query#Auto&h3=true']}\n\
             ntp: {enable: true, dialer-proxy: Lost}\n\
             sniffer: {enable: false}\n\
             tun: {stack: mixed, auto-route: true}\n",
        )
        .unwrap();
        let context = crate::group_form::Context {
            nodes: Vec::new(),
            groups: vec![
                ("Main".into(), "select".into(), vec!["Gone".into()]),
                ("Auto".into(), "select".into(), vec!["DIRECT".into()]),
            ],
            providers: Vec::new(),
            rule_sets: Vec::new(),
        };
        let missing = crate::ConfigurationCustomRow { members: "invalid".into(), ..Default::default() };
        let fine = crate::ConfigurationCustomRow::default();
        let dialed = crate::ConfigurationCustomRow { providers: "Auto".into(), ..Default::default() };
        let o = overview(&y, &context, &[missing, fine], &[dialed]);
        assert_eq!((o.rules, o.rule_issues), (3, 1));
        assert_eq!((o.providers, o.missing_providers), (2, 1));
        assert!(o.dns && o.dns_issue, "#Missing names no group or node");
        assert!(o.ntp && o.ntp_issue && !o.sniffer);
        assert_eq!(o.tun, 2);
        assert_eq!(o.dialers, 1);
        assert!(!o.dialer_issue);
        assert_eq!(o.group_issues, 1, "Main names a proxy that is gone");
        assert_eq!(o.more, 3, "the dialer, NTP and the TUN keys");
        assert_eq!(o.issues, 1 + 1 + 1 + 1);
    }
}
