//! A custom profile's proxy group form, ported from FlClash be847366
//! `lib/views/profiles/custom/groups.dart` (EditProxyGroupView,
//! _GroupOption), `members.dart` (_GroupMembers, _MemberPicker) and
//! `providers/state/custom.dart:proxyGroupIssues`, writing the group the way
//! `ProxyGroup.definition` does (shared with the import's `import_group`).
//!
//! Adaptations: a member drags within its own run (proxies and providers,
//! filters, exclude filters), whose order the config keeps; upstream also
//! remembers how the runs interleave (`memberLayout`), which is display-only
//! and no config carries. Dialer loops are left to the core check of the
//! save. Keys this form does not know stay in the group.
use crate::proxy_form::Row;
use anyhow::{bail, Result};
use serde::Deserialize;
use serde_yaml::{Mapping, Value};

/// GroupType.selectableValues: the core refuses a relay group, so an existing
/// one stays readable but none is offered.
pub const TYPES: &[&str] = &["select", "url-test", "fallback", "load-balance", "smart"];
const RELAY: &str = "relay";
pub const STRATEGIES: &[&str] = &["consistent-hashing", "round-robin", "sticky-sessions"];
/// custom.dart reservedProxyNames / RuleTarget.baseTargetNames.
pub const RESERVED: &[&str] = &["DIRECT", "REJECT", "REJECT-DROP", "PASS", "PASS-RULE", "COMPATIBLE"];
const DEFAULT_EMPTY_FALLBACK: &str = "COMPATIBLE";
const IN_USER_HASH_KEY: &str = "in-user";

/// `_GroupOption`: key, label, section.
const OPTIONS: &[(&str, &str, &str)] = &[
    ("empty-fallback", "空组兜底", "其他"),
    ("url", "测速链接", "健康检查"),
    ("interval", "测试间隔", "健康检查"),
    ("timeout", "超时", "健康检查"),
    ("max-failed-times", "最大失败次数", "健康检查"),
    ("lazy", "使用时测试", "健康检查"),
    ("expected-status", "预期状态", "健康检查"),
    ("tolerance", "容差", "健康检查"),
    ("default-selected", "默认选中", "其他"),
    ("strategy", "策略", "其他"),
    ("hash-key", "按入站用户哈希", "其他"),
    ("hidden", "从列表中隐藏", "其他"),
    ("disable-udp", "禁用UDP", "其他"),
];
/// The keys `ProxyGroup` models; anything else is kept as it was.
const KNOWN: &[&str] = &[
    "name", "type", "proxies", "use", "use-position", "url", "interval", "timeout",
    "max-failed-times", "empty-fallback", "lazy", "disable-udp", "filter", "exclude-filter",
    "exclude-type", "expected-status", "include-all", "include-all-proxies",
    "include-all-providers", "hidden", "icon", "tolerance", "default-selected", "strategy",
    "hash-key", "policy-priority",
];

