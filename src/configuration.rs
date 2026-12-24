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
/// custom_import.dart importProxy: an app proxy that already holds the
/// definition (same content, or same name / server / account) is reused.
pub fn import_local(
    resources: &mut Resources,
    definition: Value,
    group_names: &HashSet<String>,
) -> Result<(String, bool)> {
    if !definition.is_mapping() {
        bail!("节点定义不是对象");
    }
    let existing: Vec<Value> = resources
        .local_proxies
        .iter()
        .map(|v| v.as_ref().clone())
        .collect();
    let (name, added) = crate::custom_import::import_proxy(&definition, &existing, group_names);
    if name.trim().is_empty() {
        bail!("节点定义没有名称");
    }
    let Some(added) = added else {
        return Ok((name, false));
    };
    resources
        .local_proxies
        .push(std::sync::Arc::new(Value::Mapping(added)));
    Ok((name, true))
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
/// RuleAction.getDesc, under each type in the picker.
pub fn describe(action: &str) -> &'static str {
    match action {
        "DOMAIN" => "匹配完整域名",
        "DOMAIN-SUFFIX" => "匹配域名后缀",
        "DOMAIN-KEYWORD" => "匹配域名关键字",
        "DOMAIN-REGEX" => "使用域名正则表达式匹配",
        "DOMAIN-WILDCARD" => "通配符匹配，仅支持*和?通配符",
        "GEOSITE" => "匹配 Geosite 内的域名",
        "IP-CIDR" => "匹配 IP 地址范围",
        "IP-CIDR6" => "匹配 IP 地址范围，IP-CIDR6 只是一个别名",
        "IP-SUFFIX" => "匹配 IP 后缀范围",
        "IP-ASN" => "匹配 IP 所属 ASN",
        "GEOIP" => "匹配 IP 所属国家代码",
        "SRC-GEOIP" => "匹配来源 IP 所属国家代码",
        "SRC-IP-ASN" => "匹配来源 IP 所属 ASN",
        "SRC-IP-CIDR" => "匹配来源 IP 地址范围",
        "SRC-IP-SUFFIX" => "匹配来源 IP 后缀范围",
        "DST-PORT" => "匹配请求目标端口范围",
        "SRC-PORT" => "匹配请求来源端口范围",
        "IN-PORT" => "匹配入站端口",
        "IN-TYPE" => "匹配入站类型",
        "IN-USER" => "匹配入站用户名，支持使用 / 分隔多个用户名",
        "IN-NAME" => "匹配入站名称",
        "REMATCH-NAME" => "匹配重匹配名称，多个名称用/分隔",
        "PROCESS-PATH" => "使用完整进程路径匹配",
        "PROCESS-PATH-REGEX" => "使用进程路径正则表达式匹配",
        "PROCESS-PATH-WILDCARD" => "使用进程路径通配符匹配，仅支持*和?通配符",
        "PROCESS-NAME" => "使用进程匹配，在Android平台可以匹配包名",
        "PROCESS-NAME-REGEX" => "使用进程名称正则表达式匹配，在Android平台可以匹配包名",
        "PROCESS-NAME-WILDCARD" => "使用进程名称通配符匹配，仅支持*和?通配符",
        "UID" => "匹配 Linux USER ID",
        "NETWORK" => "匹配TCP或者UDP",
        "DSCP" => "匹配DSCP标记（仅限 tproxy udp 入站）",
        "RULE-SET" => "引用规则集合，需配置rule-providers",
        "AND" => "逻辑规则 AND",
        "OR" => "逻辑规则 OR",
        "NOT" => "逻辑规则 NOT",
        "MATCH" => "匹配所有请求，无需条件",
        _ => "",
    }
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub action: String,
    pub content: String,
    pub target: String,
    pub no_resolve: bool,
    pub src: bool,
    /// models/clash_config.dart Rule.customExit (v0.9.4 c8b34f2): the target
    /// names a custom exit the profile maps to a group, node or basic target.
    pub custom_exit: bool,
}
/// RuleTarget.ruleTargetNames: what a rule may name besides the profile's
/// groups and nodes.
pub const RULE_TARGETS: [&str; 7] = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "PASS-RULE", "COMPATIBLE", "GLOBAL"];
/// enum.dart RuleTarget.rejectReplies (v0.9.7 ed78bb8): Surge's and Loon's REJECT
/// variants, which the core takes as it takes REJECT though no picker offers them.
pub const REJECT_REPLIES: [&str; 7] = ["REJECT-NO-DROP", "REJECT-TINYGIF", "REJECT-IMG", "REJECT-DICT", "REJECT-ARRAY", "REJECT-200", "REJECT-VIDEO"];
/// tailnet.dart meshOutboundsOf: the outbounds the core adds for a joined tailnet.
pub fn mesh_outbounds(tailnet: bool) -> Vec<String> {
    if tailnet { vec![crate::tailscale::OUTBOUND.into()] } else { Vec::new() }
}
/// recipe.dart outboundDefined: whether the core's load finds NAME in a profile whose
/// groups and nodes are DEFINED, with MESH what its tailnet adds.
pub fn outbound_defined(name: &str, defined: &HashSet<String>, mesh: &[String]) -> bool {
    RULE_TARGETS.contains(&name) || REJECT_REPLIES.contains(&name) || mesh.iter().any(|m| m == name) || defined.contains(name)
}
/// customExitsOf: the exits these rules go to, in order.
pub fn custom_exits<'a>(rules: impl IntoIterator<Item = &'a Rule>) -> Vec<String> {
    let mut exits: Vec<String> = Vec::new();
    for rule in rules {
        if rule.custom_exit && !exits.contains(&rule.target) {
            exits.push(rule.target.clone());
        }
    }
    exits
}
/// The v25 upgrade: a rule that used the MATCH placeholder goes to an exit
/// named MATCH.
fn mark_match_exits(rules: &mut [Rule]) -> bool {
    let mut changed = false;
    for rule in rules {
        if !rule.custom_exit && rule.target.trim().eq_ignore_ascii_case("MATCH") {
            rule.custom_exit = true;
            changed = true;
        }
    }
    changed
}
/// Global rules for the v25 upgrade.
pub fn migrate_global_exits(resources: &mut Resources) -> bool {
    mark_match_exits(&mut resources.rules)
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
            custom_exit: false,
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
    /// profiles.dart extend_type: v0.9.4 runs the script and the added rules
    /// together and writes this only from whether a script is set, so an
    /// older build still reads the profile after a downgrade.
    pub mode: String,
    pub script_id: String,
    /// Read only by the v25 upgrade, which moves it into [exit_targets].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub match_target: String,
    /// profiles.dart exitTargets: the target picked for each custom exit.
    pub exit_targets: std::collections::BTreeMap<String, String>,
    pub rules: Vec<Rule>,
    pub disabled_global: HashSet<String>,
    /// Set once the schema 24 merge of the two extend modes ran for this
    /// profile; profiles saved by older builds lack it.
    #[serde(default)]
    pub merged: bool,
}
impl Default for Extension {
    fn default() -> Self {
        Self {
            mode: "standard".into(),
            script_id: String::new(),
            match_target: String::new(),
            exit_targets: Default::default(),
            rules: Vec::new(),
            disabled_global: HashSet::new(),
            merged: true,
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
    /// App-level rule sets (models/common.dart ClashProvider).
    pub rule_providers: Vec<crate::rule_sets::RuleProvider>,
    /// Set once the in-profile rule-providers moved to the shared sets.
    pub rule_sets_migrated: bool,
    /// App-level named filters (models/config.dart Filter).
    #[serde(default = "crate::filters::defaults")]
    pub filters: Vec<crate::filters::Filter>,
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
        let mut labels = HashSet::new();
        let mut set_ids = HashSet::new();
        for p in &self.rule_providers {
            if p.label.trim().is_empty() || !labels.insert(p.label.as_str()) {
                bail!("规则集合名称为空或重复");
            }
            if p.id.is_empty() || !set_ids.insert(p.id.as_str()) {
                bail!("重复或空规则集合 ID");
            }
        }
        let mut filter_labels = HashSet::new();
        for f in &self.filters {
            if f.label.trim().is_empty() || f.regex.trim().is_empty() || !filter_labels.insert(f.label.as_str()) {
                bail!("筛选标签或正则为空，或标签重复");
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
                // ScriptListExt.hasLabel excludes only the script being edited.
                if resources.scripts.iter().any(|s| s.id != id && s.name == script.name) {
                    bail!("名称当前已存在");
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
                // scripts.dart deleteScript: off every profile running it.
                resources.scripts.retain(|s| s.id != id);
                for p in profiles.iter_mut() {
                    if p.extension.script_id == id {
                        p.extension.script_id.clear();
                        p.extension.sync_mode();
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
                // extend/script.dart: the options row picks a script or none.
                e.script_id = id.into();
                e.sync_mode();
            }
            "script-move" => move_item(&mut resources.scripts, arg(0), arg(1))?,
            _ => bail!("未知脚本操作"),
        }
    } else if action == "exit-target" || action == "rule-enabled" {
        let e = &mut profiles
            .iter_mut()
            .find(|p| p.id == selected)
            .context("配置不存在")?
            .extension;
        match action {
            // ExitsSection._handleSelect: [exit, target]; empty is default.
            "exit-target" => {
                if arg(1).is_empty() {
                    e.exit_targets.remove(arg(0));
                } else {
                    e.exit_targets.insert(arg(0).into(), arg(1).into());
                }
            }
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
            // [scope, id, raw, "exit" when the target names a custom exit].
            "rule-save" => {
                let mut rule = Rule::parse(arg(2))?;
                // RuleForm._issue: a new exit is named in a field of its own.
                if let Some(name) = arg(3).strip_prefix("new:") {
                    let name = name.trim();
                    if name.is_empty() {
                        bail!("名称不能为空");
                    }
                    if name.contains([',', '\n', '\r']) {
                        bail!("名称不能包含逗号或换行");
                    }
                    rule.target = name.into();
                }
                rule.custom_exit = arg(3) == "exit" || arg(3).starts_with("new:") || rule.target.eq_ignore_ascii_case("MATCH");
                if rule.custom_exit && RULE_TARGETS.contains(&rule.target.as_str()) {
                    bail!("名称当前已存在");
                }
                if let Some(old) = list.iter_mut().find(|r| r.id == arg(1)) {
                    rule.id = old.id.clone();
                    *old = rule;
                } else if arg(1).is_empty() {
                    // RuleListMixin.put: a new rule goes ahead of the others.
                    list.insert(0, rule);
                } else {
                    bail!("规则已删除");
                }
            }
            // RulePresetSheet onAdd (putAll): the chosen presets' rules, in
            // preset order, ahead of the others. [scope, keys]
            "rule-presets" => {
                let keys: Vec<&str> = arg(1).split(',').map(str::trim).filter(|k| !k.is_empty()).collect();
                let added = crate::rule_form::preset_rules(&keys)
                    .iter()
                    .map(|raw| {
                        let mut rule = Rule::parse(raw)?;
                        rule.custom_exit = rule.target.eq_ignore_ascii_case("MATCH");
                        Ok(rule)
                    })
                    .collect::<Result<Vec<_>>>()?;
                if added.is_empty() {
                    bail!("请选择快捷操作");
                }
                list.splice(0..0, added);
            }
            // rules.dart / added_rules.dart delAll: [scope, ids joined by ","].
            "rule-delete" => {
                let ids: Vec<&str> = arg(1).split(',').filter(|id| !id.is_empty()).collect();
                list.retain(|r| !ids.contains(&r.id.as_str()));
            }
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
        // A shared rule-set change counts whether or not this profile names
        // it; reloading an unaffected profile is harmless and avoids reading
        // every profile file here.
        return before.local_proxies != after.local_proxies
            || !crate::rule_sets::same_definitions(&before.rule_providers, &after.rule_providers)
            || old.proxy_dialers != new.proxy_dialers;
    }
    let a = &old.extension;
    let b = &new.extension;
    old.trust_inbounds != new.trust_inbounds
        || a.rules != b.rules
        || a.exit_targets != b.exit_targets
        || a.disabled_global != b.disabled_global
        || before.rules != after.rules
        || a.script_id != b.script_id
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
impl Extension {
    pub fn sync_mode(&mut self) {
        self.mode = if self.script_id.is_empty() { "standard" } else { "script" }.into();
    }
    /// database.dart _mergeExtendModes (schema 24) and the legacy backup
    /// mapping: a profile keeps the rules it applied. One in script mode
    /// disables every global rule it used to skip; one in standard mode
    /// drops the script it no longer ran. Runs once per profile.
    pub fn merge_modes<'a>(&mut self, global_rules: impl IntoIterator<Item = &'a str>) -> bool {
        if self.merged {
            return false;
        }
        if self.mode == "script" {
            self.disabled_global.extend(global_rules.into_iter().map(String::from));
        } else {
            self.script_id.clear();
        }
        self.merged = true;
        self.sync_mode();
        true
    }
    /// database.dart _matchTargetToExit (v25): rules that used MATCH become
    /// an exit named MATCH and MATCH-TARGET moves into its mapping.
    pub fn migrate_exits(&mut self) -> bool {
        let mut changed = mark_match_exits(&mut self.rules);
        let target = std::mem::take(&mut self.match_target);
        if !target.trim().is_empty() {
            self.exit_targets.insert("MATCH".into(), target.trim().into());
            changed = true;
        } else if !target.is_empty() {
            changed = true;
        }
        changed
    }
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.mode.as_str(), "standard" | "script") {
            bail!("未知扩展模式");
        }
        for rule in &self.rules {
            rule.validate()?;
        }
        for (exit, target) in &self.exit_targets {
            if exit.trim().is_empty() || target.trim().is_empty() || format!("{exit}{target}").contains([',', '\n', '\r']) {
                bail!("出口目标无效");
            }
        }
        Ok(())
    }
}
/// Runs the profile's script before common overrides; the added rules are
/// prepended afterwards (setup.dart getProfile, v0.9.4 79a6f91).
pub fn script(base: &mut Value, extension: &Extension, resources: &Resources) -> Result<()> {
    extension.validate()?;
    if extension.script_id.is_empty() {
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
/// outboundNamesOf: the profile's groups and nodes.
pub fn outbound_names(config: &Value) -> HashSet<String> {
    ["proxies", "proxy-groups"]
        .iter()
        .flat_map(|key| config[*key].as_sequence().into_iter().flatten())
        .filter_map(|item| item["name"].as_str().map(String::from))
        .collect()
}
/// lastMatchTarget: the target of the last MATCH rule.
pub fn last_match_target(rules: &Value) -> Option<String> {
    rules.as_sequence()?.iter().rev().filter_map(Value::as_str).find_map(|s| {
        Rule::parse(s).ok().filter(|r| r.action == "MATCH" && !r.target.is_empty()).map(|r| r.target)
    })
}
/// exitTargetResolver: the picked target while the profile still has it,
/// else a group or node of the exit's name, else the last MATCH target;
/// mihomo sends DIRECT what no rule matches.
/// recipe.dart _defaultExit (v0.9.7 ed78bb8): a mapped exit goes out as the bare name,
/// which the core's load refuses when the profile lacks it. One left on default goes to
/// a group of its name, else to the profile's last MATCH target, else DIRECT.
pub fn resolve_exit(exit: &str, targets: &std::collections::BTreeMap<String, String>, outbounds: &HashSet<String>, fallback: Option<&str>) -> String {
    match targets.get(exit) {
        Some(mapped) => mapped.clone(),
        None if outbounds.contains(exit) => exit.into(),
        None => fallback.unwrap_or("DIRECT").into(),
    }
}
/// Added rules go ahead of the rules the script returned; a rule sent to a
/// custom exit takes the exit's target (task.dart _makeRealProfileTask).
pub fn rules(base: &mut Value, extension: &Extension, resources: &Resources, tailnet: bool) -> Result<()> {
    extension.validate()?;
    let old = match base.get("rules") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Sequence(v)) => v.clone(),
        _ => bail!("rules 必须是规则列表"),
    };
    let fallback = last_match_target(&Value::Sequence(old.clone()));
    let outbounds = outbound_names(base);
    let mut all = Vec::new();
    for rule in extension
        .rules
        .iter()
        .chain(resources.rules.iter())
        .filter(|r| !extension.disabled_global.contains(&r.id))
        // recipe.dart (ed78bb8): a rule that goes to TAILSCALE, directly or through the
        // exit it maps, waits until the tailnet is on.
        .filter(|r| {
            let target = if r.custom_exit { extension.exit_targets.get(&r.target).map(String::as_str) } else { Some(r.target.as_str()) };
            tailnet || target != Some(crate::tailscale::OUTBOUND)
        })
    {
        let mut rule = rule.clone();
        if rule.custom_exit {
            rule.target = resolve_exit(&rule.target, &extension.exit_targets, &outbounds, fallback.as_deref());
        }
        all.push(rule.raw().into());
    }
    all.extend(old);
    base["rules"] = Value::Sequence(all);
    Ok(())
}

/// What the extension page's exits read (added_rules.dart _watchOutbounds /
/// _watchFallback): the profile's groups and nodes after its script, and
/// the last MATCH target.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct ExitContext {
    pub groups: Vec<(String, String)>,
    pub proxies: Vec<(String, String)>,
    pub fallback: Option<String>,
    /// The script failed; the names are the profile file's.
    pub error: String,
    /// mitmModuleExits: exits the enabled MITM modules' rules go to.
    pub module_exits: Vec<(String, Vec<String>)>,
    /// The profile was read; until then no rule target counts as missing.
    pub loaded: bool,
    /// meshOutbounds: what the tailnet adds, offered and accepted as rule targets.
    pub mesh: Vec<String>,
}
/// ExitsSection.module reads the profile in use: its name, where its exits go
/// and what they may pick.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct ModuleExits {
    pub profile: String,
    pub targets: std::collections::BTreeMap<String, String>,
    pub context: ExitContext,
}
impl ExitContext {
    pub fn read(raw: &[u8], extension: &Extension, resources: &Resources) -> Self {
        let Ok(mut config) = serde_yaml::from_slice::<Value>(raw) else {
            return Self::default();
        };
        let mut error = String::new();
        let mut scripted = config.clone();
        match script(&mut scripted, extension, resources) {
            Ok(()) => config = scripted,
            Err(e) => error = e.to_string(),
        }
        let items = |key: &str| -> Vec<(String, String)> {
            config[key]
                .as_sequence()
                .into_iter()
                .flatten()
                .filter_map(|i| Some((i["name"].as_str()?.to_string(), i["type"].as_str().unwrap_or("").to_string())))
                .collect()
        };
        Self { groups: items("proxy-groups"), proxies: items("proxies"), fallback: last_match_target(&config["rules"]), error, module_exits: Vec::new(), loaded: true, mesh: Vec::new() }
    }
    pub fn names(&self) -> HashSet<String> {
        self.groups.iter().chain(&self.proxies).map(|(n, _)| n.clone()).collect()
    }
}
/// Schema 24 (v0.9.4 79a6f91) for profiles.json: merges every profile
/// saved by an older build and clears scripts that no longer exist.
/// Returns how many profiles changed.
pub fn migrate_extend_modes(store: &crate::store::Store, resources: &Resources) -> Result<usize> {
    let mut profiles = store.profiles()?;
    let mut changed = 0;
    for profile in &mut profiles {
        let e = &mut profile.extension;
        let mut touched = e.merge_modes(resources.rules.iter().map(|r| r.id.as_str()));
        touched |= e.migrate_exits();
        if !e.script_id.is_empty() && !resources.scripts.iter().any(|s| s.id == e.script_id) {
            e.script_id.clear();
            e.sync_mode();
            touched = true;
        }
        changed += touched as usize;
    }
    if changed > 0 {
        store.write("profiles.json", &serde_json::to_vec_pretty(&profiles)?)?;
    }
    Ok(changed)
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
            &resources,
            false
        )
        .is_err());
    }
    #[test]
    fn rules_keep_profile_before_global_replace_match_target_and_disabled_ids() {
        let mut base: Value = serde_yaml::from_str("rules: ['MATCH,first', 'MATCH,last']").unwrap();
        let mut own = Rule::parse("DOMAIN,own.invalid,MATCH").unwrap();
        own.custom_exit = true;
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
            false,
        )
        .unwrap();
        assert_eq!(base["rules"][0], "DOMAIN,own.invalid,last");
        assert_eq!(base["rules"][1], "DOMAIN,global.invalid,REJECT");
        assert_eq!(base["rules"].as_sequence().unwrap().len(), 4);
    }
    #[test]
    fn added_rules_to_tailscale_wait_for_the_tailnet() {
        // task.dart _applyRulesAndGroups.
        let to_tailnet = Rule::parse("DOMAIN,host.ts.net,TAILSCALE").unwrap();
        let e = Extension { rules: vec![to_tailnet], ..Default::default() };
        let run = |tailnet: bool| {
            let mut base: Value = serde_yaml::from_str("rules: [\"MATCH,DIRECT\"]").unwrap();
            rules(&mut base, &e, &Resources::default(), tailnet).unwrap();
            base["rules"].as_sequence().unwrap().len()
        };
        assert_eq!(run(false), 1);
        assert_eq!(run(true), 2);
    }
    #[test]
    fn script_and_added_rules_run_together_and_old_modes_merge_once() {
        let resources = Resources {
            scripts: vec![Script {
                id: "s".into(),
                content: std::sync::Arc::new(
                    "function main(c){c.rules=['DOMAIN,script.invalid,DIRECT','MATCH,from-script'];return c}".into(),
                ),
                ..Default::default()
            }],
            rules: vec![Rule::parse("DOMAIN,global.invalid,REJECT").unwrap()],
            ..Default::default()
        };
        let mut e = Extension {
            script_id: "s".into(),
            rules: vec![Rule { custom_exit: true, ..Rule::parse("DOMAIN,own.invalid,MATCH").unwrap() }],
            ..Default::default()
        };
        let mut base: Value = serde_yaml::from_str("rules: ['MATCH,DIRECT']").unwrap();
        script(&mut base, &e, &resources).unwrap();
        rules(&mut base, &e, &resources, false).unwrap();
        let got: Vec<&str> = base["rules"].as_sequence().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(got, ["DOMAIN,own.invalid,from-script", "DOMAIN,global.invalid,REJECT", "DOMAIN,script.invalid,DIRECT", "MATCH,from-script"]);
        assert!(!e.merge_modes(["x"]), "a new profile is already merged");

        // An old script-mode profile skips the global rules it used to skip.
        let old: Extension = serde_json::from_str(r#"{"mode":"script","script_id":"s"}"#).unwrap();
        assert!(!old.merged);
        e = old.clone();
        assert!(e.merge_modes(resources.rules.iter().map(|r| r.id.as_str())));
        assert_eq!((e.mode.as_str(), e.script_id.as_str()), ("script", "s"));
        assert!(e.disabled_global.contains(&resources.rules[0].id));
        e.disabled_global.clear();
        assert!(!e.merge_modes(resources.rules.iter().map(|r| r.id.as_str())), "only once");
        assert!(e.disabled_global.is_empty());
        // An old standard-mode profile drops the script it never ran.
        let mut e: Extension = serde_json::from_str(r#"{"mode":"standard","script_id":"s"}"#).unwrap();
        assert!(e.merge_modes(["g"]));
        assert_eq!((e.mode.as_str(), e.script_id.as_str()), ("standard", ""));
        assert!(e.disabled_global.is_empty());
    }
    #[test]
    fn custom_exits_resolve_and_old_match_targets_migrate() {
        let targets = std::collections::BTreeMap::from([("Media".to_string(), "Gone".to_string()), ("AI".to_string(), "US".to_string()), ("Block".to_string(), "REJECT".to_string())]);
        let outbounds = HashSet::from(["US".to_string(), "Stream".to_string()]);
        assert_eq!(resolve_exit("AI", &targets, &outbounds, Some("Proxy")), "US");
        assert_eq!(resolve_exit("Block", &targets, &outbounds, None), "REJECT");
        // A picked target the profile no longer has goes as written, for the core to refuse.
        assert_eq!(resolve_exit("Media", &targets, &outbounds, Some("Proxy")), "Gone");
        assert_eq!(resolve_exit("Stream", &targets, &outbounds, Some("Proxy")), "Stream");
        assert_eq!(resolve_exit("Other", &targets, &outbounds, None), "DIRECT");

        let mut base: Value = serde_yaml::from_str("proxies: [{name: US, type: ss}]\nproxy-groups: [{name: Stream, type: select}]\nrules: ['MATCH,Proxy']").unwrap();
        let rule = |raw: &str| Rule { custom_exit: true, ..Rule::parse(raw).unwrap() };
        let e = Extension {
            rules: vec![rule("DOMAIN,a.invalid,AI"), rule("DOMAIN,b.invalid,Stream"), rule("DOMAIN,c.invalid,MATCH"), Rule::parse("DOMAIN,d.invalid,US").unwrap()],
            exit_targets: std::collections::BTreeMap::from([("AI".into(), "US".into())]),
            ..Default::default()
        };
        rules(&mut base, &e, &Resources::default(), false).unwrap();
        let got: Vec<&str> = base["rules"].as_sequence().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(got, ["DOMAIN,a.invalid,US", "DOMAIN,b.invalid,Stream", "DOMAIN,c.invalid,Proxy", "DOMAIN,d.invalid,US", "MATCH,Proxy"]);
        assert_eq!(custom_exits(&e.rules), ["AI", "Stream", "MATCH"]);
        // An exit mapped to TAILSCALE waits for the tailnet; one only named so does not.
        let e = Extension {
            rules: vec![rule("DOMAIN,a.invalid,Mesh"), rule("DOMAIN,b.invalid,TAILSCALE"), Rule::parse("DOMAIN,c.invalid,TAILSCALE").unwrap()],
            exit_targets: std::collections::BTreeMap::from([("Mesh".into(), "TAILSCALE".into())]),
            ..Default::default()
        };
        let sent = |tailnet: bool| {
            let mut base: Value = serde_yaml::from_str("rules: ['MATCH,DIRECT']").unwrap();
            rules(&mut base, &e, &Resources::default(), tailnet).unwrap();
            base["rules"].as_sequence().unwrap().iter().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(sent(false), ["DOMAIN,b.invalid,DIRECT", "MATCH,DIRECT"]);
        assert_eq!(sent(true), ["DOMAIN,a.invalid,TAILSCALE", "DOMAIN,b.invalid,DIRECT", "DOMAIN,c.invalid,TAILSCALE", "MATCH,DIRECT"]);
        let defined = HashSet::from(["US".to_string()]);
        assert!(outbound_defined("REJECT-TINYGIF", &defined, &[]) && outbound_defined("US", &defined, &[]));
        assert!(!outbound_defined("TAILSCALE", &defined, &[]) && outbound_defined("TAILSCALE", &defined, &mesh_outbounds(true)));

        // v25: the MATCH placeholder becomes an exit and MATCH-TARGET its mapping.
        let mut old: Extension = serde_json::from_str(r#"{"match_target":" Proxy ","rules":[{"id":"1","action":"DOMAIN","content":"x","target":"MATCH"},{"id":"2","action":"DOMAIN","content":"y","target":"DIRECT"}]}"#).unwrap();
        assert!(old.migrate_exits());
        assert!(old.rules[0].custom_exit && !old.rules[1].custom_exit);
        assert_eq!(old.exit_targets.get("MATCH").map(String::as_str), Some("Proxy"));
        assert!(old.match_target.is_empty());
        assert!(!old.migrate_exits(), "only once");
        assert!(!serde_json::to_string(&old).unwrap().contains("match_target"));
    }
    #[test]
    fn new_rules_and_quick_actions_go_ahead_of_the_others() {
        let mut profiles = vec![crate::store::Profile { id: "1".into(), ..Default::default() }];
        let mut resources = Resources::default();
        let run = |action: &str, args: &[&str], profiles: &mut Vec<crate::store::Profile>, resources: &mut Resources| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            mutate(action, &args, "1", profiles, resources)
        };
        run("rule-save", &["profile", "", "DOMAIN,first.invalid,DIRECT", ""], &mut profiles, &mut resources).unwrap();
        run("rule-save", &["profile", "", "DOMAIN,second.invalid,DIRECT", ""], &mut profiles, &mut resources).unwrap();
        run("rule-presets", &["profile", "block-dot,block-quic"], &mut profiles, &mut resources).unwrap();
        let raws: Vec<String> = profiles[0].extension.rules.iter().map(Rule::raw).collect();
        assert_eq!(raws, [
            "AND,((NETWORK,UDP),(DST-PORT,443)),REJECT-DROP",
            "DST-PORT,853,REJECT",
            "DOMAIN,second.invalid,DIRECT",
            "DOMAIN,first.invalid,DIRECT",
        ]);
        run("rule-presets", &["global", "lan-direct"], &mut profiles, &mut resources).unwrap();
        assert_eq!(resources.rules.len(), 2);
        assert!(run("rule-presets", &["profile", ""], &mut profiles, &mut resources).is_err());
        // added_rules.dart delAll: the selected rules go at once.
        let ids: Vec<String> = profiles[0].extension.rules.iter().map(|r| r.id.clone()).collect();
        run("rule-delete", &["profile", &format!("{},{}", ids[0], ids[2])], &mut profiles, &mut resources).unwrap();
        let raws: Vec<String> = profiles[0].extension.rules.iter().map(Rule::raw).collect();
        assert_eq!(raws, ["DST-PORT,853,REJECT", "DOMAIN,first.invalid,DIRECT"]);
        let ids: Vec<String> = resources.rules.iter().map(|r| r.id.clone()).collect();
        run("rule-delete", &["global", &ids.join(",")], &mut profiles, &mut resources).unwrap();
        assert!(resources.rules.is_empty());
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
