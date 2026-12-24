//! Module compiler port, tracked against lib/common/mitm_module.dart at be847366.
//! Compiles Surge, Loon, Quantumult X and Stash forms into native lists.
//! Compiling scripts never executes them; the module manager must obtain consent
//! before enabling any script scope. Runtime/editor integration remains separate.
use super::MitmRules;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
mod loon;
#[cfg(test)]
mod loon_tests;
mod stash;
pub mod links;
static SCRIPT_CALL: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\bthen\s+script\s*\(").unwrap());
static CONDITIONAL: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(request|response)\s+if\s").unwrap());
/// Loon's `cron|network-changed|generic then script(path[, argument])
/// [with options]`; a request or response one names a condition.
static LOON_TRIGGERED: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(concat!(
        r#"^(?:cron\s+("[^"]*"|.+?)|(network-changed|generic))\s+then\s+script\(\s*"#,
        r#"("[^"]*"|[^,\s)]+)\s*(?:,\s*(\{.*\}|"(?:[^"\\]|\\.)*"|[^)]*?))?\s*\)"#,
        r#"\s*(?:with\s+(.*))?$"#
    ))
    .unwrap()
});
/// Loon's default timeouts for a script a request runs and one none does.
const LOON_HTTP_SCRIPT_TIMEOUT: &str = "20";
const LOON_TRIGGERED_TIMEOUT: &str = "300";
/// Quantumult X's `pattern head url-and-header type ...`.
static QX_HEADED: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(\S+)\s+(.+?)\s+url-and-header\s+(\S+)\s*(.*)$").unwrap());
static QX_REWRITE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(\S+)\s+url\s+(\S+)\s*(.*)$").unwrap());

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ArgumentType {
    #[default]
    Input,
    Select,
    Toggle,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Argument {
    pub name: String,
    pub default_value: String,
    pub kind: ArgumentType,
    pub options: Vec<String>,
    pub label: Option<String>,
    pub description: Option<String>,
    pub number: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Section,
    Setting,
    ScriptType,
    Event,
    Disabled,
    Rule,
    Policy,
    Conditional,
    RelativeData,
    NotDownloaded,
    Unreadable,
    /// mitm_module.dart skipVerifyAll: a module never turns verifying off
    /// for every server.
    SkipVerifyAll,
    /// finalRule: a module's rules lead, so a catch-all would cover the rest.
    FinalRule,
    /// deviceRule: what only an Apple device knows of its network or itself.
    DeviceRule,
    /// requirement: the line's requirement does not hold on this device.
    Requirement,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    pub section: String,
    pub line: String,
    pub reason: SkipReason,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub name: Option<String>,
    pub description: Option<String>,
    pub system: Option<String>,
    pub arguments_description: Option<String>,
    pub arguments: Vec<Argument>,
    pub declared_script_lines: Vec<String>,
    pub inserted_hostname: Vec<String>,
    pub mitm: MitmRules,
    pub rules: Vec<String>,
    pub resource_urls: BTreeSet<String>,
    /// What the module writes out itself, by the key its resources name it
    /// with (inlineResources).
    pub inline_resources: BTreeMap<String, String>,
    pub skipped: Vec<Skip>,
    /// v0.9.4 5766b05: the DNS, TUN and system proxy settings it changes.
    pub network: super::network::Network,
    /// Its own hostnames whose server certificates it skips verifying.
    pub skip_verify_hostname: Vec<String>,
    /// The client addresses it decrypts for; empty for every client.
    pub client_source_address: Vec<String>,
    /// 5766b05: the policies its rules name that are not built in, which the
    /// profile maps like its own custom exits.
    pub exits: Vec<String>,
    /// The rule sets its rules name, under names no profile uses.
    pub rule_providers: Vec<(String, serde_yaml::Value)>,
    /// 5766b05: the module's `#!requirement`, and whether this device meets
    /// it (None when it cannot be read).
    pub requirement: Option<String>,
    pub requirement_met: Option<bool>,
    /// 5766b05 requestRules: its URL-REGEX and USER-AGENT rules, which became
    /// URL rewrites judged request by request.
    pub request_rules: usize,
    /// Set when the Concord core read the module (`reader.rs`); None when
    /// `parse` did, for the older cores.
    pub core: Option<std::sync::Arc<super::reader::CoreRead>>,
}
/// Keys of the scripts a module carries in its own text.
pub const INLINE_RESOURCE: &str = "inline:";
impl Content {
    /// _inline: a script the module carries in its own text, under a key that
    /// changes with it.
    fn inline(&mut self, text: String) -> String {
        let digest = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
        let hash: String = digest.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
        let key = format!("{INLINE_RESOURCE}{hash}.js");
        self.inline_resources.insert(key.clone(), text);
        key
    }
    /// MitmModuleContent.asksConsent: turning it on changes what the user
    /// set for traffic it does not itself rewrite.
    pub fn asks_consent(&self) -> bool {
        if let Some(core) = &self.core {
            return core.asks_consent;
        }
        !self.network.is_empty() || !self.skip_verify_hostname.is_empty() || !self.client_source_address.is_empty()
    }
    fn skip(&mut self, section: &str, line: &str, reason: SkipReason) {
        self.skipped.push(Skip {
            section: section.into(),
            line: line.into(),
            reason,
        });
    }
}

/// User exclusions precede every module; inserts precede every append, including
/// appends from earlier modules. This order is significant for host matching.
#[cfg(test)]
pub fn merge(hostname: &[String], modules: &[Content]) -> (MitmRules, Vec<String>) {
    let mut mitm = MitmRules {
        hostname: hostname.to_vec(),
        ..Default::default()
    };
    let mut rules = Vec::new();
    for module in modules {
        mitm.hostname
            .extend(module.inserted_hostname.iter().cloned());
    }
    for module in modules {
        mitm.hostname.extend(module.mitm.hostname.iter().cloned());
        mitm.url_rewrite
            .extend(module.mitm.url_rewrite.iter().cloned());
        mitm.header_rewrite
            .extend(module.mitm.header_rewrite.iter().cloned());
        mitm.body_rewrite
            .extend(module.mitm.body_rewrite.iter().cloned());
        mitm.map_local.extend(module.mitm.map_local.iter().cloned());
        mitm.request_body_mock
            .extend(module.mitm.request_body_mock.iter().cloned());
        mitm.script.extend(module.mitm.script.iter().cloned());
        rules.extend(module.rules.iter().cloned());
    }
    (mitm, rules)
}
fn comment(s: &str) -> bool {
    s.starts_with('#') || s.starts_with(';') || s.starts_with("//")
}
/// _lineRequirement: a line with its Surge line requirement taken off, and
/// the requirement.
fn line_requirement(line: &str) -> (&str, Option<String>) {
    static LEADING: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static TRAILING: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let leading = LEADING.get_or_init(|| regex::Regex::new(r#"^#!REQUIREMENT\s+("[^"]*"|\S+)\s+(.*)$"#).unwrap());
    let trailing = TRAILING.get_or_init(|| {
        regex::Regex::new(r#"\s+(?:#|//)!(?:REQUIREMENT\s+("[^"]*"|\S+)|(IOS|MACOS|TVOS)-ONLY)\s*$"#).unwrap()
    });
    if let Some(found) = leading.captures(line) {
        return (found.get(2).unwrap().as_str().trim(), Some(unquote(&found[1]).to_string()));
    }
    if let Some(found) = trailing.captures(line) {
        let requirement = match found.get(2).map(|m| m.as_str()) {
            Some("IOS") => "SYSTEM=='iOS'".to_string(),
            Some("MACOS") => "SYSTEM=='macOS'".to_string(),
            Some("TVOS") => "SYSTEM=='tvOS'".to_string(),
            _ => unquote(&found[1]).to_string(),
        };
        return (line[..found.get(0).unwrap().start()].trim(), Some(requirement));
    }
    (line, None)
}
fn section(s: &str) -> Option<&str> {
    s.strip_prefix('[')?
        .strip_suffix(']')
        .filter(|s| !s.is_empty() && !s.contains(']'))
        .map(str::trim)
}
fn unquote(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\\\""))
}
fn field(s: &str) -> String {
    if !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || c == '"') {
        s.into()
    } else {
        quoted(s)
    }
}
fn comma_parts(s: &str, nested: bool) -> Vec<&str> {
    let (mut quoted, mut depth, mut start) = (false, 0i32, 0);
    let mut out = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if nested && !quoted => depth += 1,
            ')' if nested && !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}
#[derive(Debug)]
struct Token {
    text: String,
    end: usize,
}
/// A rewrite line's words, unquoted the way `tokens` reads them.
pub(crate) fn words(s: &str) -> Option<Vec<String>> {
    Some(tokens(s)?.into_iter().map(|t| t.text).collect())
}
/// Preserve regex backslashes; quotes open on a double quote or on a single
/// quote at the start of a value, including `data='{}'`.
fn tokens(s: &str) -> Option<Vec<Token>> {
    let mut at = 0;
    let mut out = Vec::new();
    while at < s.len() {
        if matches!(s.as_bytes()[at], b' ' | b'\t') {
            at += 1;
            continue;
        }
        let start = at;
        let mut quote = None;
        let mut text = String::new();
        while at < s.len() {
            let c = s[at..].chars().next()?;
            if let Some(q) = quote {
                if q == '"' && c == '\\' && s[at + 1..].starts_with('"') {
                    text.push('"');
                    at += 2;
                    continue;
                }
                if c == q {
                    quote = None;
                } else {
                    text.push(c);
                }
            } else if matches!(c, ' ' | '\t') {
                break;
            } else if c == '"' || (c == '\'' && (at == start || s.as_bytes()[at - 1] == b'=')) {
                quote = Some(c);
            } else {
                text.push(c);
            }
            at += c.len_utf8();
        }
        if quote.is_some() {
            return None;
        }
        out.push(Token { text, end: at });
    }
    Some(out)
}
fn loon_argument(line: &str) -> Option<Argument> {
    let (name, values) = line.split_once('=')?;
    let name = name.trim();
    let parts = comma_parts(values, false);
    if name.is_empty() || parts.is_empty() {
        return None;
    }
    let mut arg = Argument {
        name: name.into(),
        ..Default::default()
    };
    let mut options = Vec::new();
    for part in parts.iter().skip(1).filter(|s| !s.is_empty()) {
        match part.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
            Some(("tag", v)) => {
                arg.label = Some(unquote(v).into()).filter(|s: &String| !s.is_empty())
            }
            Some(("desc", v)) => {
                arg.description = Some(unquote(v).into()).filter(|s: &String| !s.is_empty())
            }
            Some(("type", v)) => arg.number = v.eq_ignore_ascii_case("number"),
            _ => options.push(unquote(part).to_string()),
        }
    }
    arg.kind = match parts[0].to_ascii_lowercase().as_str() {
        "switch" => ArgumentType::Toggle,
        "select" => ArgumentType::Select,
        _ => ArgumentType::Input,
    };
    arg.default_value = if arg.kind == ArgumentType::Toggle {
        options
            .iter()
            .find(|s| matches!(s.as_str(), "true" | "false"))
            .cloned()
            .unwrap_or("false".into())
    } else {
        options.first().cloned().unwrap_or_default()
    };
    if arg.kind == ArgumentType::Select {
        arg.options = options;
    }
    Some(arg)
}

pub fn parse(
    text: &str,
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
) -> Content {
    static CURRENT: std::sync::OnceLock<super::requirement::Environment> = std::sync::OnceLock::new();
    parse_in(text, values, resources, CURRENT.get_or_init(super::requirement::Environment::current))
}