/// What the rest of the profile offers the form (customProfileDataProvider).
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq)]
#[serde(default)]
pub struct Context {
    /// Local nodes: (name, type).
    pub nodes: Vec<(String, String)>,
    /// The profile's groups: (name, type, proxies).
    pub groups: Vec<(String, String, Vec<String>)>,
    /// Subscriptions a group may `use`.
    pub providers: Vec<String>,
    /// Rule sets a rule may name: the shared ones and the profile's own.
    pub rule_sets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Member {
    Proxy(String),
    Provider(String),
}

pub struct GroupForm {
    /// The group's saved name ("" for a new one), whose own entry in the
    /// context is not another group.
    original: String,
    previous: Mapping,
    pub name: String,
    pub kind: String,
    pub icon: String,
    run: Vec<Member>,
    include_all_proxies: bool,
    include_all_providers: bool,
    filter: Vec<String>,
    exclude_filter: Vec<String>,
    options: Mapping,
    shown: Vec<&'static str>,
    context: Context,
    presets: Vec<crate::filters::Filter>,
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

impl GroupForm {
    pub fn open(original: &str, yaml: &str, context: Context, presets: Vec<crate::filters::Filter>) -> Result<Self> {
        let previous = match serde_yaml::from_str::<Value>(yaml)? {
            Value::Mapping(m) => m,
            Value::Null => Mapping::new(),
            _ => bail!("策略组代码需要 YAML 对象"),
        };
        let get = |k: &str| previous.get(k);
        let list = |k: &str| -> Vec<String> {
            get(k).and_then(Value::as_sequence).map(|s| s.iter().filter_map(text).collect()).unwrap_or_default()
        };
        let proxies = list("proxies");
        let used = list("use");
        let positions = get("use-position").and_then(Value::as_mapping).cloned().unwrap_or_default();
        // _GroupMembers.runOf: each provider sits before the proxy its
        // use-position names, the rest after all proxies.
        let mut before: Vec<Vec<Member>> = vec![Vec::new(); proxies.len() + 1];
        for name in &used {
            let at = positions
                .get(name.as_str())
                .and_then(Value::as_i64)
                .map(|p| (p.max(0) as usize).min(proxies.len()))
                .unwrap_or(proxies.len());
            before[at].push(Member::Provider(name.clone()));
        }
        let mut run = Vec::new();
        for (i, providers) in before.into_iter().enumerate() {
            run.extend(providers);
            if let Some(p) = proxies.get(i) {
                run.push(Member::Proxy(p.clone()));
            }
        }
        let all = get("include-all") == Some(&Value::Bool(true));
        let mut options = Mapping::new();
        for (key, _, _) in OPTIONS {
            if let Some(v) = get(key).filter(|v| !v.is_null()) {
                options.insert((*key).into(), v.clone());
            }
        }
        let kind = get("type").and_then(text).filter(|k| k == RELAY || TYPES.contains(&k.as_str())).unwrap_or_else(|| "select".into());
        let mut form = Self {
            original: original.into(),
            name: get("name").and_then(text).unwrap_or_default(),
            kind,
            icon: get("icon").and_then(text).unwrap_or_default(),
            run,
            include_all_proxies: all || get("include-all-proxies") == Some(&Value::Bool(true)),
            include_all_providers: all || get("include-all-providers") == Some(&Value::Bool(true)),
            filter: get("filter").and_then(text).map(|f| crate::filters::parts(&f)).unwrap_or_default(),
            exclude_filter: get("exclude-filter").and_then(text).map(|f| crate::filters::parts(&f)).unwrap_or_default(),
            options,
            shown: Vec::new(),
            previous,
            context,
            presets,
        };
        form.shown = OPTIONS.iter().map(|(k, _, _)| *k).filter(|k| form.options.contains_key(*k)).collect();
        Ok(form)
    }

    /// A new group has no saved name and nothing to delete.
    pub fn is_new(&self) -> bool {
        self.original.is_empty()
    }

    fn strategy(&self) -> Option<String> {
        self.options.get("strategy").and_then(text)
    }

    /// `_GroupOption.appliesTo`.
    fn applies(&self, key: &str) -> bool {
        match key {
            "tolerance" => matches!(self.kind.as_str(), "url-test" | "smart"),
            "default-selected" => self.kind == "select",
            "strategy" => self.kind == "load-balance",
            "hash-key" => self.kind == "load-balance" && self.strategy().as_deref() != Some("round-robin"),
            _ => true,
        }
    }

    fn proxies(&self) -> Vec<String> {
        self.run.iter().filter_map(|m| if let Member::Proxy(p) = m { Some(p.clone()) } else { None }).collect()
    }
    fn used(&self) -> Vec<String> {
        self.run.iter().filter_map(|m| if let Member::Provider(p) = m { Some(p.clone()) } else { None }).collect()
    }

