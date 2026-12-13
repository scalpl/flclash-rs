//! A custom profile's rule form, ported from FlClash be847366
//! `lib/views/profiles/custom/rules.dart` (_AddOrEditRuleView,
//! _ruleSaveError), `models/clash_config.dart` (Rule.parse / rawValue /
//! payloadError / _parseRanges) and `providers/state/custom.dart`
//! (customRuleIssues). The rule list is the profile's `rules`.
use crate::proxy_form::Row;
use anyhow::{bail, Result};

/// RuleAction.hasParams.
const PARAMS: &[&str] = &["GEOIP", "IP-ASN", "IP-CIDR", "IP-CIDR6", "IP-SUFFIX", "RULE-SET"];
/// RuleAction.hasCommaPayload.
const COMMA: &[&str] = &["AND", "OR", "NOT", "SUB-RULE", "DOMAIN-REGEX", "PROCESS-NAME-REGEX", "PROCESS-PATH-REGEX"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleLine {
    pub action: String,
    /// The payload, or the rule set's name for RULE-SET.
    pub content: String,
    pub target: String,
    pub no_resolve: bool,
    pub src: bool,
}

impl RuleLine {
    /// Rule.parse: the action, payload, target and params of a line.
    pub fn parse(raw: &str) -> Self {
        let fields: Vec<&str> = raw.split(',').map(str::trim).collect();
        let action = fields[0].to_ascii_uppercase();
        let rest = &fields[1..];
        let (content, target, params): (String, String, &[&str]) = if action == "MATCH" {
            (String::new(), rest.first().unwrap_or(&"").to_string(), &[])
        } else if COMMA.contains(&action.as_str()) {
            let content = if rest.len() > 1 { rest[..rest.len() - 1].join(",") } else { String::new() };
            (content, rest.last().unwrap_or(&"").to_string(), &[])
        } else {
            (
                rest.first().unwrap_or(&"").to_string(),
                rest.get(1).unwrap_or(&"").to_string(),
                rest.get(2..).unwrap_or_default(),
            )
        };
        Self { action, content, target, no_resolve: params.contains(&"no-resolve"), src: params.contains(&"src") }
    }

    /// Rule.rawValue.
    pub fn raw(&self) -> String {
        let mut parts = vec![self.action.clone()];
        if self.action != "MATCH" && !self.content.is_empty() {
            parts.push(self.content.clone());
        }
        if !self.target.is_empty() {
            parts.push(self.target.clone());
        }
        if PARAMS.contains(&self.action.as_str()) {
            if self.src {
                parts.push("src".into());
            }
            if self.no_resolve {
                parts.push("no-resolve".into());
            }
        }
        parts.join(",")
    }

    /// Rule.payloadError.
    pub fn payload_error(&self) -> Option<&'static str> {
        let payload = self.content.trim();
        if payload.is_empty() || self.action == "MATCH" || self.action == "RULE-SET" {
            return None;
        }
        match self.action.as_str() {
            "NETWORK" => (!["tcp", "udp"].contains(&payload.to_ascii_lowercase().as_str())).then_some("仅支持 tcp 或 udp"),
            "DST-PORT" | "SRC-PORT" | "IN-PORT" | "UID" => ranges(payload).is_none().then_some("请输入数字或范围，如 80 或 8000-9000，多个用 / 分隔"),
            "DSCP" => match ranges(payload) {
                None => Some("请输入数字或范围，如 80 或 8000-9000，多个用 / 分隔"),
                Some(bounds) if bounds.iter().any(|b| *b > 63) => Some("DSCP 标记不能超过 63"),
                _ => None,
            },
            _ => None,
        }
    }

    /// _ruleSaveError.
    pub fn save_error(&self) -> Option<String> {
        if self.action == "SUB-RULE" {
            return Some(format!("{} 是一个无效的SUB_RULE", self.target));
        }
        if let Some(e) = self.payload_error() {
            return Some(e.into());
        }
        if self.action != "MATCH" && self.content.trim().is_empty() {
            return Some(if self.action == "RULE-SET" { "规则集不能为空".into() } else { "内容不能为空".into() });
        }
        if self.target.trim().is_empty() {
            return Some("分流策略不能为空".into());
        }
        None
    }
}