/// parse, reading requirements against the given device.
pub fn parse_in(
    text: &str,
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
    environment: &super::requirement::Environment,
) -> Content {
    let lines: Vec<_> = text.split(['\r', '\n']).map(str::trim).collect();
    let mut out = Content::default();
    // Sectioned modules take precedence over YAML, as in the original parser.
    if !lines.iter().any(|s| section(s).is_some()) {
        if let Ok(serde_yaml::Value::Mapping(document)) =
            serde_yaml::from_str::<serde_yaml::Value>(text)
        {
            if ["http", "script-providers", "cron", "rules", "tiles"]
                .iter()
                .any(|k| document.contains_key(serde_yaml::Value::String((*k).into())))
            {
                return stash::parse(&document, text, values, resources);
            }
        }
    }
    let mut meta = BTreeMap::new();
    let mut loon = Vec::new();
    let mut active = "";
    let mut ruleset_names: Vec<String> = Vec::new();
    for line in &lines {
        if let Some(s) = section(line) {
            active = s;
            if s.len() > 8 && s[..8].eq_ignore_ascii_case("ruleset ") {
                ruleset_names.push(s[8..].trim().to_string());
            }
            continue;
        }
        if let Some(entry) = line.strip_prefix("#!") {
            if let Some((key, value)) = entry.split_once('=') {
                let key = key.trim().to_ascii_lowercase();
                let value = value.trim();
                match key.as_str() {
                    "input" => loon.push(Argument {
                        name: value.into(),
                        ..Default::default()
                    }),
                    "select" => {
                        let options: Vec<_> = comma_parts(value, false)
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .map(|s| unquote(s).to_string())
                            .collect();
                        if options.len() > 1 {
                            loon.push(Argument {
                                name: options[0].clone(),
                                default_value: options[1].clone(),
                                kind: ArgumentType::Select,
                                options: options[1..].to_vec(),
                                ..Default::default()
                            });
                        }
                    }
                    _ => {
                        meta.entry(key).or_insert(value.to_string());
                    }
                }
            }
        } else if active.eq_ignore_ascii_case("argument") && !line.is_empty() && !comment(line) {
            if let Some(arg) = loon_argument(line) {
                loon.push(arg);
            }
        }
    }
    let get = |key: &str| {
        meta.get(key)
            .map(|s| s.replace("\\n", "\n").trim().to_string())
            .filter(|s| !s.is_empty())
    };
    out.name = get("name");
    out.description = get("desc");
    out.system = get("system");
    out.arguments_description = get("arguments-desc");
    out.requirement = get("requirement");
    out.requirement_met = out.requirement.as_deref().and_then(|r| super::requirement::evaluate(r, environment));
    let mut surge = Vec::new();
    if let Some(arguments) = meta.get("arguments") {
        for part in comma_parts(arguments, false)
            .into_iter()
            .filter(|s| !s.is_empty())
        {
            let (name, value) = part.split_once(':').unwrap_or((part, ""));
            let value = unquote(value.trim());
            if !name.trim().is_empty() {
                surge.push(Argument {
                    name: name.trim().into(),
                    default_value: value.into(),
                    kind: if matches!(value, "true" | "false") {
                        ArgumentType::Toggle
                    } else {
                        ArgumentType::Input
                    },
                    ..Default::default()
                });
            }
        }
    }
    active = "";
    let mut sections: Vec<String> = Vec::new();
    let mut rulesets: Vec<(String, Vec<String>)> = Vec::new();
    let context = RuleContext { rulesets: &ruleset_names, resources, stash_providers: &[] };
    let mut network = super::network::Builder::default();
    let mut skip_verify: Option<(String, String)> = None;
    for whole in lines {
        if let Some(s) = section(whole) {
            active = s;
            sections.push(s.to_ascii_lowercase());
            continue;
        }
        let (raw, requirement) = line_requirement(whole);
        if raw.is_empty() || comment(raw) {
            continue;
        }
        if requirement.is_some_and(|r| super::requirement::evaluate(&r, environment) != Some(true)) {
            out.skip(active, whole, SkipReason::Requirement);
            continue;
        }
        if active.eq_ignore_ascii_case("script")
            && (raw.contains('{') || SCRIPT_CALL.is_match(raw) || script_line(raw).is_some_and(|s| runnable(&s.kind)))
        {
            out.declared_script_lines.push(raw.into());
        }
        let mut line = raw.to_string();
        for arg in &surge {
            line = line.replace(
                &format!("{{{{{{{}}}}}}}", arg.name),
                values.get(&arg.name).unwrap_or(&arg.default_value),
            );
        }
        for arg in &loon {
            let v = values.get(&arg.name).unwrap_or(&arg.default_value);
            line = line
                .replace(&format!("${{{}}}", arg.name), v)
                .replace(&format!("{{{}}}", arg.name), v);
        }
        let line = line.trim();
        if line.is_empty() || comment(line) {
            continue;
        }
        match active.to_ascii_lowercase().as_str() {
            "argument" => {}
            "url rewrite" => out.mitm.url_rewrite.push(line.into()),
            "header rewrite" => out.mitm.header_rewrite.push(line.into()),
            // v0.9.4: jq rewrites go to the Core as Surge writes them.
            "body rewrite" => out.mitm.body_rewrite.push(line.into()),
            "general" => {
                let mut hostnames = Vec::new();
                match network.read_general(line, &mut hostnames) {
                    Ok(()) => out.mitm.hostname.extend(hostnames),
                    Err(super::network::Refused::Setting) => out.skip(active, line, SkipReason::Setting),
                    Err(super::network::Refused::Unreadable) => out.skip(active, line, SkipReason::Unreadable),
                }
            }
            "host" => {
                if network.read_host(line).is_err() {
                    out.skip(active, line, SkipReason::Unreadable);
                }
            }
            "mitm" if line.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("skip-server-cert-verify")) => {
                if line.split_once('=').is_some_and(|(_, v)| v.trim().eq_ignore_ascii_case("true")) {
                    skip_verify = Some((active.to_string(), line.to_string()));
                }
            }
            "mitm" if line.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("client-source-address")) => {
                let value = line.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
                let value = value.strip_prefix("%APPEND%").or_else(|| value.strip_prefix("%INSERT%")).unwrap_or(value).trim();
                if !value.is_empty() {
                    out.client_source_address.push(value.to_string());
                }
            }
            "mitm" => {
                if let Some((key, value)) = line
                    .split_once('=')
                    .filter(|(k, _)| k.trim().eq_ignore_ascii_case("hostname"))
                {
                    let _ = key;
                    let value = value.trim();
                    let (insert, value) = if let Some(v) = value.strip_prefix("%INSERT%") {
                        (true, v)
                    } else {
                        (false, value.strip_prefix("%APPEND%").unwrap_or(value))
                    };
                    let hostnames = value
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    if insert {
                        out.inserted_hostname.extend(hostnames);
                    } else {
                        out.mitm.hostname.extend(hostnames);
                    }
                } else {
                    out.skip(active, line, SkipReason::Setting);
                }
            }
            "map local" => map_local(&mut out, active, line, resources),
            "rule" => read_rule(&mut out, active, line, &context),
            "remote rule" => read_remote_rule(&mut out, active, line, &context),
            name if name.starts_with("ruleset ") => {
                let upper = line.trim_start().to_ascii_uppercase();
                if upper.starts_with("RULE-SET") || upper.starts_with("DOMAIN-SET") {
                    out.skip(active, line, SkipReason::Rule);
                } else {
                    let set = active[8..].trim().to_string();
                    match rulesets.iter_mut().find(|(k, _)| *k == set) {
                        Some((_, lines)) => lines.push(line.to_string()),
                        None => rulesets.push((set, vec![line.to_string()])),
                    }
                }
            }
            "rewrite" => loon_rewrite(&mut out, active, line, resources),
            "script" => read_script(&mut out, active, line, raw, &loon, values, resources),
            "rewrite_local" | "filter_local" | "task_local" => {
                if !quantumult(&mut out, line, resources) {
                    out.skip(active, line, SkipReason::Unreadable);
                }
            }
            "" => {
                quantumult(&mut out, line, resources);
            }
            _ => out.skip(active, line, SkipReason::Section),
        }
    }
    out.arguments = surge;
    out.arguments.extend(loon);
    out.network = network.finish(&sections);
    for (name, payload) in rulesets {
        let mut def = serde_yaml::Mapping::new();
        def.insert("type".into(), "inline".into());
        def.insert("behavior".into(), "classical".into());
        def.insert("payload".into(), serde_yaml::Value::Sequence(payload.into_iter().map(Into::into).collect()));
        out.rule_providers.push((rule_set_name(&format!("ruleset:{name}")), def.into()));
    }
    if let Some((section, line)) = skip_verify {
        skip_verify_hostname(&mut out, &section, &line);
    }
    out
}
/// _skipVerifyHostname: the module's own hostnames, never one covering
/// every host.
fn skip_verify_hostname(out: &mut Content, section: &str, line: &str) {
    let mut covers_all = false;
    let mut hosts = Vec::new();
    for entry in out.inserted_hostname.iter().chain(&out.mitm.hostname) {
        if entry.starts_with('-') {
            continue;
        }
        let (name, port) = entry.split_once(':').unwrap_or((entry, ""));
        if !name.is_empty() && name.bytes().all(|b| b == b'*') && port.bytes().all(|b| b.is_ascii_digit() || b == b'*') {
            covers_all = true;
        } else {
            hosts.push(entry.clone());
        }
    }
    if covers_all {
        out.skip(section, line, SkipReason::SkipVerifyAll);
    }
    out.skip_verify_hostname = hosts;
}
fn map_local(out: &mut Content, section: &str, line: &str, resources: &BTreeMap<String, String>) {
    let Some(tokens) = tokens(line).filter(|t| !t.is_empty()) else {
        out.skip(section, line, SkipReason::Unreadable);
        return;
    };
    let mut params: Vec<(String, String)> = Vec::new();
    for token in tokens.iter().skip(1) {
        let Some((k, v)) = token.text.split_once('=').filter(|(k, _)| !k.is_empty()) else {
            out.skip(section, line, SkipReason::Unreadable);
            return;
        };
        let k = k.to_ascii_lowercase();
        if let Some(p) = params.iter_mut().find(|(key, _)| key == &k) {
            p.1 = v.into();
        } else {
            params.push((k, v.into()));
        }
    }
    add_map_local(out, section, line, &tokens[0].text, params, resources);
}
fn resource_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}
fn add_map_local(
    out: &mut Content,
    section: &str,
    line: &str,
    pattern: &str,
    params: Vec<(String, String)>,
    resources: &BTreeMap<String, String>,
) {
    add_local(out, section, line, pattern, params, resources, None, false);
}
/// _addMapLocal: a Map Local line, or with `request` a request body mock,
/// which has no status; `head` is the request head it is conditioned on.
#[allow(clippy::too_many_arguments)]
fn add_local(
    out: &mut Content,
    section: &str,
    line: &str,
    pattern: &str,
    mut params: Vec<(String, String)>,
    resources: &BTreeMap<String, String>,
    head: Option<&str>,
    request: bool,
) {
    if params
        .iter()
        .find(|(k, _)| k == "data-type")
        .map(|p| p.1.as_str())
        .unwrap_or("file")
        == "file"
    {
        let source = params
            .iter()
            .find(|(k, _)| k == "data")
            .map(|p| p.1.clone())
            .unwrap_or_default();
        let remote = resource_url(&source);
        if remote {
            out.resource_urls.insert(source.clone());
        }
        let Some(file) = resources.get(&source) else {
            out.skip(
                section,
                line,
                if remote {
                    SkipReason::NotDownloaded
                } else {
                    SkipReason::RelativeData
                },
            );
            return;
        };
        if let Some(p) = params.iter_mut().find(|(k, _)| k == "data") {
            p.1 = file.clone();
        } else {
            params.push(("data".into(), file.clone()));
        }
    }
    let mut result = field(pattern);
    if let Some(head) = head {
        result.push_str(&format!(" request-head {}", field(head)));
    }
    for (key, value) in params {
        if !request || key != "status-code" {
            result.push_str(&format!(" {key}={}", quoted(&value)));
        }
    }
    if request {
        out.mitm.request_body_mock.push(result);
    } else {
        out.mitm.map_local.push(result);
    }
}
fn reject(policy: &str) -> Option<&'static str> {
    match policy.to_ascii_uppercase().as_str() {
        "REJECT" | "REJECT-DROP" | "REJECT-NO-DROP" => Some("reject"),
        "REJECT-TINYGIF" | "REJECT-IMG" => Some("reject-img"),
        "REJECT-DICT" => Some("reject-dict"),
        "REJECT-ARRAY" => Some("reject-array"),
        "REJECT-200" | "REJECT-VIDEO" => Some("reject-200"),
        _ => None,
    }
}
fn parts(line: &str) -> Vec<&str> {
    comma_parts(
        line,
        matches!(
            line.split(',')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase()
                .as_str(),
            "AND" | "OR" | "NOT"
        ),
    )
}
fn translate(kind: &str, payload: &str, options: &[&str], nested: bool) -> Option<(String, bool)> {
    let kind = kind.trim().to_ascii_uppercase();
    if matches!(kind.as_str(), "AND" | "OR" | "NOT") {
        let inner = payload.trim().strip_prefix('(')?.strip_suffix(')')?;
        let operands = comma_parts(inner, true);
        if operands.is_empty() || (kind == "NOT" && operands.len() != 1) {
            return None;
        }
        let mut rules = Vec::new();
        for operand in operands {
            let p = parts(operand.strip_prefix('(')?.strip_suffix(')')?);
            let (body, _) = translate(p[0], p.get(1).copied().unwrap_or(""), &[], true)?;
            rules.push(format!("({body})"));
        }
        return Some((format!("{kind},({})", rules.join(",")), false));
    }
    let mut value = unquote(payload.trim()).to_string();
    if kind == "PROTOCOL" {
        let network = match value.to_ascii_uppercase().as_str() {
            "TCP" => "TCP",
            "UDP" => "UDP",
            "QUIC" if nested => "UDP",
            _ => return None,
        };
        return Some((format!("NETWORK,{network}"), false));
    }
    // _ruleTypes: the types the Core shares with mihomo.
    let target = match kind.as_str() {
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "IP-CIDR"
        | "IP-CIDR6" | "SRC-IP-CIDR" | "DST-PORT" | "SRC-PORT" | "IN-PORT" | "PROCESS-NAME"
        | "PROCESS-PATH" | "GEOIP" | "IP-ASN" | "GEOSITE" | "DOMAIN-REGEX" | "NETWORK" => kind.as_str(),
        "SRC-IP" => "SRC-IP-CIDR",
        "DEST-PORT" => "DST-PORT",
        _ => return None,
    };
    if target.starts_with("DOMAIN") {
        if value.is_empty()
            || value
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, ',' | '(' | ')'))
        {
            return None;
        }
    } else if matches!(target, "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR") {
        let (host, prefix) = value
            .split_once('/')
            .map(|(h, p)| (h, Some(p)))
            .unwrap_or((&value, None));
        let ip: std::net::IpAddr = host.parse().ok()?;
        let bits = if ip.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.map(|p| p.parse::<u8>().ok()).unwrap_or(Some(bits))?;
        if prefix > bits {
            return None;
        }
        value = format!("{ip}/{prefix}");
    } else if target.ends_with("PORT") {
        if let Some(range) = port_range(&value) {
            value = range;
        }
        if !valid_ports(&value) {
            return None;
        }
    } else if target == "IP-ASN" {
        value.parse::<i64>().ok()?;
    } else if target == "NETWORK" {
        value = value.to_ascii_uppercase();
        if value != "TCP" && value != "UDP" {
            return None;
        }
    } else if value.is_empty() || value.contains(',') {
        return None;
    }
    Some((
        format!("{target},{value}"),
        matches!(target, "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "IP-ASN")
            && options.iter().any(|s| s.trim().eq_ignore_ascii_case("no-resolve")),
    ))
}
/// _portRange: `>=443` and the like as the range of ports they cover.
fn port_range(value: &str) -> Option<String> {
    static COMPARISON: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^(>=|=>|<=|=<|>|<)\s*([0-9]{1,5})$").unwrap());
    let m = COMPARISON.captures(value.trim())?;
    let port: i64 = m[2].parse().ok().filter(|p| *p <= 65535)?;
    let (low, high) = match &m[1] {
        ">=" | "=>" => (port, 65535),
        ">" => (port + 1, 65535),
        "<=" | "=<" => (0, port),
        _ => (0, port - 1),
    };
    (low <= high).then(|| format!("{low}-{high}"))
}
fn valid_ports(value: &str) -> bool {
    !value.is_empty()
        && value.split('/').all(|range| {
            let ports: Vec<_> = range.split('-').collect();
            if ports.is_empty() || ports.len() > 2 {
                return false;
            }
            let parsed: Option<Vec<u16>> = ports
                .iter()
                .map(|s| {
                    if s.is_empty() || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) {
                        None
                    } else {
                        s.parse().ok()
                    }
                })
                .collect();
            // Upstream validates each endpoint, not interval ordering; 0 is legal.
            parsed.is_some()
        })
}
/// What a rule may refer to beside a URL: the module's `[Ruleset ...]`
/// sections and its attachments.
pub(super) struct RuleContext<'a> {
    pub rulesets: &'a [String],
    pub resources: &'a BTreeMap<String, String>,
    /// _stashProviderNames: a Stash override's rule providers by the name
    /// its rules use, and the name the module gives them.
    pub stash_providers: &'a [(String, String)],
}
/// mitm_module.dart _ruleSetName: names no profile uses.
pub(super) fn rule_set_name(key: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes());
    let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    format!("mitm-{}", &hex[..12])
}
const RULE_OPTIONS: [&str; 3] = ["no-resolve", "extended-matching", "pre-matching"];
const DEVICE_RULES: [&str; 6] = ["CELLULAR-RADIO", "CELLULAR-CARRIER", "SUBNET", "DEVICE-NAME", "MAC-ADDRESS", "HOSTNAME-TYPE"];
/// Surge's internal rule sets as `rules/ruleset.md` lists them.
fn built_in_rule_set(name: &str) -> Option<&'static [&'static str]> {
    match name.to_ascii_uppercase().as_str() {
        "LAN" => Some(&[
            "DOMAIN-SUFFIX,local", "IP-CIDR,0.0.0.0/8", "IP-CIDR,10.0.0.0/8", "IP-CIDR,100.64.0.0/10",
            "IP-CIDR,127.0.0.0/8", "IP-CIDR,169.254.0.0/16", "IP-CIDR,172.16.0.0/12", "IP-CIDR,192.0.0.0/24",
            "IP-CIDR,192.0.2.0/24", "IP-CIDR,192.168.0.0/16", "IP-CIDR,224.0.0.0/4", "IP-CIDR6,::1/128",
            "IP-CIDR6,fc00::/7", "IP-CIDR6,fe80::/10",
        ]),
        "SYSTEM" => Some(&[
            "DOMAIN,api.smoot.apple.com", "DOMAIN,captive.apple.com", "DOMAIN,xp.apple.com",
            "DOMAIN,configuration.apple.com", "DOMAIN,guzzoni.apple.com", "DOMAIN,smp-device-content.apple.com",
            "DOMAIN,aod.itunes.apple.com", "DOMAIN,mesu.apple.com", "DOMAIN,api.smoot.apple.cn",
            "DOMAIN,gs-loc.apple.com", "DOMAIN,mvod.itunes.apple.com", "DOMAIN,streamingaudio.itunes.apple.com",
            "DOMAIN-SUFFIX,ess.apple.com", "DOMAIN-SUFFIX,push-apple.com.akadns.net", "DOMAIN-SUFFIX,push.apple.com",
            "DOMAIN-SUFFIX,lcdn-locator.apple.com", "DOMAIN-SUFFIX,lcdn-registration.apple.com",
            "DOMAIN-SUFFIX,ls.apple.com", "PROCESS-NAME,trustd", "PROCESS-NAME,netbiosd",
        ]),
        _ => None,
    }
}
/// _target: a built-in policy, or an exit of the policy's name; Quantumult
/// X writes Loon's `PROXY` as `proxy`. An unexpanded argument names nothing.
fn target(out: &mut Content, policy: &str) -> Option<String> {
    match policy.to_ascii_uppercase().as_str() {
        "DIRECT" => return Some("DIRECT".into()),
        "REJECT-DROP" => return Some("REJECT-DROP".into()),
        p if reject(p).is_some() => return Some("REJECT".into()),
        _ => {}
    }
    if policy.contains("${") || policy.trim().is_empty() {
        return None;
    }
    let exit = if policy == "proxy" { "PROXY".to_string() } else { policy.to_string() };
    if !out.exits.contains(&exit) {
        out.exits.push(exit.clone());
    }
    Some(exit)
}
/// mitm_module.dart _readRule.
fn read_rule(out: &mut Content, section: &str, line: &str, context: &RuleContext) {
    let p = parts(line);
    let kind = p[0].trim().to_ascii_uppercase();
    if kind == "FINAL" || kind == "MATCH" {
        out.skip(section, line, SkipReason::FinalRule);
        return;
    }
    if DEVICE_RULES.contains(&kind.as_str()) {
        out.skip(section, line, SkipReason::DeviceRule);
        return;
    }
    let named = p.len() > 2 && !p[2].trim().is_empty() && !RULE_OPTIONS.contains(&p[2].trim().to_ascii_lowercase().as_str());
    let policy = if named { unquote(p[2].trim()).to_string() } else { "DIRECT".to_string() };
    let options: Vec<&str> = p.iter().skip(if named { 3 } else { 2 }).copied().collect();
    if resource_url(p[0].trim()) {
        let policy = p.get(1).map(|s| unquote(s.trim()).to_string()).unwrap_or_else(|| "DIRECT".into());
        let options: Vec<&str> = p.iter().skip(2).copied().collect();
        read_rule_set(out, section, line, p[0].trim(), &policy, &options, false, context);
        return;
    }
    if (kind == "RULE-SET" || kind == "DOMAIN-SET") && p.len() > 1 {
        read_rule_set(out, section, line, unquote(p[1].trim()), &policy, &options, kind == "DOMAIN-SET", context);
        return;
    }
    if kind == "URL-REGEX" || kind == "USER-AGENT" {
        let Some(action) = reject(&policy) else {
            out.skip(section, line, SkipReason::Policy);
            return;
        };
        let value = unquote(p.get(1).map_or("", |s| s.trim()));
        out.mitm.url_rewrite.push(if kind == "URL-REGEX" {
            format!("{} {action}", field(value))
        } else {
            format!("^https?:// {} url-and-header {action}", field(&user_agent_head(value)))
        });
        out.request_rules += 1;
        return;
    }
    let translated = translate(p[0], p.get(1).copied().unwrap_or(""), &options, false);
    let Some((body, no_resolve)) = translated else {
        out.skip(section, line, SkipReason::Rule);
        return;
    };
    let Some(target) = target(out, &policy) else {
        out.skip(section, line, SkipReason::Rule);
        return;
    };
    out.rules.push(format!("{body},{target}{}", if no_resolve { ",no-resolve" } else { "" }));
}
/// _userAgentHead: Surge's USER-AGENT wildcard, `*` and `?` within the
/// header's value, as a pattern over the request head the Core matches
/// `url-and-header` against.
fn user_agent_head(wildcard: &str) -> String {
    let mut value = String::new();
    for c in wildcard.chars() {
        match c {
            '*' => value.push_str(r"[^\r\n]*"),
            '?' => value.push_str(r"[^\r\n]"),
            '.' | '+' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
                value.push('\\');
                value.push(c);
            }
            _ => value.push(c),
        }
    }
    format!(r"\r\nUser-Agent: {value}\r\n")
}
/// _readRuleSet: a URL, one of Surge's internal sets, a `[Ruleset]`
/// section of the module, or an attachment.
#[allow(clippy::too_many_arguments)]
fn read_rule_set(out: &mut Content, section: &str, line: &str, value: &str, policy: &str, options: &[&str], domain_set: bool, context: &RuleContext) {
    let Some(target) = target(out, policy) else {
        out.skip(section, line, SkipReason::Rule);
        return;
    };
    let mut def = serde_yaml::Mapping::new();
    let name = if resource_url(value) {
        let interval = options
            .iter()
            .filter_map(|o| o.trim().strip_prefix("update-interval").map(|r| r.trim_start()))
            .filter_map(|r| r.strip_prefix('=').map(|n| n.trim().parse::<i64>().ok()))
            .flatten()
            .next()
            .unwrap_or(86400)
            .max(0);
        def.insert("type".into(), "http".into());
        def.insert("behavior".into(), if domain_set { "domain" } else { "classical" }.into());
        def.insert("format".into(), if domain_set { "domain-set" } else { "text" }.into());
        def.insert("url".into(), value.into());
        def.insert("interval".into(), interval.into());
        rule_set_name(&if domain_set { format!("domain-set:{value}") } else { value.to_string() })
    } else if let Some(payload) = built_in_rule_set(value) {
        def.insert("type".into(), "inline".into());
        def.insert("behavior".into(), "classical".into());
        def.insert("payload".into(), serde_yaml::Value::Sequence(payload.iter().map(|s| (*s).into()).collect()));
        rule_set_name(&format!("surge:{}", value.to_ascii_uppercase()))
    } else if context.rulesets.iter().any(|s| s == value) {
        rule_set_name(&format!("ruleset:{value}"))
    } else if let Some((_, mapped)) = context.stash_providers.iter().find(|(n, _)| n == value) {
        mapped.clone()
    } else if section == "rules" {
        out.skip(section, line, SkipReason::Rule);
        return;
    } else if let Some(file) = context.resources.get(value) {
        def.insert("type".into(), "file".into());
        def.insert("behavior".into(), if domain_set { "domain" } else { "classical" }.into());
        def.insert("format".into(), if domain_set { "domain-set" } else { "text" }.into());
        def.insert("path".into(), format!("mitm/resources/{file}").into());
        rule_set_name(&format!("file:{}{file}", if domain_set { "domain-set:" } else { "" }))
    } else {
        out.skip(section, line, SkipReason::RelativeData);
        return;
    };
    if !def.is_empty() && !out.rule_providers.iter().any(|(n, _)| *n == name) {
        out.rule_providers.push((name.clone(), def.into()));
    }
    let no_resolve = options.iter().any(|o| o.trim().eq_ignore_ascii_case("no-resolve"));
    out.rules.push(format!("RULE-SET,{name},{target}{}", if no_resolve { ",no-resolve" } else { "" }));
}
/// _readLoonRemoteRule: `url, policy=..., tag=..., enabled=...`.
fn read_remote_rule(out: &mut Content, section: &str, line: &str, context: &RuleContext) {
    let p = comma_parts(line, false);
    let params: BTreeMap<String, String> = p
        .iter()
        .skip(1)
        .filter_map(|part| part.split_once('=').filter(|(k, _)| !k.trim().is_empty()))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), unquote(v.trim()).to_string()))
        .collect();
    if params.get("enabled").is_some_and(|v| v.eq_ignore_ascii_case("false")) {
        out.skip(section, line, SkipReason::Disabled);
        return;
    }
    let Some(url) = p.first().map(|s| s.trim()).filter(|s| resource_url(s)) else {
        out.skip(section, line, SkipReason::Unreadable);
        return;
    };
    let policy = params.get("policy").cloned().unwrap_or_else(|| "DIRECT".into());
    read_rule_set(out, section, line, url, &policy, &[], false, context);
}
fn loon_rewrite(
    out: &mut Content,
    section: &str,
    line: &str,
    resources: &BTreeMap<String, String>,
) {
    if CONDITIONAL.is_match(line) {
        loon_conditional(out, section, line, resources);
        return;
    }
    let Some(t) = tokens(line).filter(|t| t.len() >= 2) else {
        out.skip(section, line, SkipReason::Unreadable);
        return;
    };
    let pattern = field(&t[0].text);
    let index = if matches!(t[1].text.as_str(), "-" | "_") && t.len() > 2 {
        2
    } else {
        1
    };
    let action = t[index].text.to_ascii_lowercase();
    let rest = line[t[index].end..].trim();
    if let Some(reject) = reject(&action) {
        out.mitm.url_rewrite.push(format!("{pattern} {reject}"));
        return;
    }
    if matches!(action.as_str(), "302" | "307" | "header") && t.len() > index + 1 {
        out.mitm
            .url_rewrite
            .push(format!("{pattern} {} {action}", field(&t[index + 1].text)));
        return;
    }
    if action == "url" {
        out.mitm.url_rewrite.push(line.into());
        return;
    }
    if resource_url(&t[1].text)
        && t.len() > 2
        && matches!(
            t[2].text.to_ascii_lowercase().as_str(),
            "302" | "307" | "header"
        )
    {
        out.mitm.url_rewrite.push(format!(
            "{pattern} {} {}",
            field(&t[1].text),
            t[2].text.to_ascii_lowercase()
        ));
        return;
    }
    if t.len() == 2 && !action.contains('-') {
        out.mitm
            .url_rewrite
            .push(format!("{pattern} {}", field(&t[1].text)));
        return;
    }
    let (phase, header) = if let Some(s) = action.strip_prefix("response-") {
        ("http-response", s)
    } else {
        (
            "http-request",
            action.strip_prefix("request-").unwrap_or(&action),
        )
    };
    if matches!(
        header,
        "header-add" | "header-del" | "header-replace" | "header-replace-regex"
    ) {
        // Several `name value` pairs on one header-add line, one line each.
        let pairs = tokens(rest);
        if header == "header-add" && pairs.as_ref().is_some_and(|p| p.len() > 2) {
            let pairs = pairs.unwrap();
            if pairs.len() % 2 == 1 {
                out.skip(section, line, SkipReason::Unreadable);
                return;
            }
            for pair in pairs.chunks(2) {
                out.mitm.header_rewrite.push(format!(
                    "{phase} {pattern} header-add {} {}",
                    field(&pair[0].text),
                    field(&pair[1].text)
                ));
            }
            return;
        }
        out.mitm
            .header_rewrite
            .push(format!("{phase} {pattern} {header} {rest}").trim().into());
        return;
    }
    match action.as_str() {
        "request-body-replace-regex" => out
            .mitm
            .body_rewrite
            .push(format!("http-request {pattern} {rest}")),
        "response-body-replace-regex" => out
            .mitm
            .body_rewrite
            .push(format!("http-response {pattern} {rest}")),
        "request-body-json-jq" => out
            .mitm
            .body_rewrite
            .push(format!("http-request-jq {pattern} {rest}")),
        "response-body-json-jq" => out
            .mitm
            .body_rewrite
            .push(format!("http-response-jq {pattern} {rest}")),
        "mock-response-body" | "mock-request-body" => {
            let mut params = BTreeMap::new();
            for token in t.iter().skip(2) {
                if let Some((k, v)) = token.text.split_once('=').filter(|(k, _)| !k.is_empty()) {
                    params.insert(k.to_ascii_lowercase(), v.to_string());
                }
            }
            let datatype = params
                .get("data-type")
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or("text".into());
            let mut mapped = Vec::new();
            if let Some(path) = params.get("data-path") {
                mapped.push(("data-type".into(), "file".into()));
                mapped.push(("data".into(), path.clone()));
            } else if datatype == "tiny-gif" {
                mapped.push(("data-type".into(), "tiny-gif".into()));
            } else {
                mapped.push((
                    "data-type".into(),
                    if params
                        .get("mock-data-is-base64")
                        .is_some_and(|v| v == "true")
                    {
                        "base64"
                    } else {
                        "text"
                    }
                    .into(),
                ));
                mapped.push((
                    "data".into(),
                    params.get("data").cloned().unwrap_or_default(),
                ));
            }
            if let Some(status) = params.get("status-code") {
                mapped.push(("status-code".into(), status.clone()));
            }
            if let Some(mime) = loon::content_type(&datatype) {
                mapped.push(("header".into(), format!("Content-Type:{mime}")));
            }
            let request = action == "mock-request-body";
            add_local(out, section, line, &t[0].text, mapped, resources, None, request);
        }
        a => {
            static JSON: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"^(request|response)-body-json-(add|replace|del)$").unwrap());
            let jq = JSON.captures(a).and_then(|m| {
                let args = loon::json_edit_args(rest)?;
                Some((m[1].to_string(), loon::json_edit_jq(&m[2], &args, false)?))
            });
            match jq {
                Some((phase, jq)) => out.mitm.body_rewrite.push(format!("http-{phase}-jq {pattern} {jq}")),
                None => out.skip(section, line, SkipReason::Unreadable),
            }
        }
    }
}