    /// ProxyGroup.definition: shown, applicable options only, and the
    /// unknown keys as they were.
    pub fn definition(&self) -> Mapping {
        let mut out = Mapping::new();
        out.insert("name".into(), self.name.trim().into());
        out.insert("type".into(), self.kind.clone().into());
        let proxies = self.proxies();
        if !proxies.is_empty() {
            out.insert("proxies".into(), proxies.iter().cloned().map(Value::from).collect());
        }
        let used = self.used();
        if !used.is_empty() {
            out.insert("use".into(), used.into_iter().map(Value::from).collect());
            // effectiveUsePosition: providers the core would list last anyway
            // need no position.
            let mut seen = 0;
            let mut positions = Mapping::new();
            for member in &self.run {
                match member {
                    Member::Proxy(_) => seen += 1,
                    Member::Provider(name) if seen < proxies.len() => {
                        positions.insert(name.clone().into(), (seen as i64).into());
                    }
                    Member::Provider(_) => {}
                }
            }
            if !positions.is_empty() {
                out.insert("use-position".into(), Value::Mapping(positions));
            }
        }
        for (key, _, _) in OPTIONS.iter().filter(|(k, _, _)| self.shown.contains(k) && self.applies(k)) {
            let Some(value) = self.options.get(*key) else { continue };
            // A text option added but left empty stays out.
            if value.as_str() == Some("") {
                continue;
            }
            out.insert((*key).into(), value.clone());
        }
        if let Some(f) = crate::filters::join(&self.filter) {
            out.insert("filter".into(), f.into());
        }
        if let Some(f) = crate::filters::join(&self.exclude_filter) {
            out.insert("exclude-filter".into(), f.into());
        }
        if self.include_all_proxies {
            out.insert("include-all-proxies".into(), true.into());
        }
        if self.include_all_providers {
            out.insert("include-all-providers".into(), true.into());
        }
        if !self.icon.trim().is_empty() {
            out.insert("icon".into(), self.icon.trim().into());
        }
        for (k, v) in &self.previous {
            if k.as_str().is_some_and(|k| !KNOWN.contains(&k)) || k.as_str() == Some("exclude-type") || (k.as_str() == Some("policy-priority") && self.kind == "smart") {
                out.insert(k.clone(), v.clone());
            }
        }
        out
    }

    /// groups.dart `_filtersOf`.
    pub fn filters(&self) -> [String; 2] {
        [&self.filter, &self.exclude_filter].map(|parts| crate::filters::join(parts).unwrap_or_default())
    }

    pub fn code(&self) -> String {
        serde_yaml::to_string(&Value::Mapping(self.definition())).unwrap_or_default()
    }

    fn others(&self) -> impl Iterator<Item = &(String, String, Vec<String>)> {
        self.context.groups.iter().filter(|(n, _, _)| self.original.is_empty() || *n != self.original)
    }

    /// proxyGroupIssues, less dialer loops.
    pub fn issues(&self, submitted: bool) -> Vec<String> {
        let mut issues = Vec::new();
        let name = self.name.trim();
        let new = self.original.is_empty();
        if name.is_empty() {
            if !new || submitted {
                issues.push("名称为空".into());
            }
        } else if RESERVED.contains(&name) {
            issues.push(format!("{name} 是内置策略名，不能在此使用"));
        } else if self.context.nodes.iter().any(|(n, _)| n == name) || self.others().any(|(n, _, _)| n == name) {
            issues.push(format!("名称 {name} 已被其他代理或策略组使用"));
        }
        let has_source = !self.run.is_empty()
            || self.include_all_proxies
            || (self.include_all_providers && self.others().any(|_| true) && !self.context.providers.is_empty());
        if !has_source && (!new || submitted) {
            issues.push("未选择任何代理或代理集，内核会拒绝该策略组".into());
        }
        let missing: Vec<_> = self
            .proxies()
            .into_iter()
            .filter(|p| {
                !RESERVED.contains(&p.as_str())
                    && p != "GLOBAL"
                    && !self.context.nodes.iter().any(|(n, _)| n == p)
                    && !self.others().any(|(n, _, _)| n == p)
            })
            .collect();
        if !missing.is_empty() {
            issues.push(format!("以下代理或策略不存在：{}", missing.join(", ")));
        }
        let missing: Vec<_> = self.used().into_iter().filter(|p| !self.context.providers.contains(p)).collect();
        if !missing.is_empty() {
            issues.push(format!("以下代理集不存在：{}", missing.join(", ")));
        }
        if let Some(path) = self.group_loop() {
            issues.push(format!("策略组之间存在循环引用：{}", path.join(" › ")));
        }
        if let Some(fallback) = self.options.get("empty-fallback").and_then(text).filter(|f| !f.is_empty()) {
            if self.shown.contains(&"empty-fallback")
                && !RESERVED.contains(&fallback.as_str())
                && !self.context.nodes.iter().any(|(n, _)| *n == fallback)
            {
                issues.push(format!("空组兜底只能是代理，{fallback} 不存在或是策略组"));
            }
        }
        issues
    }