/// features/form/rule_preset.dart RulePreset: key, label, rules.
pub const PRESETS: &[(&str, &str, &[&str])] = &[
    ("block-quic", "屏蔽 QUIC", &["AND,((NETWORK,UDP),(DST-PORT,443)),REJECT-DROP"]),
    ("block-stun", "屏蔽 STUN", &["AND,((NETWORK,UDP),(DST-PORT,3478/19302)),REJECT-DROP"]),
    ("block-dot", "屏蔽 DNS over TLS", &["DST-PORT,853,REJECT"]),
    // Connecting to 0.0.0.0 or :: also reaches a local listener.
    (
        "block-loopback",
        "防止代理回环",
        &[
            "IP-CIDR,127.0.0.0/8,REJECT,no-resolve",
            "IP-CIDR,0.0.0.0/32,REJECT,no-resolve",
            "IP-CIDR6,::1/128,REJECT,no-resolve",
            "IP-CIDR6,::/128,REJECT,no-resolve",
            "AND,((IN-TYPE,TUN),(DST-PORT,853)),REJECT",
        ],
    ),
    ("lan-direct", "局域网直连", &["GEOSITE,private,DIRECT", "GEOIP,LAN,DIRECT,no-resolve"]),
    ("system-services-direct", "Apple 与 Microsoft 直连", &["GEOSITE,apple,DIRECT", "GEOSITE,microsoft,DIRECT"]),
    (
        "bittorrent-direct",
        "BT 下载直连",
        &[
            "GEOSITE,category-public-tracker,DIRECT",
            "GEOSITE,category-pt,DIRECT",
            r"PROCESS-NAME-REGEX,(?i)^(qbittorrent|transmission.*|deluge.*|aria2c|motrix|utorrent|bitcomet)(\.exe)?$,DIRECT",
        ],
    ),
];

/// _RulePresetSheetState._handleConfirm: the chosen presets' rules in
/// preset order.
pub fn preset_rules(keys: &[&str]) -> Vec<String> {
    PRESETS
        .iter()
        .filter(|(k, _, _)| keys.contains(k))
        .flat_map(|(_, _, rules)| rules.iter().map(|r| r.to_string()))
        .collect()
}

/// encodeRuleList: one YAML list item per rule, quoted only when a plain
/// scalar would not read back.
pub fn encode_list(rules: &[String]) -> String {
    rules
        .iter()
        .map(|r| {
            if r.contains(": ") || r.contains(" #") || r.ends_with(':') {
                format!("- '{}'\n", r.replace('\'', "''"))
            } else {
                format!("- {r}\n")
            }
        })
        .collect()
}

/// decodeRuleList with CustomRulesView._handleQuickEdit's checks: blank
/// lines, comments and a `rules:` header are skipped, SUB-RULE lines are
/// dropped, and the first bad line fails the whole edit.
pub fn decode_list(content: &str) -> Result<Vec<String>> {
    let mut rules = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let text = line.trim();
        let header = text.strip_suffix(':').or(text.strip_suffix('：')).is_some_and(|h| h.trim().eq_ignore_ascii_case("rules"));
        if text.is_empty() || text.starts_with('#') || header {
            continue;
        }
        let item = text.strip_prefix('-').map(str::trim_start).unwrap_or(text);
        let value = if item.starts_with('\'') || item.starts_with('"') {
            match serde_yaml::from_str::<serde_yaml::Value>(item) {
                Ok(serde_yaml::Value::String(s)) => s,
                _ => item.to_string(),
            }
        } else {
            match item.find(" #") {
                Some(i) => item[..i].trim_end().to_string(),
                None => item.to_string(),
            }
        };
        let kind = value.split(',').next().unwrap_or("").trim().to_ascii_uppercase();
        if !crate::configuration::ACTIONS.contains(&kind.as_str()) {
            bail!("第 {} 行：规则必须以受支持的类型开头，例如 DOMAIN,example.com,DIRECT", index + 1);
        }
        let rule = RuleLine::parse(&value);
        if rule.action == "SUB-RULE" {
            continue;
        }
        if let Some(error) = rule.save_error() {
            bail!("第 {} 行：{error}", index + 1);
        }
        rules.push(rule.raw());
    }
    Ok(rules)
}

/// _parseRanges.
fn ranges(payload: &str) -> Option<Vec<u64>> {
    if payload == "*" {
        return None;
    }
    let normalized = payload.replace(',', "/");
    let segments: Vec<&str> = normalized.split('/').collect();
    if segments.len() > 28 {
        return None;
    }
    let mut bounds = Vec::new();
    for segment in segments.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let parts: Vec<&str> = segment.split('-').collect();
        if parts.len() > 2 {
            return None;
        }
        for part in parts {
            let cleaned: String = part.chars().filter(|c| !matches!(c, '[' | ']' | ' ')).collect();
            bounds.push(cleaned.parse::<u64>().ok()?);
        }
    }
    (!bounds.is_empty()).then_some(bounds)
}