/// _readLoonConditional: Loon's `request|response if <condition> then
/// <actions>`, whose actions all go over or the line is skipped.
fn loon_conditional(out: &mut Content, section: &str, line: &str, resources: &BTreeMap<String, String>) {
    let rewrite = match loon::translate(line) {
        Ok(rewrite) => rewrite,
        Err(loon::Failure::Unreadable) => return out.skip(section, line, SkipReason::Unreadable),
        Err(loon::Failure::Unsupported) => return out.skip(section, line, SkipReason::Conditional),
    };
    out.mitm.url_rewrite.extend(rewrite.url_rewrite);
    out.mitm.header_rewrite.extend(rewrite.header_rewrite);
    out.mitm.body_rewrite.extend(rewrite.body_rewrite);
    for local in rewrite.map_local {
        add_local(out, section, line, &local.pattern, local.params, resources, local.head.as_deref(), false);
    }
    for local in rewrite.request_body_mock {
        add_local(out, section, line, &local.pattern, local.params, resources, local.head.as_deref(), true);
    }
    for script in rewrite.scripts {
        if script.get("enable").is_some_and(|v| v.eq_ignore_ascii_case("false")) {
            out.skip(section, line, SkipReason::Disabled);
            continue;
        }
        let mut fields: Vec<(&'static str, String)> = Vec::new();
        for key in ["type", "pattern", "request-head", "response-head"] {
            if let Some(value) = script.get(key) {
                fields.push((key, value.into()));
            }
        }
        let mut after: Vec<(&'static str, String)> = Vec::new();
        for key in ["requires-body", "binary-body-mode"] {
            if let Some(value) = script.get(key) {
                after.push((key, value.into()));
            }
        }
        after.push(("timeout", script.get("timeout").unwrap_or(LOON_HTTP_SCRIPT_TIMEOUT).into()));
        if let Some(value) = script.get("argument") {
            after.push(("argument", value.into()));
        }
        add_script(out, section, line, &script.tag, &script.path, fields, after, resources);
    }
}

/// _splitArguments: the comma-separated parts outside quotes.
fn split_arguments(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut quoted, mut start) = (false, 0);
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == ',' && !quoted {
            parts.push(text[start..i].trim());
            start = i + 1;
        }
    }
    parts.push(text[start..].trim());
    parts.retain(|p| !p.is_empty());
    parts
}

