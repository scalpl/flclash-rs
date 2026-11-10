//! Upstream profile standard/script transforms and shared configuration resources.
//! Sources: providers/state/profile.dart, database/rules.dart, common/task.dart,
//! common/javascript.dart and plugins/rust_api/rust/src/script (pinned upstream).
use anyhow::{bail, Context, Result};
pub const RESERVED: &[&str] = &[
    "DIRECT",
    "REJECT",
    "REJECT-DROP",
    "COMPATIBLE",
    "PASS",
    "PASS-RULE",
    "GLOBAL",
];
fn weak(value: &Value) -> Value {
    match value {
        Value::Number(n) => n.to_string().into(),
        Value::Sequence(v) => Value::Sequence(v.iter().map(weak).collect()),
        Value::Mapping(m) => Value::Mapping(m.iter().map(|(k, v)| (k.clone(), weak(v))).collect()),
        _ => value.clone(),
    }
}
fn comparable(value: &Value) -> Value {
    let mut v = value.clone();
    if let Some(map) = v.as_mapping_mut() {
        map.remove(Value::String("name".into()));
        map.remove(Value::String("dialer-proxy".into()));
    }
    weak(&v)
}
fn identity(value: &Value) -> Option<Vec<Value>> {
    if value["server"].as_str().is_none_or(str::is_empty) {
        return None;
    }
    let keys = [
        "username",
        "password",
        "uuid",
        "psk",
        "key",
        "private-key",
        "auth-str",
    ];
    Some(
        ["name", "type", "server", "port"]
            .iter()
            .chain(keys.iter())
            .map(|k| weak(&value[*k]))
            .collect(),
    )
}
pub fn import_local(
    resources: &mut Resources,
    mut definition: Value,
    group_names: &HashSet<String>,
) -> Result<(String, bool)> {
    let name = definition["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("节点定义没有名称")?
        .trim()
        .to_string();
    if !definition.is_mapping() {
        bail!("节点定义不是对象");
    }
    definition
        .as_mapping_mut()
        .unwrap()
        .remove(Value::String("dialer-proxy".into()));
    if let Some(same) = resources
        .local_proxies
        .iter()
        .find(|v| comparable(v) == comparable(&definition))
    {
        return Ok((same["name"].as_str().unwrap().into(), false));
    }
    if let Some(id) = identity(&definition) {
        if let Some(same) = resources
            .local_proxies
            .iter()
            .find(|v| identity(v).as_ref() == Some(&id))
        {
            return Ok((same["name"].as_str().unwrap().into(), false));
        }
    }
    let mut taken: HashSet<String> = resources
        .local_proxies
        .iter()
        .filter_map(|v| v["name"].as_str().map(str::to_owned))
        .chain(group_names.iter().cloned())
        .chain(RESERVED.iter().map(|s| s.to_string()))
        .collect();
    let mut free = name.clone();
    let mut n = 1;
    while !taken.insert(free.clone()) {
        free = format!("{name}-{n:02}");
        n += 1;
    }
    definition["name"] = free.clone().into();
    resources
        .local_proxies
        .push(std::sync::Arc::new(definition));
    Ok((free, true))
}
pub fn inject_local(base: &mut Value, profile: &crate::store::Profile, resources: &Resources) {
    let mut nodes = resources
        .local_proxies
        .iter()
        .map(|v| v.as_ref().clone())
        .collect::<Vec<_>>();
    for node in base["proxies"].as_sequence().into_iter().flatten() {
        if !nodes.iter().any(|v| v["name"] == node["name"]) {
            nodes.push(node.clone());
        }
    }
    for node in &mut nodes {
        if let Some(name) = node["name"].as_str() {
            if let Some(dialer) = profile.proxy_dialers.get(name) {
                node["dialer-proxy"] = dialer.as_str().into();
            }
        }
    }
    base["proxies"] = Value::Sequence(nodes);
}
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::HashSet;

pub const ACTIONS: &[&str] = &[
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-REGEX",
    "DOMAIN-WILDCARD",
    "GEOSITE",
    "IP-CIDR",
    "IP-CIDR6",
    "IP-SUFFIX",
    "IP-ASN",
    "GEOIP",
    "SRC-GEOIP",
    "SRC-IP-ASN",
    "SRC-IP-CIDR",
    "SRC-IP-SUFFIX",
    "DST-PORT",
    "SRC-PORT",
    "IN-PORT",
    "IN-TYPE",
    "IN-USER",
    "IN-NAME",
    "REMATCH-NAME",
    "PROCESS-PATH",
    "PROCESS-PATH-REGEX",
    "PROCESS-PATH-WILDCARD",
    "PROCESS-NAME",
    "PROCESS-NAME-REGEX",
    "PROCESS-NAME-WILDCARD",
    "UID",
    "NETWORK",
    "DSCP",
    "RULE-SET",
    "AND",
    "OR",
    "NOT",
    "SUB-RULE",
    "MATCH",
];
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub action: String,
    pub content: String,
    pub target: String,
    pub no_resolve: bool,
    pub src: bool,
}
impl Rule {
    pub fn parse(raw: &str) -> Result<Self> {
        let fields: Vec<_> = raw.split(',').map(str::trim).collect();
        let action = fields[0].to_ascii_uppercase();
        if !ACTIONS.contains(&action.as_str()) {
            bail!("未知规则类型：{action}");
        }
        let comma = matches!(
            action.as_str(),
            "AND"
                | "OR"
                | "NOT"
                | "SUB-RULE"
                | "DOMAIN-REGEX"
                | "PROCESS-NAME-REGEX"
                | "PROCESS-PATH-REGEX"
        );
        let (content, target, params) = if action == "MATCH" {
            (
                String::new(),
                fields.get(1).unwrap_or(&"").to_string(),
                &[][..],
            )
        } else if comma {
            (
                fields
                    .get(1..fields.len().saturating_sub(1))
                    .unwrap_or_default()
                    .join(","),
                fields.last().unwrap_or(&"").to_string(),
                &[][..],
            )
        } else {
            (
                fields.get(1).unwrap_or(&"").to_string(),
                fields.get(2).unwrap_or(&"").to_string(),
                fields.get(3..).unwrap_or_default(),
            )
        };
        let rule = Self {
            id: fresh_id(),
            action,
            content,
            target,
            no_resolve: params.contains(&"no-resolve"),
            src: params.contains(&"src"),
        };
        rule.validate()?;
        Ok(rule)
    }
    pub fn validate(&self) -> Result<()> {
        if !ACTIONS.contains(&self.action.as_str())
            || self.target.trim().is_empty()
            || (self.action != "MATCH" && self.content.trim().is_empty())
        {
            bail!("规则类型、内容和目标不能为空");
        }
        if self.target.contains([',', '\n', '\r']) || self.content.contains(['\n', '\r']) {
            bail!("规则目标不能包含逗号或换行");
        }
        Ok(())
    }
    pub fn raw(&self) -> String {
        let mut raw = if self.action == "MATCH" {
            format!("MATCH,{}", self.target)
        } else {
            format!("{},{},{}", self.action, self.content, self.target)
        };
        let params = matches!(
            self.action.as_str(),
            "GEOIP" | "IP-ASN" | "IP-CIDR" | "IP-CIDR6" | "IP-SUFFIX" | "RULE-SET"
        );
        if self.src && params {
            raw.push_str(",src");
        }
        if self.no_resolve && params {
            raw.push_str(",no-resolve");
        }
        raw
    }
}
pub fn fresh_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}
pub fn script_token(script: &Script) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    script.url.hash(&mut h);
    script.content.hash(&mut h);
    format!("{:016x}", h.finish())
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Extension {
    pub mode: String,
    pub script_id: String,
    pub match_target: String,
    pub rules: Vec<Rule>,
    pub disabled_global: HashSet<String>,
}
impl Default for Extension {
    fn default() -> Self {
        Self {
            mode: "standard".into(),
            script_id: String::new(),
            match_target: String::new(),
            rules: Vec::new(),
            disabled_global: HashSet::new(),
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Script {
    pub id: String,
    pub name: String,
    pub url: String,
    pub content: std::sync::Arc<String>,
    pub last_update: u64,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Resources {
    pub local_proxies: Vec<std::sync::Arc<Value>>,
    pub rules: Vec<Rule>,
    pub scripts: Vec<Script>,
}
impl Resources {
    pub fn validate(&self) -> Result<()> {
        let mut proxy_names = HashSet::new();
        for node in &self.local_proxies {
            let name = node["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .context("本地节点名称不能为空")?;
            if !proxy_names.insert(name) || RESERVED.contains(&name) {
                bail!("本地节点名称重复或保留名称");
            }
        }
        let mut ids = HashSet::new();
        for r in &self.rules {
            r.validate()?;
            if r.id.is_empty() || !ids.insert(&r.id) {
                bail!("重复或空规则 ID");
            }
        }
        ids.clear();
        for s in &self.scripts {
            if s.id.is_empty() || !ids.insert(&s.id) || s.content.len() > 4 * 1024 * 1024 {
                bail!("脚本 ID 无效或内容超过 4 MiB");
            }
            validate_url(&s.url)?;
        }
        Ok(())
    }
}
pub fn validate_url(raw: &str) -> Result<()> {
    if !raw.is_empty() {
        let u = url::Url::parse(raw).context("资源 URL 无效")?;
        if !matches!(u.scheme(), "https" | "http") || u.host_str().is_none() {
            bail!("资源 URL 需要 http 或 https");
        }
    }
    Ok(())
}
pub fn mutate(
    action: &str,
    args: &[String],
    selected: &str,
    profiles: &mut [crate::store::Profile],
    resources: &mut Resources,
) -> Result<()> {
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    if action.starts_with("script-") {
        let id = arg(0);
        match action {
            "script-save" => {
                validate_url(arg(2))?;
                let script = Script {
                    id: if id.is_empty() { fresh_id() } else { id.into() },
                    name: arg(1).trim().into(),
                    url: arg(2).trim().into(),
                    content: std::sync::Arc::new(arg(3).to_string()),
                    last_update: crate::subscriptions::unix_now(),
                };
                if script.name.is_empty() {
                    bail!("脚本名称不能为空");
                }
                if let Some(old) = resources.scripts.iter_mut().find(|s| s.id == id) {
                    *old = script;
                } else if id.is_empty() {
                    resources.scripts.push(script);
                } else {
                    bail!("脚本已删除");
                }
            }
            "script-delete" => {
                resources.scripts.retain(|s| s.id != id);
                for p in profiles.iter_mut() {
                    if p.extension.script_id == id {
                        p.extension.script_id.clear();
                    }
                }
            }
            "script-select" => {
                if !id.is_empty() && !resources.scripts.iter().any(|s| s.id == id) {
                    bail!("脚本不存在");
                }
                let e = &mut profiles
                    .iter_mut()
                    .find(|p| p.id == selected)
                    .context("配置不存在")?
                    .extension;
                e.script_id = if e.script_id == id {
                    String::new()
                } else {
                    id.into()
                };
            }
            "script-move" => move_item(&mut resources.scripts, arg(0), arg(1))?,
            _ => bail!("未知脚本操作"),
        }
    } else if action == "mode" || action == "match-target" || action == "rule-enabled" {
        let e = &mut profiles
            .iter_mut()
            .find(|p| p.id == selected)
            .context("配置不存在")?
            .extension;
        match action {
            "mode" => e.mode = arg(0).into(),
            "match-target" => e.match_target = arg(0).into(),
            _ => {
                if arg(1) == "true" {
                    e.disabled_global.remove(arg(0));
                } else {
                    e.disabled_global.insert(arg(0).into());
                }
            }
        }
        e.validate()?;
    } else if action.starts_with("rule-") {
        let list = if arg(0) == "global" {
            &mut resources.rules
        } else {
            &mut profiles
                .iter_mut()
                .find(|p| p.id == selected)
                .context("配置不存在")?
                .extension
                .rules
        };
        match action {
            "rule-save" => {
                let mut rule = Rule::parse(arg(2))?;
                if let Some(old) = list.iter_mut().find(|r| r.id == arg(1)) {
                    rule.id = old.id.clone();
                    *old = rule;
                } else if arg(1).is_empty() {
                    list.push(rule);
                } else {
                    bail!("规则已删除");
                }
            }
            "rule-delete" => list.retain(|r| r.id != arg(1)),
            "rule-move" => move_item(list, arg(1), arg(2))?,
            _ => bail!("未知规则操作"),
        }
    } else {
        bail!("未知配置操作");
    }
    resources.validate()?;
    Ok(())
}
fn move_item<T>(list: &mut Vec<T>, from: &str, to: &str) -> Result<()> {
    let from = from.parse::<usize>().context("无效排序位置")?;
    let to = to.parse::<usize>().context("无效排序位置")?;
    if from >= list.len() || to >= list.len() {
        bail!("排序位置越界");
    }
    let value = list.remove(from);
    list.insert(to, value);
    Ok(())
}
pub fn targets(raw: &[u8]) -> Vec<String> {
    let mut result = vec![
        "MATCH".into(),
        "DIRECT".into(),
        "REJECT".into(),
        "REJECT-DROP".into(),
        "PASS".into(),
        "COMPATIBLE".into(),
    ];
    if let Ok(y) = serde_yaml::from_slice::<Value>(raw) {
        for key in ["proxy-groups", "proxies"] {
            for item in y[key].as_sequence().into_iter().flatten() {
                if let Some(name) = item["name"].as_str() {
                    if !result.iter().any(|s| s == name) {
                        result.push(name.into());
                    }
                }
            }
        }
    }
    result
}
pub fn affects_runtime(
    old: &crate::store::Profile,
    new: &crate::store::Profile,
    before: &Resources,
    after: &Resources,
) -> bool {
    if new.custom {
        return before.local_proxies != after.local_proxies
            || old.proxy_dialers != new.proxy_dialers;
    }
    let a = &old.extension;
    let b = &new.extension;
    if a.mode != b.mode {
        return true;
    }
    if b.mode == "standard" {
        a.rules != b.rules
            || a.match_target != b.match_target
            || a.disabled_global != b.disabled_global
            || before.rules != after.rules
    } else {
        a.script_id != b.script_id
            || before
                .scripts
                .iter()
                .find(|s| s.id == a.script_id)
                .map(|s| &s.content)
                != after
                    .scripts
                    .iter()
                    .find(|s| s.id == b.script_id)
                    .map(|s| &s.content)
    }
}
impl Extension {
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.mode.as_str(), "standard" | "script") {
            bail!("未知扩展模式");
        }
        for rule in &self.rules {
            rule.validate()?;
        }
        if self.match_target.contains([',', '\n', '\r']) {
            bail!("匹配目标无效");
        }
        Ok(())
    }
}
/// Script runs before common overrides; standard rules are prepended afterwards.
pub fn script(base: &mut Value, extension: &Extension, resources: &Resources) -> Result<()> {
    extension.validate()?;
    if extension.mode != "script" || extension.script_id.is_empty() {
        return Ok(());
    }
    let Some(script) = resources
        .scripts
        .iter()
        .find(|s| s.id == extension.script_id)
    else {
        return Ok(());
    };
    if script.content.is_empty() {
        return Ok(());
    }
    if base.get("proxy-providers").is_none() {
        base["proxy-providers"] = serde_yaml::Mapping::new().into();
    }
    let json = serde_json::to_string(&base)?;
    let result = crate::config_script::evaluate(&script.content, &json)
        .map_err(|error| anyhow::anyhow!("脚本执行失败：{error}"))?;
    let value: serde_json::Value = serde_json::from_str(&result)?;
    if !value.is_object() {
        bail!("脚本没有返回配置对象");
    }
    *base = serde_yaml::to_value(value)?;
    Ok(())
}
pub fn rules(base: &mut Value, extension: &Extension, resources: &Resources) -> Result<()> {
    if extension.mode != "standard" {
        return Ok(());
    }
    extension.validate()?;
    let old = match base.get("rules") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(v)) => v.clone(),
        _ => bail!("rules 必须是规则列表"),
    };
    let fallback = if !extension.match_target.trim().is_empty() {
        Some(extension.match_target.trim().to_string())
    } else {
        old.iter().rev().filter_map(Value::as_str).find_map(|s| {
            Rule::parse(s)
                .ok()
                .filter(|r| r.action == "MATCH")
                .map(|r| r.target)
        })
    };
    let mut all = Vec::new();
    for rule in extension
        .rules
        .iter()
        .chain(resources.rules.iter())
        .filter(|r| !extension.disabled_global.contains(&r.id))
    {
        let mut rule = rule.clone();
        if rule.target.eq_ignore_ascii_case("MATCH") {
            if let Some(target) = &fallback {
                rule.target = target.clone();
            }
        }
        all.push(rule.raw().into());
    }
    all.extend(old);
    base["rules"] = Value::Sequence(all);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_import_deduplicates_numeric_fields_and_keeps_dialers_per_profile() {
        let mut resources = Resources::default();
        let groups = HashSet::from(["node".into(), "node-01".into()]);
        let definition:Value=serde_yaml::from_str("name: node\ntype: ss\nserver: example.invalid\nport: 443\npassword: fixture\ncipher: aes-128-gcm\ndialer-proxy: DIRECT").unwrap();
        let (name, added) = import_local(&mut resources, definition.clone(), &groups).unwrap();
        assert!(added);
        assert_eq!(name, "node-02");
        assert!(resources.local_proxies[0].get("dialer-proxy").is_none());
        let mut same = definition;
        same["port"] = "443".into();
        same["name"] = "different-label".into();
        assert_eq!(
            import_local(&mut resources, same, &groups).unwrap(),
            (name.clone(), false)
        );
        let profile = crate::store::Profile {
            proxy_dialers: std::collections::HashMap::from([(name.clone(), "DIRECT".into())]),
            ..Default::default()
        };
        let mut yaml: Value = serde_yaml::from_str("proxies: []").unwrap();
        inject_local(&mut yaml, &profile, &resources);
        assert_eq!(yaml["proxies"][0]["dialer-proxy"], "DIRECT");
        assert!(resources.local_proxies[0].get("dialer-proxy").is_none());
        assert!(rules(
            &mut serde_yaml::from_str("rules: invalid").unwrap(),
            &Extension::default(),
            &resources
        )
        .is_err());
    }
    #[test]
    fn rules_keep_profile_before_global_replace_match_target_and_disabled_ids() {
        let mut base: Value = serde_yaml::from_str("rules: ['MATCH,first', 'MATCH,last']").unwrap();
        let own = Rule::parse("DOMAIN,own.invalid,MATCH").unwrap();
        let global = Rule::parse("DOMAIN,global.invalid,REJECT").unwrap();
        let hidden = Rule::parse("DOMAIN,hidden.invalid,DIRECT").unwrap();
        let e = Extension {
            rules: vec![own],
            disabled_global: HashSet::from([hidden.id.clone()]),
            ..Default::default()
        };
        rules(
            &mut base,
            &e,
            &Resources {
                rules: vec![global, hidden],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(base["rules"][0], "DOMAIN,own.invalid,last");
        assert_eq!(base["rules"][1], "DOMAIN,global.invalid,REJECT");
        assert_eq!(base["rules"].as_sequence().unwrap().len(), 4);
    }
    #[test]
    fn nested_and_regex_rules_preserve_commas_and_parameters() {
        for raw in [
            "AND,((NETWORK,TCP),(DST-PORT,443)),DIRECT",
            "DOMAIN-REGEX,hello,world,MATCH",
            "GEOIP,cn,DIRECT,src,no-resolve",
        ] {
            assert_eq!(Rule::parse(raw).unwrap().raw(), raw);
        }
        assert!(Rule::parse("UNKNOWN,a,DIRECT").is_err());
        assert!(Rule::parse("DOMAIN,,DIRECT").is_err());
    }
}