/// customRuleIssues for the list: a missing rule set or target.
pub fn issue(raw: &str, context: &crate::group_form::Context) -> Option<String> {
    let rule = RuleLine::parse(raw);
    if let Some(e) = rule.payload_error() {
        return Some(e.into());
    }
    let sets = crate::config_references::rule_sets(&serde_yaml::Value::Mapping(
        [("rules".into(), serde_yaml::Value::Sequence(vec![raw.into()]))].into_iter().collect(),
    ));
    let mut sets: Vec<_> = sets.into_iter().collect();
    sets.sort();
    if let Some(missing) = sets.into_iter().find(|s| !context.rule_sets.contains(s)) {
        return Some(format!("{missing} 不是有效的规则集"));
    }
    if rule.action == "SUB-RULE" {
        return Some(format!("{} 是一个无效的SUB_RULE", rule.target));
    }
    (!valid_target(&rule.target, context)).then(|| format!("{} 是一个无效的策略", rule.target))
}

fn valid_target(target: &str, context: &crate::group_form::Context) -> bool {
    target == "GLOBAL"
        || crate::group_form::RESERVED.contains(&target)
        || context.groups.iter().any(|(n, _, _)| n == target)
        || context.nodes.iter().any(|(n, _)| n == target)
}

pub struct RuleForm {
    pub rule: RuleLine,
    new: bool,
    context: crate::group_form::Context,
}

impl RuleForm {
    pub fn open(raw: &str, context: crate::group_form::Context) -> Self {
        let new = raw.trim().is_empty();
        let rule = if new { RuleLine { action: "DOMAIN".into(), ..Default::default() } } else { RuleLine::parse(raw) };
        Self { rule, new, context }
    }

    pub fn code(&self) -> String {
        self.rule.raw()
    }

    pub fn issues(&self, submitted: bool) -> Vec<String> {
        if self.new && !submitted {
            return Vec::new();
        }
        self.rule.save_error().into_iter().collect()
    }

    pub fn rows(&self) -> Vec<Row> {
        let r = &self.rule;
        let header = |title: &str| Row { kind: "header".into(), title: title.into(), ..Default::default() };
        let mut rows = vec![header("基础信息")];
        let actions: Vec<String> = crate::configuration::ACTIONS.iter().filter(|a| **a != "SUB-RULE").map(|a| a.to_string()).collect();
        rows.push(Row { kind: "rule-type".into(), key: "action".into(), title: "代理类型".into(), value: r.action.clone(), choices: actions, ..Default::default() });
        if r.action == "RULE-SET" {
            let mut choices = vec!["请选择规则集".to_string()];
            choices.extend(self.context.rule_sets.iter().cloned());
            let invalid = !r.content.is_empty() && !self.context.rule_sets.contains(&r.content);
            if invalid {
                choices.push(r.content.clone());
            }
            let value = if r.content.is_empty() { choices[0].clone() } else { r.content.clone() };
            rows.push(Row { kind: "choice".into(), key: "rule-set".into(), title: "规则集".into(), value, choices, invalid, ..Default::default() });
        } else if r.action != "MATCH" {
            rows.push(Row { kind: "text".into(), key: "content".into(), title: "内容".into(), value: r.content.clone(), hint: "输入规则内容".into(), invalid: r.payload_error().is_some(), ..Default::default() });
        }
        // The target picker: basic strategies (and GLOBAL), groups, local proxies.
        let mut choices = vec!["请选择分流策略".to_string()];
        let groups: Vec<&String> = self.context.groups.iter().map(|(n, _, _)| n).collect();
        choices.extend(crate::group_form::RESERVED.iter().chain(&["GLOBAL"]).filter(|n| !groups.iter().any(|g| g == *n)).map(|n| n.to_string()));
        let mut heads = vec!["基础策略".to_string(); choices.len()];
        let mut notes = vec![String::new(); choices.len()];
        choices.extend(groups.iter().map(|g| g.to_string()));
        heads.resize(choices.len(), "规则目标".into());
        notes.extend(self.context.groups.iter().map(|(_, kind, _)| kind.clone()));
        choices.extend(self.context.nodes.iter().map(|(n, _)| n.clone()));
        heads.resize(choices.len(), "本地代理".into());
        notes.extend(self.context.nodes.iter().map(|(_, kind)| kind.clone()));
        let invalid = !r.target.is_empty() && !valid_target(&r.target, &self.context);
        if invalid {
            choices.push(r.target.clone());
        }
        let value = if r.target.is_empty() { choices[0].clone() } else { r.target.clone() };
        rows.push(Row { kind: "choice".into(), key: "target".into(), title: "分流策略".into(), value, choices, heads, notes, invalid, ..Default::default() });
        if PARAMS.contains(&r.action.as_str()) {
            rows.push(header("附加参数"));
            // The core turns no-resolve on with src, so the switch shows it on.
            rows.push(Row { kind: "toggle".into(), key: "no-resolve".into(), title: "不解析主机名".into(), value: (r.no_resolve || r.src).to_string(), ..Default::default() });
            rows.push(Row { kind: "toggle".into(), key: "src".into(), title: "匹配来源IP".into(), value: r.src.to_string(), ..Default::default() });
        }
        if !self.new {
            rows.push(Row { kind: "delete".into(), key: "delete".into(), title: "删除".into(), ..Default::default() });
        }
        rows
    }