/// _readLoonTriggeredScript: a script a schedule, the network or a tap runs.
#[allow(clippy::too_many_arguments)]
fn loon_triggered_script(
    out: &mut Content,
    section: &str,
    line: &str,
    m: &regex::Captures,
    raw: &str,
    arguments: &[Argument],
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
) {
    let mut options: Vec<(String, String)> = Vec::new();
    for option in split_arguments(m.get(5).map_or("", |g| g.as_str())) {
        let Some((key, value)) = option.split_once('=').filter(|(k, _)| !k.is_empty()) else {
            return out.skip(section, line, SkipReason::Unreadable);
        };
        let key = key.trim().to_string();
        options.retain(|(k, _)| *k != key);
        options.push((key, unquote(value.trim()).into()));
    }
    let option = |key: &str| options.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    if option("enable").is_some_and(|v| v.eq_ignore_ascii_case("false")) {
        return out.skip(section, line, SkipReason::Disabled);
    }
    let argument = m.get(4).map(|g| g.as_str().trim());
    let names = LOON_TRIGGERED
        .captures(raw)
        .and_then(|r| r.get(4).map(|g| g.as_str().trim().to_string()))
        .and_then(|a| a.strip_prefix('{').and_then(|a| a.strip_suffix('}')).map(str::to_string));
    let object = names.and_then(|names| {
        let list: Vec<String> = names.split(',').map(|n| n.trim().replace('$', "")).collect();
        object_argument(Some(&format!("[{}]", list.join(","))), arguments, values)
    });
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    if let Some(cron) = m.get(1) {
        fields.push(("type", "cron".into()));
        fields.push(("cronexp", unquote(cron.as_str()).into()));
    } else if m.get(2).is_some_and(|g| g.as_str() == "generic") {
        fields.push(("type", "generic".into()));
    } else {
        fields.push(("type", "event".into()));
        fields.push(("event-name", "network-changed".into()));
    }
    let mut after = vec![("timeout", option("timeout").unwrap_or(LOON_TRIGGERED_TIMEOUT.into()))];
    if let Some(object) = object {
        after.push(("argument-json", object));
    } else if let Some(argument) = argument.filter(|a| !a.is_empty()) {
        after.push(("argument", unquote(argument).into()));
    }
    let tag = option("tag").unwrap_or_default();
    add_script(out, section, line, &tag, unquote(&m[3]), fields, after, resources);
}