    /// proxyGroupLoop: a path back to this group through group members.
    fn group_loop(&self) -> Option<Vec<String>> {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let members = |group: &str| -> Vec<String> {
            if group == name {
                return self.proxies();
            }
            self.others().find(|(n, _, _)| n == group).map(|(_, _, p)| p.clone()).unwrap_or_default()
        };
        let mut stack = vec![vec![name.clone()]];
        let mut seen = std::collections::HashSet::new();
        while let Some(path) = stack.pop() {
            for next in members(path.last().unwrap()) {
                if next == name {
                    let mut looped = path.clone();
                    looped.push(next);
                    return Some(looped);
                }
                if self.others().any(|(n, _, _)| *n == next) && seen.insert(next.clone()) {
                    let mut longer = path.clone();
                    longer.push(next);
                    stack.push(longer);
                }
            }
        }
        None
    }

    fn type_of(&self, name: &str) -> String {
        if let Some((_, t, _)) = self.others().find(|(n, _, _)| n == name) {
            return t.clone();
        }
        if let Some((_, t)) = self.context.nodes.iter().find(|(n, _)| n == name) {
            return t.clone();
        }
        if RESERVED.contains(&name) {
            return "基础策略".into();
        }
        String::new()
    }

    pub fn rows(&self, deletable: bool) -> Vec<Row> {
        let header = |title: &str| Row { kind: "header".into(), title: title.into(), ..Default::default() };
        let mut rows = vec![header("常规")];
        rows.push(Row { kind: "text".into(), key: "name".into(), title: "名称".into(), value: self.name.clone(), hint: "必填".into(), invalid: self.name.trim().is_empty(), ..Default::default() });
        rows.push(Row { kind: "choice".into(), key: "type".into(), title: "代理类型".into(), value: self.kind.clone(), choices: TYPES.iter().map(|s| s.to_string()).collect(), ..Default::default() });
        // _buildIconItem: the picker opens from the row (icon.dart).
        let hint = if self.icon.starts_with("data:") { "本地图片".to_string() } else { crate::icon_sets::url_file_name(&self.icon) };
        rows.push(Row { kind: "icon".into(), key: "icon".into(), title: "图标".into(), value: self.icon.clone(), hint, ..Default::default() });

        rows.push(header("节点"));
        let preset_of = |part: &str| self.presets.iter().find(|f| f.regex == part).map(|f| f.label.clone());
        for (i, member) in self.run.iter().enumerate() {
            let (title, chip, invalid) = match member {
                Member::Proxy(p) => {
                    let kind = self.type_of(p);
                    (p.clone(), kind.clone(), kind.is_empty() && p != "GLOBAL")
                }
                Member::Provider(p) => (p.clone(), "代理集".to_string(), !self.context.providers.contains(p)),
            };
            rows.push(Row { kind: "member".into(), key: format!("run:{i}"), title, value: chip, removable: true, invalid, sort: ("members", i, self.run.len()), ..Default::default() });
        }
        if self.include_all_proxies {
            rows.push(Row { kind: "member".into(), key: "all-proxies".into(), title: "全部被引用的代理".into(), value: "自动包含".into(), removable: true, ..Default::default() });
        }
        if self.include_all_providers {
            rows.push(Row { kind: "member".into(), key: "all-providers".into(), title: "全部被引用的代理集".into(), value: "自动包含".into(), removable: true, ..Default::default() });
        }
        for (kind, chip, parts) in [("filter", "筛选", &self.filter), ("exclude", "排除筛选", &self.exclude_filter)] {
            for (i, part) in parts.iter().enumerate() {
                rows.push(Row { kind: "member".into(), key: format!("{kind}:{i}"), title: preset_of(part).unwrap_or_else(|| part.clone()), value: chip.into(), removable: true, sort: (kind, i, parts.len()), ..Default::default() });
            }
        }
        // _MemberPicker categories.
        let taken: Vec<String> = self.proxies();
        let mut choices = vec!["添加节点".to_string()];
        let mut keys = Vec::new();
        let mut offer = |label: String, key: String| {
            choices.push(label);
            keys.push(key);
        };
        for name in RESERVED.iter().filter(|n| !taken.iter().any(|t| t == *n)) {
            offer(format!("基础策略 · {name}"), format!("proxy:{name}"));
        }
        if !self.context.nodes.is_empty() && !self.include_all_proxies {
            offer("自动包含 · 全部被引用的代理".into(), "all-proxies".into());
        }
        if !self.context.providers.is_empty() && !self.include_all_providers {
            offer("自动包含 · 全部被引用的代理集".into(), "all-providers".into());
        }
        for (name, _) in self.context.nodes.iter().filter(|(n, _)| !taken.contains(n)) {
            offer(format!("本地代理 · {name}"), format!("proxy:{name}"));
        }
        let own = self.name.trim();
        for (name, _, _) in self.others().filter(|(n, _, _)| !taken.contains(n) && n != own) {
            offer(format!("策略组 · {name}"), format!("proxy:{name}"));
        }
        let used = self.used();
        for name in self.context.providers.iter().filter(|p| !used.contains(p)) {
            offer(format!("代理集 · {name}"), format!("provider:{name}"));
        }
        for (kind, chip, applied) in [("filter", "筛选", &self.filter), ("exclude", "排除筛选", &self.exclude_filter)] {
            let value = applied.join("`");
            for preset in self.presets.iter().filter(|p| !p.is_applied_to(&value)) {
                offer(format!("{chip} · {}", preset.label), format!("{kind}-preset:{}", preset.label));
            }
        }
        rows.push(Row { kind: "add".into(), title: "添加节点".into(), choices, keys, ..Default::default() });

        rows.push(header("选项"));
        let applicable: Vec<_> = OPTIONS.iter().filter(|(k, _, _)| self.applies(k)).collect();
        for (key, title, _) in applicable.iter().filter(|(k, _, _)| self.shown.contains(k)) {
            let value = self.options.get(*key);
            let row = |kind: &str, value: String| Row { kind: kind.into(), key: (*key).into(), title: (*title).into(), value, hint: "可选".into(), removable: true, ..Default::default() };
            let number = value.and_then(Value::as_i64).map(|v| v.to_string()).unwrap_or_default();
            let flag = |default: bool| value.and_then(Value::as_bool).unwrap_or(default).to_string();
            rows.push(match *key {
                "empty-fallback" => {
                    let current = value.and_then(text).filter(|v| !v.is_empty()).unwrap_or_else(|| DEFAULT_EMPTY_FALLBACK.into());
                    let mut choices: Vec<String> = RESERVED.iter().map(|s| s.to_string()).collect();
                    let mut heads = vec!["基础策略".to_string(); choices.len()];
                    choices.extend(self.context.nodes.iter().map(|(n, _)| n.clone()));
                    heads.resize(choices.len(), "代理".into());
                    if !choices.contains(&current) {
                        choices.push(current.clone());
                    }
                    Row { choices, heads, ..row("choice", current) }
                }
                "url" | "expected-status" => row("text", value.and_then(text).unwrap_or_default()),
                "interval" => Row { title: "测试间隔 (s)".into(), ..row("number", number) },
                "timeout" => Row { title: "超时 (ms)".into(), ..row("number", number) },
                "tolerance" => Row { title: "容差 (ms)".into(), ..row("number", number) },
                "max-failed-times" => row("number", number),
                "lazy" => row("toggle", flag(true)),
                "hidden" | "disable-udp" => row("toggle", flag(false)),
                "hash-key" => row("toggle", (value.and_then(text).as_deref() == Some(IN_USER_HASH_KEY)).to_string()),
                "default-selected" => {
                    let mut choices = vec!["默认".to_string()];
                    choices.extend(self.proxies());
                    let mut heads = vec!["代理".to_string(); choices.len()];
                    heads[0].clear();
                    let current = value.and_then(text).filter(|v| !v.is_empty()).unwrap_or_else(|| "默认".into());
                    Row { choices, heads, ..row("choice", current) }
                }
                _ => Row {
                    choices: STRATEGIES.iter().map(|s| s.to_string()).collect(),
                    ..row("choice", value.and_then(text).unwrap_or_else(|| STRATEGIES[0].into()))
                },
            });
        }
        let remaining: Vec<_> = applicable.iter().filter(|(k, _, _)| !self.shown.contains(k)).collect();
        if !remaining.is_empty() {
            let mut choices = vec!["添加设置项".to_string()];
            choices.extend(remaining.iter().map(|(_, t, s)| format!("{s} · {t}")));
            rows.push(Row { kind: "add".into(), title: "添加设置项".into(), choices, keys: remaining.iter().map(|(k, _, _)| k.to_string()).collect(), ..Default::default() });
        }
        if deletable {
            rows.push(Row { kind: "delete".into(), key: "delete".into(), title: "删除".into(), ..Default::default() });
        }
        rows
    }

