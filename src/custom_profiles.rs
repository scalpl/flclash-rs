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
            if section == "rules" {
                let y: Value = serde_yaml::from_str(&code)?;
                if let Some(s) = y.as_str() {
                    item.yaml = s.into();
                }
            }
            Ok(item)
        })
        .collect()
}
pub fn edit_named(raw: &[u8], section: &str, old: &str, name: &str, text: &str) -> Result<Vec<u8>> {
    let mut y: Value = serde_yaml::from_slice(raw)?;
    if !old.is_empty() && old != name {
        if y[section].get(name).is_some() {
            bail!("集合名称重复");
        }
        y[section]
            .as_mapping_mut()
            .context("集合不存在")?
            .remove(Value::String(old.into()));
        if section == "proxy-providers" {
            if let Some(groups) = y["proxy-groups"].as_sequence_mut() {
                for g in groups {
                    if let Some(used) = g["use"].as_sequence_mut() {
                        for item in used {
                            if item.as_str() == Some(old) {
                                *item = name.into();
                            }
                        }
                    }
                }
            }
        }
        if section == "rule-providers" {
            let names = std::collections::HashMap::from([(old.to_owned(), name.to_owned())]);
            crate::config_references::rename_rule_sets(&mut y, &names);
            crate::custom_sub_rules::rename_rule_sets(&mut y, &names);
        }
        if section == "sub-rules" {
            crate::custom_sub_rules::rename_sub_rule(&mut y, old, name)?;
        }
    }
    edit(
        &serde_yaml::to_string(&y)?.into_bytes(),
        section,
        name,
        Some(text),
    )
}
use anyhow::{bail, Context, Result};
use serde_yaml::Value;
use std::hash::{Hash, Hasher};
pub const SECTIONS: &[&str] = &[
    "proxy-groups",
    "proxies",
    "rules",
    "proxy-providers",
    "rule-providers",
    "sub-rules",
];
pub fn group_code(
    name: &str,
    kind: &str,
    members: &str,
    providers: &str,
    extra: &str,
) -> Result<String> {
    let mut y: Value = serde_yaml::from_str(extra)?;
    if !y.is_mapping() {
        bail!("策略组代码需要 YAML 对象");
    }
    if !["select", "url-test", "fallback", "load-balance"].contains(&kind) {
        bail!("未知策略组类型");
    }
    y["name"] = name.trim().into();
    y["type"] = kind.into();
    for (key, source) in [("proxies", members), ("use", providers)] {
        let values: Vec<Value> = source
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Into::into)
            .collect();
        if !values.is_empty() {
            y[key] = Value::Sequence(values);
        } else {
            y.as_mapping_mut()
                .unwrap()
                .shift_remove(Value::String(key.into()));
        }
    }
    Ok(serde_yaml::to_string(&y)?)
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
            if section != "sub-rules" && !value.is_mapping() {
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
    crate::custom_sub_rules::rename_targets(
        y,
        &std::collections::HashMap::from([(old.into(), new.into())]),
    )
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
    crate::custom_sub_rules::rename_targets(y, names)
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
#[cfg(test)]
mod tests {
    use super::*;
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
    fn sub_rule_extension_follows_node_set_and_key_renames() {
        let raw = b"proxies: [{name: old, type: direct}]\nrules: ['SUB-RULE,(NETWORK,TCP),child']\nrule-providers: {set: {type: http, url: 'https://example.invalid/r.yaml'}}\nsub-rules: {child: ['RULE-SET,set,old']}\n";
        let next = edit(raw, "proxies", "0", Some("name: new\ntype: direct\n")).unwrap();
        let y: Value = serde_yaml::from_slice(&next).unwrap();
        assert_eq!(y["sub-rules"]["child"][0], "RULE-SET,set,new");
        let next = edit_named(&next, "rule-providers", "set", "set2", "type: http\nurl: 'https://example.invalid/r.yaml'\n").unwrap();
        let next = edit_named(&next, "sub-rules", "child", "kid", "['RULE-SET,set2,new']").unwrap();
        let y: Value = serde_yaml::from_slice(&next).unwrap();
        assert_eq!(y["rules"][0], "SUB-RULE,(NETWORK,TCP),kid");
        assert_eq!(y["sub-rules"]["kid"][0], "RULE-SET,set2,new");
        assert!(y["sub-rules"].get("child").is_none());
    }
}