/// Scope covers original declarations as well as resolved content-addressed
/// script paths, so argument changes/downloaded code changes require re-consent.
pub fn script_scope(content: &Content) -> BTreeSet<String> {
    content
        .declared_script_lines
        .iter()
        .chain(&content.mitm.script)
        .cloned()
        .collect()
}
fn runnable(kind: &str) -> bool {
    matches!(
        kind,
        "http-request" | "http-response" | "cron" | "event" | "generic"
    )
}
fn script_params(text: &str) -> Option<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    let mut quoted = false;
    let mut class = false;
    let mut depth = 0usize;
    let mut start = 0;
    let mut skip = false;
    let add = |part: &str, result: &mut BTreeMap<String, String>| {
        if let Some((k, v)) = part.split_once('=').filter(|(k, _)| !k.is_empty()) {
            let v = v.trim();
            let v = if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
                v[1..v.len() - 1].replace("\\\"", "\"")
            } else {
                v.into()
            };
            result.insert(k.trim().to_ascii_lowercase(), v);
        }
    };
    for (at, c) in text.char_indices() {
        if skip {
            skip = false;
            continue;
        }
        if quoted {
            if c == '\\' && text[at + 1..].starts_with('"') {
                skip = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '\\' {
            skip = true;
        } else if c == '"' {
            quoted = true;
        } else if class {
            class = c != ']';
        } else if c == '[' {
            class = true;
        } else if c == '(' || c == '{' {
            depth += 1;
        } else if (c == ')' || c == '}') && depth > 0 {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            add(&text[start..at], &mut result);
            start = at + 1;
        }
    }
    if quoted {
        return None;
    }
    add(&text[start..], &mut result);
    Some(result)
}
/// A normalized `[Script]` line as its name, type and parameters.
pub(crate) fn script_entry(line: &str) -> Option<(String, String, BTreeMap<String, String>)> {
    script_line(line).map(|s| (s.name, s.kind, s.params))
}
struct ScriptLine {
    name: String,
    kind: String,
    params: BTreeMap<String, String>,
}
fn script_line(line: &str) -> Option<ScriptLine> {
    let equals = line.find('=');
    let params = equals
        .filter(|n| *n > 0)
        .and_then(|n| script_params(&line[n + 1..]));
    let space = line.find(char::is_whitespace);
    let keyword = space
        .map(|n| line[..n].to_ascii_lowercase())
        .unwrap_or_default();
    if !params.as_ref().is_some_and(|p| p.contains_key("type"))
        && matches!(
            keyword.as_str(),
            "http-request"
                | "http-response"
                | "cron"
                | "event"
                | "generic"
                | "dns"
                | "rule"
                | "network-changed"
        )
    {
        let rest = line[space?..].trim();
        // Legacy cron's value is all unquoted words before the first key=value.
        let first = if keyword == "cron" {
            let mut end = 0;
            let mut count = 0;
            for word in rest.split_whitespace() {
                if word.contains('=') || word.contains('"') {
                    break;
                }
                end = rest[end..]
                    .find(word)
                    .map(|i| end + i + word.len())
                    .unwrap_or(end);
                count += 1;
            }
            if count > 1 {
                Some(Token {
                    text: rest[..end].into(),
                    end,
                })
            } else {
                tokens(rest).and_then(|t| t.into_iter().next())
            }
        } else {
            tokens(rest).and_then(|t| t.into_iter().next())
        };
        let http = keyword.starts_with("http-");
        let valued = first
            .as_ref()
            .is_some_and(|f| http || !f.text.contains('='));
        if http && !valued {
            return None;
        }
        let mut legacy = script_params(if valued {
            &rest[first.as_ref()?.end..]
        } else {
            rest
        })?;
        let value = first.filter(|_| valued).map(|t| t.text).unwrap_or_default();
        let mut name = legacy.get("tag").cloned().unwrap_or_default();
        let mut kind = keyword.clone();
        match keyword.as_str() {
            "http-request" | "http-response" => {
                legacy.insert("pattern".into(), value);
            }
            "cron" => {
                legacy.insert("cronexp".into(), value);
            }
            "event" => {
                legacy.insert("event-name".into(), value);
            }
            "network-changed" => {
                kind = "event".into();
                legacy.insert("event-name".into(), "network-changed".into());
            }
            _ => {
                if name.is_empty() {
                    name = value;
                }
            }
        }
        return Some(ScriptLine {
            name,
            kind,
            params: legacy,
        });
    }
    let params = params?;
    Some(ScriptLine {
        name: line[..equals?].trim().into(),
        kind: params
            .get("type")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or("generic".into()),
        params,
    })
}
fn script_value(s: &str) -> String {
    if s.chars().any(|c| {
        c.is_whitespace() || matches!(c, ',' | '"' | '=' | '[' | ']' | '(' | ')' | '{' | '}')
    }) {
        quoted(s)
    } else {
        s.into()
    }
}
fn object_argument(
    raw: Option<&str>,
    arguments: &[Argument],
    values: &BTreeMap<String, String>,
) -> Option<String> {
    let text = raw?.trim().strip_prefix('[')?.strip_suffix(']')?;
    // Keys stay in the order the line names them, as Dart's map keeps them.
    let mut object: Vec<(String, serde_json::Value)> = Vec::new();
    for part in text.split(',') {
        let name = part.trim().strip_prefix('{')?.strip_suffix('}')?;
        if name.is_empty() || name.contains(['{', '}']) {
            return None;
        }
        let arg = arguments.iter().find(|a| a.name == name);
        let value = arg.map(|a| values.get(name).unwrap_or(&a.default_value));
        let typed = match (arg, value) {
            (Some(a), Some(v)) if a.kind == ArgumentType::Toggle => {
                serde_json::Value::Bool(v == "true")
            }
            (Some(a), Some(v)) if a.number => v
                .parse::<serde_json::Number>()
                .map(serde_json::Value::Number)
                .unwrap_or_else(|_| v.clone().into()),
            (_, Some(v)) => v.clone().into(),
            _ => serde_json::Value::Null,
        };
        match object.iter_mut().find(|(k, _)| k == name) {
            Some(entry) => entry.1 = typed,
            None => object.push((name.into(), typed)),
        }
    }
    if object.is_empty() {
        return None;
    }
    let fields: Vec<String> = object
        .iter()
        .map(|(k, v)| format!("{}:{v}", serde_json::Value::String(k.clone())))
        .collect();
    Some(format!("{{{}}}", fields.join(",")))
}
fn read_script(
    out: &mut Content,
    section: &str,
    line: &str,
    raw: &str,
    arguments: &[Argument],
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
) {
    if let Some(m) = LOON_TRIGGERED.captures(line) {
        return loon_triggered_script(out, section, line, &m, raw, arguments, values, resources);
    }
    if CONDITIONAL.is_match(line) {
        return loon_conditional(out, section, line, resources);
    }
    if SCRIPT_CALL.is_match(line) {
        out.skip(section, line, SkipReason::Conditional);
        return;
    }
    let Some(parsed) = script_line(line) else {
        out.skip(section, line, SkipReason::Unreadable);
        return;
    };
    if !runnable(&parsed.kind) {
        out.skip(section, line, SkipReason::ScriptType);
        return;
    }
    if parsed.kind == "event"
        && !parsed.params.get("event-name").is_some_and(|s| {
            matches!(
                s.as_str(),
                "network-changed" | "engine-started" | "profile-reloaded"
            )
        })
    {
        out.skip(section, line, SkipReason::Event);
        return;
    }
    if parsed
        .params
        .get("enable")
        .is_some_and(|s| s.eq_ignore_ascii_case("false"))
    {
        out.skip(section, line, SkipReason::Disabled);
        return;
    }
    let path = parsed
        .params
        .get("script-path")
        .map(String::as_str)
        .unwrap_or("");
    let mut fields = vec![("type", parsed.kind.clone())];
    for key in ["pattern", "cronexp", "event-name"] {
        if let Some(v) = parsed.params.get(key) {
            fields.push((key, v.clone()));
        }
    }
    let mut after = Vec::new();
    for key in [
        "requires-body",
        "binary-body-mode",
        "max-size",
        "timeout",
        "full-header-mode",
    ] {
        if let Some(v) = parsed.params.get(key) {
            after.push((key, v.clone()));
        }
    }
    let original = script_line(raw);
    if let Some(object) = object_argument(
        original
            .as_ref()
            .and_then(|s| s.params.get("argument").map(String::as_str)),
        arguments,
        values,
    ) {
        after.push(("argument-json", object));
    } else if let Some(argument) = parsed.params.get("argument") {
        after.push(("argument", argument.clone()));
    }
    add_script(
        out,
        section,
        line,
        &parsed.name,
        path,
        fields,
        after,
        resources,
    );
}
#[allow(clippy::too_many_arguments)]
fn add_script(
    out: &mut Content,
    section: &str,
    line: &str,
    name: &str,
    path: &str,
    mut fields: Vec<(&'static str, String)>,
    after: Vec<(&'static str, String)>,
    resources: &BTreeMap<String, String>,
) {
    let remote = resource_url(path);
    if remote {
        out.resource_urls.insert(path.into());
    }
    let Some(file) = resources.get(path) else {
        out.skip(
            section,
            line,
            if remote || path.starts_with(INLINE_RESOURCE) {
                SkipReason::NotDownloaded
            } else {
                SkipReason::RelativeData
            },
        );
        return;
    };
    fields.push(("script-path", file.clone()));
    fields.extend(after);
    let title = name.replace(['=', ','], " ").trim().to_string();
    let name = if title.is_empty() {
        url::Url::parse(path)
            .ok()
            .map(|u| u.path().rsplit('/').next().unwrap_or("").to_string())
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or("").to_string())
    } else {
        title
    };
    out.mitm.script.push(format!(
        "{name} = {}",
        fields
            .iter()
            .map(|(k, v)| format!("{k}={}", script_value(v)))
            .collect::<Vec<_>>()
            .join(",")
    ));
}

fn qx_cron(line: &str) -> Option<(String, &str)> {
    let words: Vec<_> = line.split_whitespace().collect();
    for count in [5, 6] {
        if words.len() > count
            && words[..count].iter().all(|s| {
                !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "*?/, -#".contains(c))
            })
            && (words[count].contains("://") || words[count].contains(".js"))
        {
            let mut end = 0;
            for word in &words[..count] {
                end += line[end..].find(word)? + word.len();
            }
            return Some((words[..count].join(" "), line[end..].trim_start()));
        }
    }
    None
}
fn quantumult(out: &mut Content, line: &str, resources: &BTreeMap<String, String>) -> bool {
    let lower = line.to_ascii_lowercase();
    if let Some((key, value)) = line
        .split_once('=')
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("hostname"))
    {
        let _ = key;
        let value = value.trim();
        let (insert, value) = if let Some(v) = value.strip_prefix("%INSERT%") {
            (true, v)
        } else {
            (false, value.strip_prefix("%APPEND%").unwrap_or(value))
        };
        let hosts = value
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if insert {
            out.inserted_hostname.extend(hosts);
        } else {
            out.mitm.hostname.extend(hosts);
        }
        return true;
    }
    let rule = parts(line);
    let kind = rule[0].to_ascii_lowercase();
    if matches!(
        kind.as_str(),
        "host"
            | "host-suffix"
            | "host-keyword"
            | "host-wildcard"
            | "ip-cidr"
            | "ip6-cidr"
            | "user-agent"
            | "geoip"
            | "ip-asn"
            | "final"
    ) && line.contains(',')
    {
        let target = match kind.as_str() {
            "user-agent" => "USER-AGENT",
            "geoip" => "GEOIP",
            "ip-asn" => "IP-ASN",
            "host" => "DOMAIN",
            "host-suffix" => "DOMAIN-SUFFIX",
            "host-keyword" => "DOMAIN-KEYWORD",
            "host-wildcard" => "DOMAIN-WILDCARD",
            "ip-cidr" => "IP-CIDR",
            "ip6-cidr" => "IP-CIDR6",
            _ => {
                out.skip("filter_local", line, SkipReason::FinalRule);
                return true;
            }
        };
        if rule.len() < 3 {
            out.skip("filter_local", line, SkipReason::Rule);
            return true;
        }
        let translated = format!("{target},{}", rule[1..].join(","));
        let before = out.skipped.len();
        read_rule(out, "filter_local", &translated, &RuleContext { rulesets: &[], resources: &BTreeMap::new(), stash_providers: &[] });
        for skip in &mut out.skipped[before..] {
            skip.line = line.into();
        }
        return true;
    }
    let cron = qx_cron(line);
    if lower.starts_with("event-") || cron.is_some() {
        let (kind, key, value, rest) = if lower.starts_with("event-network") {
            (
                "event",
                "event-name",
                "network-changed".to_string(),
                line["event-network".len()..].trim(),
            )
        } else if let Some((expression, rest)) = cron {
            ("cron", "cronexp", expression, rest)
        } else {
            out.skip("task_local", line, SkipReason::ScriptType);
            return true;
        };
        out.declared_script_lines.push(line.into());
        let (path, args) = rest.split_once(',').unwrap_or((rest, ""));
        let params = script_params(args).unwrap_or_default();
        if params
            .get("enabled")
            .is_some_and(|s| s.eq_ignore_ascii_case("false"))
        {
            out.skip("task_local", line, SkipReason::Disabled);
            return true;
        }
        add_script(
            out,
            "task_local",
            line,
            params.get("tag").map(String::as_str).unwrap_or(""),
            path.trim(),
            vec![("type", kind.into()), (key, value)],
            vec![("timeout", "120".into())],
            resources,
        );
        return true;
    }
    // _readQxRewrite: `pattern url type ...`, or `pattern head
    // url-and-header type ...`, whose head pattern is the Core's
    // `request-head`.
    let captures = QX_REWRITE
        .captures(line)
        .map(|c| (c[1].to_string(), None, c[2].to_ascii_lowercase(), c[3].trim().to_string()))
        .or_else(|| {
            QX_HEADED.captures(line).map(|c| {
                (c[1].to_string(), Some(c[2].trim().to_string()), c[3].to_ascii_lowercase(), c[4].trim().to_string())
            })
        });
    let Some((pattern, head, kind, rest)) = captures else {
        return false;
    };
    let section = "rewrite_local";
    let url = match &head {
        Some(head) => format!("{} {} url-and-header", field(&pattern), field(head)),
        None => field(&pattern),
    };
    let rule = |phase: &str, after: &[String]| {
        let mut parts = vec![phase.to_string(), field(&pattern)];
        if let Some(head) = &head {
            parts.extend(["request-head".to_string(), field(head)]);
        }
        parts.extend(after.iter().cloned());
        parts.join(" ")
    };
    let script = match kind.as_str() {
        "script-request-header" | "script-echo-response" => Some(("http-request", false)),
        "script-request-body" | "script-analyze-echo-response" => Some(("http-request", true)),
        "script-response-header" => Some(("http-response", false)),
        "script-response-body" => Some(("http-response", true)),
        _ => None,
    };
    if let Some((phase, body)) = script {
        out.declared_script_lines.push(line.into());
        let mut fields = vec![("type", phase.into()), ("pattern", pattern)];
        if let Some(head) = head {
            fields.push(("request-head", head));
        }
        if body {
            fields.push(("requires-body", "true".into()));
        }
        add_script(out, section, line, "", &rest, fields, Vec::new(), resources);
        return true;
    }
    let repeated = rest.find(&kind).filter(|at| *at > 0);
    match kind.as_str() {
        "reject" | "reject-img" | "reject-dict" | "reject-array" | "reject-200" => {
            out.mitm.url_rewrite.push(format!("{url} {kind}"))
        }
        "302" | "307" if !rest.is_empty() && !rest.contains(' ') => out.mitm.url_rewrite.push(if head.is_none() {
            format!("{url} {} {kind}", field(&rest))
        } else {
            format!("{url} {kind} {}", field(&rest))
        }),
        "request-body" | "response-body" if repeated.is_some() => {
            let at = repeated.unwrap();
            let phase = if kind == "request-body" { "http-request" } else { "http-response" };
            out.mitm
                .body_rewrite
                .push(rule(phase, &[field(rest[..at].trim()), field(rest[at + kind.len()..].trim())]));
        }
        "request-header" | "response-header" if repeated.is_some() => {
            let at = repeated.unwrap();
            let phase = if kind == "request-header" { "http-request" } else { "http-response" };
            out.mitm.header_rewrite.push(rule(
                phase,
                &["header-text-replace".into(), field(rest[..at].trim()), field(rest[at + kind.len()..].trim())],
            ));
        }
        "jsonjq-request-body" | "jsonjq-response-body" if !rest.is_empty() => {
            let phase = if kind == "jsonjq-request-body" { "http-request-jq" } else { "http-response-jq" };
            out.mitm.body_rewrite.push(rule(phase, std::slice::from_ref(&rest)));
        }
        "echo-response" if repeated.is_some() => {
            let at = repeated.unwrap();
            let headers: Vec<_> = rest[..at].trim().split(r"\r\n").collect();
            let mut header = format!("Content-Type:{}", headers[0]);
            for item in &headers[1..] {
                if let Some((key, value)) = item.split_once(':').filter(|(k, _)| !k.is_empty()) {
                    header.push_str(&format!("|{}:{}", key.trim(), value.trim()));
                }
            }
            add_local(
                out,
                section,
                line,
                &pattern,
                vec![
                    ("data-type".into(), "file".into()),
                    ("data".into(), rest[at + kind.len()..].trim().into()),
                    ("header".into(), header),
                ],
                resources,
                head.as_deref(),
                false,
            );
        }
        _ => out.skip(section, line, SkipReason::Unreadable),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn surge_metadata_arguments_hosts_and_native_lists_match_upstream() {
        let text = r##"#!name=Ads
#!desc=Removes ads\nfrom a few apps
#!system=ios
#!arguments=Toggle:true,Path:"a,b"
[URL Rewrite]
^https?://example\.com/old https://example.com/new 302
// comment
[Header Rewrite]
http-request ^https://example\.com header-del Cookie
[Body Rewrite]
http-response ^https://example\.com/api "ad":{{{Toggle}}} "ad":false
http-response-jq ^https://example\.com/api 'del(.ad)'
[MITM]
hostname = %APPEND% *.example.com, api.example.com
hostname = %INSERT% -safe.example.com
skip-server-cert-verify = true
"##;
        let c = parse(
            text,
            &BTreeMap::from([("Toggle".into(), "false".into())]),
            &BTreeMap::new(),
        );
        assert_eq!(c.name.as_deref(), Some("Ads"));
        assert_eq!(
            c.description.as_deref(),
            Some("Removes ads\nfrom a few apps")
        );
        assert_eq!(c.arguments[0].kind, ArgumentType::Toggle);
        assert_eq!(c.arguments[1].default_value, "a,b");
        assert_eq!(c.inserted_hostname, ["-safe.example.com"]);
        assert_eq!(c.mitm.hostname, ["*.example.com", "api.example.com"]);
        assert!(c.mitm.body_rewrite[0].contains("\"ad\":false"));
        // v0.9.4: jq rewrites pass on as Surge writes them.
        assert_eq!(c.mitm.body_rewrite[1], r"http-response-jq ^https://example\.com/api 'del(.ad)'");
        assert!(c.skipped.is_empty());
        // 5766b05: skip-server-cert-verify covers the module's own hosts.
        assert_eq!(c.skip_verify_hostname, ["*.example.com", "api.example.com"]);
        assert!(c.asks_consent());
    }
    #[test]
    fn general_host_and_mitm_settings_read_like_upstream() {
        let text = "#!name=Net
[General]
dns-server = 223.5.5.5
skip-proxy = %APPEND% *.corp
loglevel = notify
[Host]
ads.example = 0.0.0.0
[MITM]
hostname = *
skip-server-cert-verify = true
client-source-address = %APPEND% 192.168.1.0/24
";
        let c = parse(text, &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(c.network.nameserver.as_ref().unwrap().values(), ["223.5.5.5"]);
        assert_eq!(c.network.bypass_domain.as_ref().unwrap().after, ["*.corp"]);
        assert_eq!(c.network.hosts, [("ads.example".to_string(), vec!["0.0.0.0".to_string()])]);
        assert_eq!(c.client_source_address, ["192.168.1.0/24"]);
        // A hostname covering every host never turns verifying off.
        assert!(c.skip_verify_hostname.is_empty());
        let reasons: Vec<_> = c.skipped.iter().map(|s| (s.section.as_str(), &s.reason)).collect();
        assert_eq!(reasons, [("General", &SkipReason::Setting), ("MITM", &SkipReason::SkipVerifyAll)]);
        assert!(c.asks_consent());
        assert!(!parse("[Rule]
DOMAIN,a.example,REJECT
", &BTreeMap::new(), &BTreeMap::new()).asks_consent());
    }
    #[test]
    fn native_map_local_quotes_regex_and_records_missing_resources() {
        let text = r##"[Map Local]
^https://example\.com/a data-type=text data='{"ok": 1}' header='Content-Type:application/json'
^https://example\.com/b data="https://cdn.example.com/blank.json"
^https://example\.com/c data="blank.json"
^https://example\.com/d data="https://cdn.example.com/missing.json"
^bad data='unterminated
"##;
        let c = parse(
            text,
            &BTreeMap::new(),
            &BTreeMap::from([(
                "https://cdn.example.com/blank.json".into(),
                "abc.json".into(),
            )]),
        );
        assert_eq!(
            c.mitm.map_local,
            [
                r#"^https://example\.com/a data-type="text" data="{\"ok\": 1}" header="Content-Type:application/json""#,
                r#"^https://example\.com/b data="abc.json""#
            ]
        );
        assert_eq!(c.resource_urls.len(), 2);
        assert_eq!(
            c.skipped.iter().map(|s| &s.reason).collect::<Vec<_>>(),
            [
                &SkipReason::RelativeData,
                &SkipReason::NotDownloaded,
                &SkipReason::Unreadable
            ]
        );
    }
    #[test]
    fn rejecting_rules_translate_logical_network_and_cidr_without_losing_order() {
        let c = parse(
            r##"[Rule]
DOMAIN-SUFFIX,ads.example.com,REJECT
DOMAIN,track.example.com,REJECT-TINYGIF,pre-matching
IP-CIDR,10.0.0.1,REJECT-DROP,no-resolve
AND,((DOMAIN-SUFFIX,googlevideo.com), (PROTOCOL,UDP)),REJECT
URL-REGEX,"^https?://example\.com/ad,1",REJECT-DICT
USER-AGENT,Example*,REJECT
DOMAIN,proxied.example.com,PROXY
RULE-SET,https://example.com/list,REJECT
"##,
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(
            c.rules,
            [
                "DOMAIN-SUFFIX,ads.example.com,REJECT",
                "DOMAIN,track.example.com,REJECT",
                "IP-CIDR,10.0.0.1/32,REJECT-DROP,no-resolve",
                "AND,((DOMAIN-SUFFIX,googlevideo.com),(NETWORK,UDP)),REJECT",
                // 5766b05: a policy that is not built in is an exit, and a
                // rule set by URL a provider of its own.
                "DOMAIN,proxied.example.com,PROXY",
                "RULE-SET,mitm-622695b44622,REJECT"
            ]
        );
        assert_eq!(c.exits, ["PROXY"]);
        assert_eq!(c.rule_providers[0].1["url"], "https://example.com/list");
        assert_eq!(c.rule_providers[0].1["interval"], 86400);
        assert_eq!(
            c.mitm.url_rewrite,
            [
                r"^https?://example\.com/ad,1 reject-dict",
                r#"^https?:// "\r\nUser-Agent: Example[^\r\n]*\r\n" url-and-header reject"#
            ]
        );
        assert_eq!(c.request_rules, 2);
        assert!(c.skipped.is_empty());
    }
    #[test]
    fn rule_types_the_core_shares_with_mihomo_pass_on() {
        let c = parse(
            r"[Rule]
GEOIP,CN,DIRECT,no-resolve
IP-ASN,13335,REJECT,no-resolve
GEOSITE,category-ads-all,REJECT
DOMAIN-REGEX,^ad\d+\.example\.com$,REJECT
NETWORK,udp,REJECT
PROCESS-PATH,/usr/bin/curl,DIRECT
PROTOCOL,UDP,REJECT
PROTOCOL,QUIC,REJECT
DEST-PORT,>=8000,REJECT
DST-PORT,<1024,DIRECT
DOMAIN,direct.example.com
IP-CIDR,10.1.0.0/16,no-resolve
FINAL,DIRECT
CELLULAR-RADIO,LTE,DIRECT
",
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(
            c.rules,
            [
                "GEOIP,CN,DIRECT,no-resolve",
                "IP-ASN,13335,REJECT,no-resolve",
                "GEOSITE,category-ads-all,REJECT",
                r"DOMAIN-REGEX,^ad\d+\.example\.com$,REJECT",
                "NETWORK,UDP,REJECT",
                "PROCESS-PATH,/usr/bin/curl,DIRECT",
                "NETWORK,UDP,REJECT",
                "DST-PORT,8000-65535,REJECT",
                "DST-PORT,0-1023,DIRECT",
                "DOMAIN,direct.example.com,DIRECT",
                "IP-CIDR,10.1.0.0/16,DIRECT,no-resolve",
            ]
        );
        assert_eq!(
            c.skipped.iter().map(|s| (s.line.as_str(), &s.reason)).collect::<Vec<_>>(),
            [
                ("PROTOCOL,QUIC,REJECT", &SkipReason::Rule),
                ("FINAL,DIRECT", &SkipReason::FinalRule),
                ("CELLULAR-RADIO,LTE,DIRECT", &SkipReason::DeviceRule),
            ]
        );
        assert_eq!(
            parse("geoip, cn, direct\nip-asn, 4134, reject\nfinal, proxy", &BTreeMap::new(), &BTreeMap::new()).rules,
            ["GEOIP,cn,DIRECT", "IP-ASN,4134,REJECT"]
        );
        assert_eq!(parse("[Rule]\nGEOSITE,nope,Proxy", &BTreeMap::new(), &BTreeMap::new()).exits, ["Proxy"]);
    }
    #[test]
    fn user_agent_rules_become_rewrites_judged_by_the_head() {
        let c = parse(
            r#"[Rule]
USER-AGENT,"httpdns*",REJECT
USER-AGENT,"Httpsdns*",REJECT
USER-AGENT,Apple.News?(1)*,REJECT-DICT
USER-AGENT,Instagram*,DIRECT
URL-REGEX,^http://a\.com/ad,PROXY
"#,
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(
            c.mitm.url_rewrite,
            [
                r#"^https?:// "\r\nUser-Agent: httpdns[^\r\n]*\r\n" url-and-header reject"#,
                r#"^https?:// "\r\nUser-Agent: Httpsdns[^\r\n]*\r\n" url-and-header reject"#,
                r#"^https?:// "\r\nUser-Agent: Apple\.News[^\r\n]\(1\)[^\r\n]*\r\n" url-and-header reject-dict"#,
            ]
        );
        assert_eq!(c.request_rules, 3);
        assert!(c.rules.is_empty());
        assert_eq!(c.skipped.iter().map(|s| &s.reason).collect::<Vec<_>>(), [&SkipReason::Policy, &SkipReason::Policy]);
        assert_eq!(
            parse("user-agent, ?abc*, reject", &BTreeMap::new(), &BTreeMap::new()).mitm.url_rewrite,
            [r#"^https?:// "\r\nUser-Agent: [^\r\n]abc[^\r\n]*\r\n" url-and-header reject"#]
        );
    }
    #[test]
    fn requirements_skip_lines_and_mark_the_module_like_upstream() {
        let text = [
            "#!name=Needs",
            "#!requirement=SYSTEM == 'iOS'",
            "[Rule]",
            "#!REQUIREMENT CORE_VERSION>=20 DOMAIN,a.example,REJECT",
            "#!REQUIREMENT \"SYSTEM == 'iOS'\" DOMAIN,b.example,REJECT",
            "DOMAIN,c.example,REJECT #!REQUIREMENT LANGUAGE=='zh-CN'",
            "DOMAIN,d.example,REJECT //!MACOS-ONLY",
            "DOMAIN,e.example,REJECT #!REQUIREMENT UNKNOWN==1",
        ]
        .join("
");
        let environment = super::super::requirement::Environment { system: String::new(), language: "zh-CN".into() };
        let c = parse_in(&text, &BTreeMap::new(), &BTreeMap::new(), &environment);
        assert_eq!(c.rules, ["DOMAIN,a.example,REJECT", "DOMAIN,c.example,REJECT"]);
        let skipped: Vec<_> = c.skipped.iter().map(|s| (s.line.as_str(), &s.reason)).collect();
        assert_eq!(
            skipped,
            [
                ("#!REQUIREMENT \"SYSTEM == 'iOS'\" DOMAIN,b.example,REJECT", &SkipReason::Requirement),
                ("DOMAIN,d.example,REJECT //!MACOS-ONLY", &SkipReason::Requirement),
                ("DOMAIN,e.example,REJECT #!REQUIREMENT UNKNOWN==1", &SkipReason::Requirement),
            ]
        );
        assert_eq!(c.requirement.as_deref(), Some("SYSTEM == 'iOS'"));
        assert_eq!(c.requirement_met, Some(false));
    }
    #[test]
    fn rule_sets_exits_and_skipped_rules_read_like_upstream() {
        let c = parse(
            "[Rule]\nRULE-SET,LAN,DIRECT\nDOMAIN-SET,https://e.test/set.txt,Streaming,update-interval=600\nRULE-SET,Mine,REJECT\nRULE-SET,local.list,proxy\nFINAL,DIRECT\nSUBNET,SSID:Home,DIRECT\nDOMAIN,x.example,${policy}\n[Ruleset Mine]\nDOMAIN,a.example\n[Remote Rule]\nhttps://e.test/loon.list, policy=AI, enabled=true\nhttps://e.test/off.list, policy=AI, enabled=false\n",
            &BTreeMap::new(),
            &BTreeMap::from([("local.list".to_string(), "abc.list".to_string())]),
        );
        let kinds: Vec<(&str, &str)> = c.rule_providers.iter().map(|(_, d)| (d["type"].as_str().unwrap(), d["behavior"].as_str().unwrap())).collect();
        assert_eq!(kinds, [("inline", "classical"), ("http", "domain"), ("file", "classical"), ("http", "classical"), ("inline", "classical")]);
        assert_eq!(c.rule_providers[1].1["interval"], 600);
        assert_eq!(c.rule_providers[2].1["path"], "mitm/resources/abc.list");
        assert_eq!(c.rule_providers[4].1["payload"][0], "DOMAIN,a.example");
        assert_eq!(c.exits, ["Streaming", "PROXY", "AI"]);
        assert!(c.rules.iter().all(|r| r.starts_with("RULE-SET,mitm-")));
        let reasons: Vec<_> = c.skipped.iter().map(|s| &s.reason).collect();
        assert_eq!(reasons, [&SkipReason::FinalRule, &SkipReason::DeviceRule, &SkipReason::Rule, &SkipReason::Disabled]);
    }
    #[test]
    fn loon_arguments_and_rewrites_preserve_regex_and_unicode() {
        let c = parse(
            r##"[Argument]
Block = switch,true,false,tag=拦截广告,desc=Blocks ads
Region = select,"US","JP",tag=Region
Count = input,2,type=number
[Rewrite]
^https://example\.com/a reject-dict
^https://example\.com/b - reject
^https://example\.com/c 302 https://example.com/d
^https://example\.com/e header-add X-Region {Region}
^https://example\.com/f response-header-del Set-Cookie
^https://example\.com/g response-body-replace-regex ad noad
response if ${url} ~= /x/ then response.header.del("X")
"##,
            &BTreeMap::from([("Region".into(), "JP".into())]),
            &BTreeMap::new(),
        );
        assert_eq!(c.arguments[0].label.as_deref(), Some("拦截广告"));
        assert!(c.arguments[2].number);
        assert_eq!(c.mitm.url_rewrite.len(), 3);
        assert_eq!(
            c.mitm.header_rewrite[0],
            r"http-request ^https://example\.com/e header-add X-Region JP"
        );
        assert_eq!(
            c.mitm.header_rewrite[1],
            r"http-response ^https://example\.com/f header-del Set-Cookie"
        );
        assert_eq!(
            c.mitm.body_rewrite,
            [r"http-response ^https://example\.com/g ad noad"]
        );
        assert_eq!(c.mitm.header_rewrite[2], "http-response x header-del X");
        assert!(c.skipped.is_empty());
    }
    #[test]
    fn merging_places_all_inserts_before_all_appends_and_user_exclusions_first() {
        let a = parse(
            "[MITM]\nhostname=%APPEND% *.a\n[URL Rewrite]\na reject",
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        let b = parse(
            "[MITM]\nhostname=%INSERT% -safe.a\nhostname=%APPEND% *.b\n[URL Rewrite]\nb reject",
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        let (merged, _) = merge(&["-user.a".into()], &[a, b]);
        assert_eq!(merged.hostname, ["-user.a", "-safe.a", "*.a", "*.b"]);
        assert_eq!(merged.url_rewrite, ["a reject", "b reject"]);
    }
    #[test]
    fn tokenization_and_port_validation_follow_upstream() {
        assert!(!valid_ports("70000"));
        assert!(valid_ports("10-2"));
        assert!(valid_ports("0"));
        assert!(!valid_ports("+12"));
        assert!(valid_ports("80/443/8000-9000"));
        assert_eq!(tokens(r"^it's\d data='a b'").unwrap()[0].text, r"^it's\d");
    }
    #[test]
    fn quantumult_snippets_filters_bodies_scripts_and_tasks_match_source() {
        let c = parse(
            r##"hostname = *.example.com
host-suffix,ads.example.com,reject
geoip,cn,direct
^https://example\.com/ad url reject-dict
^https://example\.com/api url response-body "ad":true response-body "ad":false
^https://example\.com/raw url response-header x response-header y
^https://example\.com/a url script-response-body https://cdn.example.com/a.js
0 0 * * * https://cdn.example.com/a.js,tag=night
event-network https://cdn.example.com/a.js,tag=network,enabled=false
event-timer https://cdn.example.com/a.js
"##,
            &BTreeMap::new(),
            &BTreeMap::from([("https://cdn.example.com/a.js".into(), "hash.js".into())]),
        );
        assert_eq!(c.mitm.hostname, ["*.example.com"]);
        // v0.9.4 _qxFilterTypes: geoip passes on as GEOIP.
        assert_eq!(c.rules, ["DOMAIN-SUFFIX,ads.example.com,REJECT", "GEOIP,cn,DIRECT"]);
        assert_eq!(
            c.mitm.url_rewrite,
            [r"^https://example\.com/ad reject-dict"]
        );
        assert_eq!(
            c.mitm.body_rewrite,
            [r#"http-response ^https://example\.com/api "\"ad\":true" "\"ad\":false""#]
        );
        assert_eq!(
            c.mitm.script,
            [
                r"a.js = type=http-response,pattern=^https://example\.com/a,requires-body=true,script-path=hash.js",
                r#"night = type=cron,cronexp="0 0 * * *",script-path=hash.js,timeout=120"#
            ]
        );
        assert_eq!(
            c.mitm.header_rewrite,
            [r"http-response ^https://example\.com/raw header-text-replace x y"]
        );
        assert_eq!(c.declared_script_lines.len(), 3);
        assert_eq!(
            c.skipped.iter().map(|s| &s.reason).collect::<Vec<_>>(),
            [&SkipReason::Disabled, &SkipReason::ScriptType]
        );
    }
    /// mitm_module_test.dart "pass Quantumult X url-and-header rewrites on"
    /// and "jq rewrites".
    #[test]
    fn quantumult_url_and_header_and_jq_rewrites_pass_on() {
        let c = parse(
            r##"^http:\/\/.+\/amdc\/mobileDispatch %E8%8F%9C%E9%B8%9F%E8%A3%B9%E8%A3%B9* url-and-header reject
^https?:\/\/weibointl\.api\.weibo\.cn\/portal\.php\?a=get_searching_info WeiboOverseas url-and-header reject-dict
^http://example\.com/resource1/1/ ^POST url-and-header 302 http://example.com/post
^http://example\.com/resource1/1/ \r\nUser-Agent: example-agent url-and-header reject
^https:\/\/config\.ab\.qq\.com\/tab\/GetTabRemoteConfig(?:\?.*)?$ (?i)\r\nUser-Agent:\s*QQSportsV3\/ url-and-header script-response-body https://cdn.test/a.js
^https?:\/\/api\.weibo\.cn\/\d\/(cardlist\?v_f=\d|ad\/weibointl\?) WeiboOverseas url-and-header echo-response text/html echo-response https://cdn.test/reject-dict.json
^https:\/\/a\.com\/j WeiboOverseas url-and-header jsonjq-response-body '.ads = []'
^https:\/\/a\.com\/h ^POST url-and-header request-header (\r\n)X-Ad:[^\r]*(\r\n) request-header $1$2
"##,
            &BTreeMap::new(),
            &BTreeMap::from([
                ("https://cdn.test/a.js".into(), "a0.js".into()),
                ("https://cdn.test/reject-dict.json".into(), "r0.json".into()),
            ]),
        );
        assert_eq!(
            c.mitm.url_rewrite,
            [
                r"^http:\/\/.+\/amdc\/mobileDispatch %E8%8F%9C%E9%B8%9F%E8%A3%B9%E8%A3%B9* url-and-header reject",
                r"^https?:\/\/weibointl\.api\.weibo\.cn\/portal\.php\?a=get_searching_info WeiboOverseas url-and-header reject-dict",
                r"^http://example\.com/resource1/1/ ^POST url-and-header 302 http://example.com/post",
                r#"^http://example\.com/resource1/1/ "\r\nUser-Agent: example-agent" url-and-header reject"#,
            ]
        );
        assert_eq!(
            c.mitm.script,
            [r#"a.js = type=http-response,pattern="^https:\/\/config\.ab\.qq\.com\/tab\/GetTabRemoteConfig(?:\?.*)?$",request-head="(?i)\r\nUser-Agent:\s*QQSportsV3\/",requires-body=true,script-path=a0.js"#]
        );
        assert_eq!(
            c.mitm.map_local,
            [r#"^https?:\/\/api\.weibo\.cn\/\d\/(cardlist\?v_f=\d|ad\/weibointl\?) request-head WeiboOverseas data-type="file" data="r0.json" header="Content-Type:text/html""#]
        );
        assert_eq!(c.mitm.body_rewrite, [r"http-response-jq ^https:\/\/a\.com\/j request-head WeiboOverseas '.ads = []'"]);
        assert_eq!(
            c.mitm.header_rewrite,
            [r"http-request ^https:\/\/a\.com\/h request-head ^POST header-text-replace (\r\n)X-Ad:[^\r]*(\r\n) $1$2"]
        );
        assert!(c.skipped.is_empty(), "{:?}", c.skipped);

        let jq = parse(
            r##"^https:\/\/bp-api\.bestv\.cn\/cms\/api\/free\/open\/advertisingV2 url jsonjq-response-body '.dt = []'
^https:\/\/bp-api\.bestv\.cn\/cms\/api\/c\/search\/hot\/v(2|4) url jsonjq-response-body '.dt.hot = [] | .dt.recommand = [] | .dt.bannerList = []'
^https:\/\/(apissl|az2-api(-js|-idc)?)\.(gifshow|ksapisrv)\.com\/rest\/system\/startup\? url jsonjq-response-body 'del(.reskinConfig.sidebarExSquareStyle.moreList, .reskinConfig.sidebarExSquareStyle.topList)'
^https?://a\.com/req url jsonjq-request-body '.ad = false'
"##,
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(
            jq.mitm.body_rewrite,
            [
                r"http-response-jq ^https:\/\/bp-api\.bestv\.cn\/cms\/api\/free\/open\/advertisingV2 '.dt = []'",
                r"http-response-jq ^https:\/\/bp-api\.bestv\.cn\/cms\/api\/c\/search\/hot\/v(2|4) '.dt.hot = [] | .dt.recommand = [] | .dt.bannerList = []'",
                r"http-response-jq ^https:\/\/(apissl|az2-api(-js|-idc)?)\.(gifshow|ksapisrv)\.com\/rest\/system\/startup\? 'del(.reskinConfig.sidebarExSquareStyle.moreList, .reskinConfig.sidebarExSquareStyle.topList)'",
                r"http-request-jq ^https?://a\.com/req '.ad = false'",
            ]
        );
        assert!(jq.skipped.is_empty(), "{:?}", jq.skipped);
    }
    #[test]
    fn scripts_resolve_resources_preserve_regex_and_track_consent_scope() {
        let text = r##"[Script]
ad = type=http-response,pattern=^https://example\.com/(a,b)/[c,d]{1,3},script-path=https://cdn.example.com/a.js,requires-body=true,timeout=10
disabled = type=generic,script-path=https://cdn.example.com/off.js,enable=false
bad = type=dns,script-path=https://cdn.example.com/dns.js
unknown = type=event,event-name=unknown,script-path=https://cdn.example.com/event.js
missing = type=generic,script-path=https://cdn.example.com/missing.js
"##;
        let c = parse(
            text,
            &BTreeMap::new(),
            &BTreeMap::from([("https://cdn.example.com/a.js".into(), "hash-a.js".into())]),
        );
        assert_eq!(
            c.mitm.script,
            [
                r#"ad = type=http-response,pattern="^https://example\.com/(a,b)/[c,d]{1,3}",script-path=hash-a.js,requires-body=true,timeout=10"#
            ]
        );
        assert_eq!(
            c.skipped.iter().map(|s| &s.reason).collect::<Vec<_>>(),
            [
                &SkipReason::Disabled,
                &SkipReason::ScriptType,
                &SkipReason::Event,
                &SkipReason::NotDownloaded
            ]
        );
        assert_eq!(
            c.resource_urls,
            BTreeSet::from([
                "https://cdn.example.com/a.js".into(),
                "https://cdn.example.com/missing.js".into()
            ])
        );
        assert_eq!(c.declared_script_lines.len(), 4);
        let scope = script_scope(&c);
        assert!(scope.iter().any(|s| s.contains("disabled =")));
        assert!(scope.contains(&c.mitm.script[0]));
        let changed = parse(
            text,
            &BTreeMap::new(),
            &BTreeMap::from([("https://cdn.example.com/a.js".into(), "hash-b.js".into())]),
        );
        assert_ne!(scope, script_scope(&changed));
    }
    #[test]
    fn loon_legacy_scripts_keep_typed_argument_objects_and_mock_responses() {
        let c = parse(
            r##"[Argument]
Block = switch,true,false
Count = input,2,type=number
Region = select,US,JP
[Script]
http-response ^https://example\.com script-path=https://cdn.example.com/a.js,argument=[{Block},{Count},{Region},{Missing}],tag=测试
cron 0 0 * * * script-path=https://cdn.example.com/a.js,tag=定时
network-changed script-path=https://cdn.example.com/a.js,tag=网络
[Rewrite]
^https://example\.com/i mock-response-body data-type=json data="{}" status-code=200
^https://example\.com/j mock-response-body data-type=json data-path=https://cdn.example.com/j.json
^https://example\.com/k https://example.com/d 307
"##,
            &BTreeMap::from([
                ("Block".into(), "false".into()),
                ("Count".into(), "3".into()),
            ]),
            &BTreeMap::from([
                ("https://cdn.example.com/a.js".into(), "hash.js".into()),
                ("https://cdn.example.com/j.json".into(), "hash.json".into()),
            ]),
        );
        assert_eq!(c.mitm.script.len(), 3, "{:?}", c.skipped);
        let params = script_params(c.mitm.script[0].split_once(" = ").unwrap().1).unwrap();
        let object: serde_json::Value = serde_json::from_str(&params["argument-json"]).unwrap();
        assert_eq!(
            object,
            serde_json::json!({"Block":false,"Count":3,"Region":"US","Missing":null})
        );
        assert!(c.mitm.script[1].contains("cronexp=\"0 0 * * *\""));
        assert!(c.mitm.script[2].contains("event-name=network-changed"));
        assert_eq!(
            c.mitm.map_local,
            [
                r#"^https://example\.com/i data-type="text" data="{}" status-code="200" header="Content-Type:application/json""#,
                r#"^https://example\.com/j data-type="file" data="hash.json" header="Content-Type:application/json""#
            ]
        );
        assert_eq!(
            c.mitm.url_rewrite,
            [r"^https://example\.com/k https://example.com/d 307"]
        );
        assert!(c.skipped.is_empty(), "{:?}", c.skipped);
    }
}