    /// `_GroupOption.reset`.
    fn reset(&mut self, key: &'static str) {
        let value: Value = match key {
            "url" => crate::provider_form::DEFAULT_TEST_URL.into(),
            "interval" => 300.into(),
            "timeout" => 5000.into(),
            "max-failed-times" => 5.into(),
            "lazy" => true.into(),
            "tolerance" => 0.into(),
            "strategy" => "consistent-hashing".into(),
            "hidden" | "disable-udp" => false.into(),
            "empty-fallback" => DEFAULT_EMPTY_FALLBACK.into(),
            _ => "".into(),
        };
        self.options.insert(key.into(), value);
        if !self.shown.contains(&key) {
            self.shown.push(key);
            self.shown.sort_by_key(|s| OPTIONS.iter().position(|(o, _, _)| o == s));
        }
    }

    /// Applies a row edit; true when rows were added, removed or moved.
    pub fn edit(&mut self, action: &str, key: &str, value: &str) -> Result<bool> {
        let index = |key: &str, prefix: &str| key.strip_prefix(prefix).and_then(|i| i.parse::<usize>().ok());
        match action {
            "add" => {
                if let Some(name) = value.strip_prefix("proxy:") {
                    if !self.proxies().iter().any(|p| p == name) {
                        self.run.push(Member::Proxy(name.into()));
                    }
                } else if let Some(name) = value.strip_prefix("provider:") {
                    if !self.used().iter().any(|p| p == name) {
                        self.run.push(Member::Provider(name.into()));
                    }
                } else if value == "all-proxies" {
                    self.include_all_proxies = true;
                } else if value == "all-providers" {
                    self.include_all_providers = true;
                } else if let Some(label) = value.strip_prefix("filter-preset:").or(value.strip_prefix("exclude-preset:")) {
                    let parts = self.presets.iter().find(|p| p.label == label).map(|p| crate::filters::parts(&p.regex)).unwrap_or_default();
                    let target = if value.starts_with("exclude") { &mut self.exclude_filter } else { &mut self.filter };
                    for p in parts {
                        if !target.contains(&p) {
                            target.push(p);
                        }
                    }
                } else if let Some((k, _, _)) = OPTIONS.iter().find(|(k, _, _)| *k == value) {
                    self.reset(k);
                } else {
                    bail!("未知项目");
                }
                Ok(true)
            }
            "remove" => {
                if let Some(i) = index(key, "run:") {
                    if i < self.run.len() {
                        self.run.remove(i);
                    }
                } else if key == "all-proxies" {
                    self.include_all_proxies = false;
                } else if key == "all-providers" {
                    self.include_all_providers = false;
                } else if let Some(i) = index(key, "filter:") {
                    if i < self.filter.len() {
                        self.filter.remove(i);
                    }
                } else if let Some(i) = index(key, "exclude:") {
                    if i < self.exclude_filter.len() {
                        self.exclude_filter.remove(i);
                    }
                } else {
                    self.options.shift_remove(key);
                    self.shown.retain(|k| *k != key);
                }
                Ok(true)
            }
            // _handleReorder, within the row's run.
            "move" => {
                let to = value.parse::<usize>().ok();
                fn shift<T>(list: &mut Vec<T>, from: usize, to: Option<usize>) -> bool {
                    let Some(to) = to.filter(|to| *to < list.len() && from < list.len()) else { return false };
                    let item = list.remove(from);
                    list.insert(to, item);
                    true
                }
                let moved = if let Some(i) = index(key, "run:") {
                    shift(&mut self.run, i, to)
                } else if let Some(i) = index(key, "filter:") {
                    shift(&mut self.filter, i, to)
                } else if let Some(i) = index(key, "exclude:") {
                    shift(&mut self.exclude_filter, i, to)
                } else {
                    false
                };
                if !moved {
                    bail!("无效的位置");
                }
                Ok(true)
            }
            "text" => {
                match key {
                    "name" => self.name = value.into(),
                    "icon" => self.icon = value.into(),
                    "url" | "expected-status" => {
                        self.options.insert(key.into(), value.into());
                    }
                    "interval" | "timeout" | "max-failed-times" | "tolerance" => match value.trim().parse::<i64>() {
                        Ok(n) => {
                            self.options.insert(key.into(), n.into());
                        }
                        Err(_) => {
                            self.options.insert(key.into(), "".into());
                        }
                    },
                    _ => bail!("未知选项"),
                }
                Ok(false)
            }
            "toggle" => {
                let on = value == "true";
                match key {
                    "lazy" | "hidden" | "disable-udp" => {
                        self.options.insert(key.into(), on.into());
                    }
                    "hash-key" => {
                        self.options.insert(key.into(), if on { IN_USER_HASH_KEY } else { "" }.into());
                    }
                    _ => bail!("未知选项"),
                }
                Ok(false)
            }
            "choice" => {
                match key {
                    "type" if TYPES.contains(&value) => self.kind = value.into(),
                    "strategy" if STRATEGIES.contains(&value) => {
                        self.options.insert(key.into(), value.into());
                    }
                    "empty-fallback" => {
                        self.options.insert(key.into(), value.into());
                    }
                    "default-selected" => {
                        self.options.insert(key.into(), if value == "默认" { "" } else { value }.into());
                    }
                    _ => bail!("未知选项"),
                }
                // A type or strategy change shows other options.
                Ok(matches!(key, "type" | "strategy"))
            }
            _ => bail!("未知操作"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context {
            nodes: vec![("HK".into(), "ss".into()), ("JP".into(), "vmess".into())],
            groups: vec![("Main".into(), "select".into(), vec!["Auto".into()]), ("Auto".into(), "url-test".into(), vec!["HK".into()])],
            providers: vec!["Sub".into()],
            rule_sets: vec![],
        }
    }
    #[test]
    fn open_and_definition_round_trip_use_positions_options_and_unknown_keys() {
        let yaml = "name: Auto\ntype: url-test\nproxies: [HK, JP]\nuse: [Sub, Gone]\nuse-position: {Sub: 1}\ntolerance: 50\ninterval: 300\nexclude-type: Http\nextra: kept\nfilter: 'a`b'\ninclude-all: true\n";
        let form = GroupForm::open("Auto", yaml, context(), vec![]).unwrap();
        let def = form.definition();
        assert_eq!(def["proxies"], serde_yaml::from_str::<Value>("[HK, JP]").unwrap());
        assert_eq!(def["use"], serde_yaml::from_str::<Value>("[Sub, Gone]").unwrap());
        // Gone sits after every proxy, so it needs no position.
        assert_eq!(serde_yaml::to_string(&def["use-position"]).unwrap().trim(), "Sub: 1");
        assert_eq!(def["tolerance"], 50);
        assert_eq!(def["exclude-type"], "Http");
        assert_eq!(def["extra"], "kept");
        assert_eq!(def["include-all-proxies"], true);
        assert!(def.get("include-all").is_none());
        let issues = form.issues(false);
        assert!(issues.iter().any(|i| i == "以下代理集不存在：Gone"), "{issues:?}");
        // The saved name is not a duplicate of itself.
        assert!(!issues.iter().any(|i| i.contains("已被")), "{issues:?}");
    }
    #[test]
    fn a_smart_group_keeps_its_priorities_until_its_type_changes() {
        let yaml = "name: Best\ntype: smart\nproxies: [HK, JP]\ntolerance: 30\npolicy-priority: 'HK:0.8'\n";
        let mut form = GroupForm::open("Best", yaml, context(), vec![]).unwrap();
        let def = form.definition();
        assert_eq!((def["type"].as_str(), &def["tolerance"], def["policy-priority"].as_str()), (Some("smart"), &30.into(), Some("HK:0.8")));
        form.edit("choice", "type", "url-test").unwrap();
        assert_eq!(form.definition()["tolerance"], 30);
        assert!(form.definition().get("policy-priority").is_none());
        // GroupType.selectableValues: smart is offered, relay is only read back.
        let types = form.rows(false).into_iter().find(|r| r.key == "type").unwrap().choices;
        assert!(types.contains(&"smart".into()) && !types.contains(&"relay".into()));
        assert!(form.edit("choice", "type", "relay").is_err());
        assert_eq!(GroupForm::open("R", "name: R\ntype: relay\nproxies: [HK]\n", context(), vec![]).unwrap().kind, "relay");
    }
    #[test]
    fn edits_follow_the_upstream_form() {
        let presets = vec![crate::filters::Filter { label: "港".into(), regex: "(?i)hk".into() }];
        let mut form = GroupForm::open("", "", context(), presets).unwrap();
        assert!(form.issues(false).is_empty(), "a new form holds back incomplete issues");
        assert_eq!(form.issues(true), ["名称为空", "未选择任何代理或代理集，内核会拒绝该策略组"]);
        form.edit("text", "name", "Main").unwrap();
        assert!(form.issues(true).iter().any(|i| i == "名称 Main 已被其他代理或策略组使用"));
        form.edit("text", "name", "New").unwrap();
        let add = form.rows(false).into_iter().find(|r| r.kind == "add").unwrap();
        assert!(add.keys.contains(&"proxy:DIRECT".into()) && add.keys.contains(&"provider:Sub".into()));
        assert!(add.keys.contains(&"filter-preset:港".into()));
        form.edit("add", "", "proxy:HK").unwrap();
        form.edit("add", "", "provider:Sub").unwrap();
        form.edit("add", "", "proxy:Main").unwrap();
        form.edit("move", "run:1", "0").unwrap();
        assert_eq!(form.code().lines().find(|l| l.starts_with("use-position")), Some("use-position:"));
        let def = form.definition();
        assert_eq!(def["use-position"]["Sub"], 0);
        form.edit("add", "", "filter-preset:港").unwrap();
        assert_eq!(form.definition()["filter"], "(?i)hk");
        // The filter's parts drag too: mihomo lists its proxies part by part.
        let mut parts = GroupForm::open("Auto", "name: Auto\ntype: select\nfilter: 'a`b`c'\nexclude-filter: x\n", context(), vec![]).unwrap();
        assert!(parts.edit("move", "filter:0", "2").unwrap());
        assert_eq!(parts.filters(), ["b`c`a".to_string(), "x".into()]);
        assert!(parts.edit("move", "filter:0", "3").is_err() && parts.edit("move", "type", "0").is_err());
        let sorts: Vec<_> = parts.rows(false).into_iter().filter(|r| r.kind == "member").map(|r| r.sort).collect();
        assert_eq!(sorts, [("filter", 0, 3), ("filter", 1, 3), ("filter", 2, 3), ("exclude", 0, 1)]);
        // Options apply to the type and start from upstream defaults.
        let options = |f: &GroupForm| f.rows(false).into_iter().filter(|r| r.kind == "add").last().unwrap().keys;
        assert!(options(&form).contains(&"default-selected".into()));
        assert!(!options(&form).contains(&"tolerance".into()));
        form.edit("choice", "type", "load-balance").unwrap();
        assert!(options(&form).contains(&"strategy".into()) && options(&form).contains(&"hash-key".into()));
        form.edit("add", "", "strategy").unwrap();
        assert_eq!(form.definition()["strategy"], "consistent-hashing");
        form.edit("choice", "strategy", "round-robin").unwrap();
        assert!(!options(&form).contains(&"hash-key".into()));
        form.edit("add", "", "empty-fallback").unwrap();
        form.edit("choice", "empty-fallback", "Main").unwrap();
        assert!(form.issues(true).iter().any(|i| i.contains("空组兜底只能是代理")));
        form.edit("remove", "empty-fallback", "").unwrap();
        form.edit("add", "", "interval").unwrap();
        form.edit("text", "interval", "x").unwrap();
        assert!(form.definition().get("interval").is_none(), "an unparsable number stays out");
        // Main reaches back through Auto? Auto holds HK only; Main holds Auto.
        assert!(form.issues(true).iter().all(|i| !i.contains("循环")));
        let mut looped = GroupForm::open("Auto", "name: Auto\ntype: url-test\nproxies: [Main]\n", context(), vec![]).unwrap();
        assert!(looped.issues(false).iter().any(|i| i == "策略组之间存在循环引用：Auto › Main › Auto"), "{:?}", looped.issues(false));
        looped.edit("remove", "run:0", "").unwrap();
        assert!(looped.issues(false).iter().any(|i| i.starts_with("未选择")));
        assert!(form.rows(true).last().is_some_and(|r| r.kind == "delete"));
    }
}