    /// Applies a row edit; true when rows were added or removed.
    pub fn edit(&mut self, action: &str, key: &str, value: &str) -> Result<bool> {
        let r = &mut self.rule;
        match (action, key) {
            ("choice", "action") => {
                if !crate::configuration::ACTIONS.contains(&value) || value == "SUB-RULE" {
                    bail!("未知规则类型");
                }
                let was_set = r.action == "RULE-SET";
                r.action = value.into();
                // A rule set's name is no payload for another type.
                if was_set != (value == "RULE-SET") {
                    r.content.clear();
                }
                Ok(true)
            }
            ("choice", "rule-set") => {
                r.content = if value == "请选择规则集" { String::new() } else { value.into() };
                Ok(false)
            }
            ("choice", "target") => {
                r.target = if value == "请选择分流策略" { String::new() } else { value.into() };
                Ok(false)
            }
            ("text", "content") => {
                r.content = value.trim().into();
                Ok(false)
            }
            ("toggle", "no-resolve") => {
                if !r.src {
                    r.no_resolve = value == "true";
                }
                Ok(true)
            }
            ("toggle", "src") => {
                r.src = value == "true";
                Ok(true)
            }
            _ => bail!("未知操作"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> crate::group_form::Context {
        crate::group_form::Context {
            nodes: vec![("HK".into(), "ss".into())],
            groups: vec![("Main".into(), "select".into(), vec![])],
            providers: vec![],
            rule_sets: vec!["ads".into()],
        }
    }
    #[test]
    fn lines_parse_and_render_like_rule_dart() {
        for line in ["DOMAIN,a.invalid,Main", "MATCH,Main", "AND,((DOMAIN,a),(NETWORK,UDP)),Main", "IP-CIDR,10.0.0.0/8,DIRECT,src,no-resolve", "RULE-SET,ads,REJECT"] {
            assert_eq!(RuleLine::parse(line).raw(), line);
        }
        // Params only belong to the types that take them.
        let mut rule = RuleLine::parse("DOMAIN,a.invalid,Main,no-resolve");
        assert_eq!(rule.raw(), "DOMAIN,a.invalid,Main");
        rule.action = "GEOIP".into();
        assert_eq!(rule.raw(), "GEOIP,a.invalid,Main,no-resolve");
    }
    #[test]
    fn payload_and_save_errors_follow_upstream() {
        let err = |line: &str| RuleLine::parse(line).save_error();
        assert_eq!(err("NETWORK,icmp,Main").as_deref(), Some("仅支持 tcp 或 udp"));
        assert_eq!(err("NETWORK,UDP,Main"), None);
        assert_eq!(err("DST-PORT,80/443/8000-9000,Main"), None);
        assert!(err("DST-PORT,*,Main").is_some());
        assert!(err("UID,abc,Main").is_some());
        assert_eq!(err("DSCP,64,Main").as_deref(), Some("DSCP 标记不能超过 63"));
        assert_eq!(err("DOMAIN,,Main").as_deref(), Some("内容不能为空"));
        assert_eq!(err("RULE-SET,,Main").as_deref(), Some("规则集不能为空"));
        assert_eq!(err("DOMAIN,a.invalid").as_deref(), Some("分流策略不能为空"));
        assert_eq!(err("MATCH,Main"), None);
        let ctx = context();
        assert_eq!(issue("RULE-SET,lost,Main", &ctx).as_deref(), Some("lost 不是有效的规则集"));
        assert_eq!(issue("AND,((RULE-SET,lost),(NETWORK,UDP)),Main", &ctx).as_deref(), Some("lost 不是有效的规则集"));
        assert_eq!(issue("DOMAIN,a,Gone", &ctx).as_deref(), Some("Gone 是一个无效的策略"));
        assert_eq!(issue("DOMAIN,a,GLOBAL", &ctx), None);
        assert_eq!(issue("DOMAIN,a,HK", &ctx), None);
    }
    #[test]
    fn presets_and_quick_edit_follow_upstream() {
        assert_eq!(preset_rules(&["lan-direct", "block-dot"]), ["DST-PORT,853,REJECT", "GEOSITE,private,DIRECT", "GEOIP,LAN,DIRECT,no-resolve"]);
        for (_, _, rules) in PRESETS {
            for rule in *rules {
                assert_eq!(RuleLine::parse(rule).raw(), *rule);
                assert_eq!(RuleLine::parse(rule).save_error(), None, "{rule}");
            }
        }
        let rules = vec!["DOMAIN,a.invalid,Main".to_string(), "DOMAIN-REGEX,^a: b$,Main".to_string()];
        let text = encode_list(&rules);
        assert_eq!(text, "- DOMAIN,a.invalid,Main\n- 'DOMAIN-REGEX,^a: b$,Main'\n");
        assert_eq!(decode_list(&text).unwrap(), rules);
        let edited = "rules:\n# a comment\n- DOMAIN,a.invalid,Main # trailing\n\nSUB-RULE,(NETWORK,tcp),sub\nmatch,Main\n";
        assert_eq!(decode_list(edited).unwrap(), ["DOMAIN,a.invalid,Main", "MATCH,Main"]);
        assert_eq!(decode_list("- DOMAIN,a,Main\n- BOGUS,x,Main").unwrap_err().to_string(), "第 2 行：规则必须以受支持的类型开头，例如 DOMAIN,example.com,DIRECT");
        assert_eq!(decode_list("NETWORK,icmp,Main").unwrap_err().to_string(), "第 1 行：仅支持 tcp 或 udp");
    }
    #[test]
    fn form_rows_and_edits_follow_add_or_edit_rule_view() {
        let mut form = RuleForm::open("", context());
        assert!(form.issues(false).is_empty());
        assert_eq!(form.issues(true), ["内容不能为空"]);
        let rows = form.rows();
        let keys: Vec<_> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["", "action", "content", "target"], "a new rule has no delete");
        let targets = &rows[3].choices;
        assert_eq!(&targets[..2], ["请选择分流策略", "DIRECT"]);
        assert!(targets.contains(&"GLOBAL".into()) && targets.contains(&"Main".into()) && targets.contains(&"HK".into()));
        form.edit("text", "content", " a.invalid ").unwrap();
        form.edit("choice", "target", "Main").unwrap();
        assert_eq!(form.code(), "DOMAIN,a.invalid,Main");
        assert!(form.edit("choice", "action", "RULE-SET").unwrap());
        assert_eq!(form.rows()[2].key, "rule-set");
        assert_eq!(form.issues(true), ["规则集不能为空"]);
        form.edit("choice", "rule-set", "ads").unwrap();
        form.edit("toggle", "src", "true").unwrap();
        // With src on, no-resolve shows on and cannot be turned off.
        form.edit("toggle", "no-resolve", "false").unwrap();
        let rows = form.rows();
        assert_eq!(rows.iter().find(|r| r.key == "no-resolve").unwrap().value, "true");
        assert_eq!(form.code(), "RULE-SET,ads,Main,src");
        assert!(form.edit("choice", "action", "SUB-RULE").is_err());
        let existing = RuleForm::open("RULE-SET,lost,Gone", context());
        let rows = existing.rows();
        assert!(rows.iter().any(|r| r.key == "rule-set" && r.invalid && r.value == "lost"));
        assert!(rows.iter().any(|r| r.key == "target" && r.invalid && r.value == "Gone"));
        assert_eq!(rows.last().unwrap().kind, "delete");
    }
}
