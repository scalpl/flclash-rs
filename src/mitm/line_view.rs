//! _MitmLineParts (mitm_module_lines.dart): a module line the core reads, laid
//! out as a rule row is: what it matches on top, what it does below, and the
//! kind of action at the trailing edge.
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Accent,
    Warning,
    Success,
}
impl Tone {
    pub fn key(self) -> &'static str {
        match self {
            Tone::Plain => "",
            Tone::Accent => "accent",
            Tone::Warning => "warning",
            Tone::Success => "success",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub primary: String,
    /// Shown as code, unlike a script's name.
    pub code: bool,
    pub details: Vec<String>,
    pub tag: String,
    pub tone: Tone,
    /// The tag is a policy's own name, not text to translate.
    pub literal: bool,
}

fn text(value: &Value) -> Option<&str> {
    value.as_str()
}
fn flag(value: &Value) -> bool {
    value.as_bool().unwrap_or(false)
}
fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn phase(value: &Value) -> String {
    if value == "response" { "响应" } else { "请求" }.into()
}
fn heads(view: &Value) -> impl Iterator<Item = String> + '_ {
    [("requestHead", "request-head"), ("responseHead", "response-head")]
        .into_iter()
        .filter_map(|(key, word)| Some(format!("{word} {}", text(&view[key])?)))
}

/// mitmHostText.
pub fn host_text(entry: &Value) -> String {
    let host = entry["host"].as_str().unwrap_or_default();
    match entry["port"].as_u64() {
        Some(port) if host.contains(':') => format!("[{host}]:{port}"),
        Some(port) => format!("{host}:{port}"),
        None => host.into(),
    }
}

/// _MitmLineParts._entries: one entry carries its exclusion as the tag;
/// several keep the `-` they are written with.
fn entries(entries: Vec<(String, bool)>) -> Parts {
    if let [(entry, exclude)] = entries.as_slice() {
        return host(entry.clone(), *exclude);
    }
    let all: Vec<String> = entries.into_iter().map(|(entry, exclude)| if exclude { format!("-{entry}") } else { entry }).collect();
    Parts { primary: all.join(", "), code: true, ..Default::default() }
}

/// MitmHostRowItem, and one entry of a line.
pub fn host(text: String, exclude: bool) -> Parts {
    Parts { primary: text, code: true, tag: if exclude { "排除".into() } else { String::new() }, tone: Tone::Warning, ..Default::default() }
}

/// _mapLocalHeaderLines.
fn map_local_headers(view: &Value) -> Vec<String> {
    const TYPE: &str = "Content-Type";
    let headers = array(&view["headers"]);
    let name = |h: &Value| h["name"].as_str().unwrap_or_default().to_owned();
    let implied = text(&view["contentType"]).filter(|t| !t.is_empty()).map(|t| format!("{TYPE}: {t}"));
    let at = headers.iter().position(|h| name(h).eq_ignore_ascii_case(TYPE));
    let mut out: Vec<String> = implied.filter(|_| at.is_none()).into_iter().collect();
    if let Some(shown) = headers.get(at.unwrap_or(0)) {
        let mut line = format!("{}: {}", name(shown), shown["value"].as_str().unwrap_or_default());
        if headers.len() > 1 {
            line.push_str(&format!("  +{}", headers.len() - 1));
        }
        out.push(line);
    }
    out
}

/// _seconds.
fn seconds(ms: u64) -> String {
    if ms % 1000 == 0 { format!("{}s", ms / 1000) } else { format!("{}s", ms as f64 / 1000.0) }
}

/// Null for a kind of line this build does not know: the line shows as written.
pub fn parts(view: &Value) -> Option<Parts> {
    let pattern = || view["pattern"].as_str().unwrap_or_default().to_owned();
    let code = |details: Vec<String>, tag: String, tone: Tone| Parts { primary: pattern(), code: true, details, tag, tone, literal: false };
    Some(match text(&view["type"])? {
        "urlRewrite" => {
            let action = text(&view["action"])?;
            let replacement = text(&view["replacement"]).map(|r| format!("→ {r}"));
            let tone = if action.starts_with("reject") { Tone::Warning } else { Tone::Accent };
            code(replacement.into_iter().chain(heads(view)).collect(), action.into(), tone)
        }
        "headerRewrite" => {
            let (value, regex) = (text(&view["value"]), text(&view["regex"]));
            let mut words = vec![text(&view["action"])?.to_owned()];
            if let Some(name) = text(&view["name"]) {
                words.push(if value.is_some() || regex.is_some() { format!("{name}:") } else { name.into() });
            }
            words.extend(value.map(str::to_owned));
            words.extend(regex.map(|r| format!("{r} → {}", view["replacement"].as_str().unwrap_or_default())));
            code(std::iter::once(words.join(" ")).chain(heads(view)).collect(), phase(&view["phase"]), Tone::Plain)
        }
        "bodyRewrite" => {
            let action = match (text(&view["jq"]), array(&view["replacements"])) {
                (Some(jq), _) => Some(format!("jq {jq}")),
                (None, [first, rest @ ..]) => {
                    let mut line = format!("{} → {}", first["regex"].as_str().unwrap_or_default(), first["replacement"].as_str().unwrap_or_default());
                    if !rest.is_empty() {
                        line.push_str(&format!("  +{}", rest.len()));
                    }
                    Some(line)
                }
                _ => None,
            };
            code(action.into_iter().chain(heads(view)).collect(), phase(&view["phase"]), Tone::Plain)
        }
        "mapLocal" => {
            let kind = text(&view["dataType"])?;
            let data = text(&view["data"]).filter(|d| matches!(kind, "text" | "file") && !d.is_empty()).unwrap_or(kind);
            let tag = view["status"].as_u64().map_or(kind.to_owned(), |s| s.to_string());
            code(std::iter::once(data.to_owned()).chain(map_local_headers(view)).chain(heads(view)).collect(), tag, Tone::Plain)
        }
        "script" => {
            let trigger = ["pattern", "cronexp", "event"].into_iter().find_map(|key| text(&view[key]));
            let path = text(&view["path"]).filter(|p| !p.is_empty());
            let flags: Vec<String> = flag(&view["requiresBody"])
                .then(|| "requires-body".to_owned())
                .into_iter()
                .chain(view["timeoutMs"].as_u64().map(|ms| format!("timeout {}", seconds(ms))))
                .collect();
            let mut details: Vec<String> = trigger.into_iter().chain(path).map(str::to_owned).collect();
            if !flags.is_empty() {
                details.push(flags.join("  "));
            }
            let tag = match view["kind"].as_str().unwrap_or_default() {
                "httpRequest" => "请求",
                "httpResponse" => "响应",
                "cron" => "定时",
                "event" => "事件",
                "rule" => "规则",
                "dns" => "DNS",
                _ => "通用",
            };
            Parts { primary: text(&view["name"])?.into(), code: false, details, tag: tag.into(), ..Default::default() }
        }
        "hosts" => entries(array(&view["entries"]).iter().map(|e| (host_text(e), flag(&e["exclude"]))).collect()),
        "sources" => entries(array(&view["entries"]).iter().map(|e| (e["network"].as_str().unwrap_or_default().into(), flag(&e["exclude"]))).collect()),
        _ => return None,
    })
}

/// _ruleRow: a routing rule as RuleItem shows it, or None for a type this
/// build does not know. `source` names where a rule set reads from, over the
/// name the reader made for it.
pub fn rule(body: &str, target: &str, source: impl Fn(&str) -> Option<String>) -> Option<Parts> {
    let (action, content) = body.split_once(',')?;
    let (action, content) = (action.trim().to_uppercase(), content.trim());
    if content.is_empty() || target.is_empty() || !crate::configuration::ACTIONS.contains(&action.as_str()) {
        return None;
    }
    let content = (action == "RULE-SET").then(|| source(content)).flatten().unwrap_or_else(|| content.into());
    let tone = match target.to_uppercase().as_str() {
        "DIRECT" | "COMPATIBLE" => Tone::Success,
        "REJECT" | "REJECT-DROP" => Tone::Warning,
        _ => Tone::Accent,
    };
    Some(Parts { primary: action, code: true, details: vec![content], tag: target.into(), tone, literal: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shown(view: Value) -> (String, Vec<String>, String, Tone) {
        let p = parts(&view).unwrap();
        (p.primary, p.details, p.tag, p.tone)
    }
    fn row(primary: &str, details: &[&str], tag: &str, tone: Tone) -> (String, Vec<String>, String, Tone) {
        (primary.into(), details.iter().map(|d| d.to_string()).collect(), tag.into(), tone)
    }

    #[test]
    fn each_kind_of_line_is_laid_out_as_upstream() {
        assert_eq!(shown(json!({"type": "urlRewrite", "pattern": "^a", "action": "302", "replacement": "b", "requestHead": "h"})),
            row("^a", &["→ b", "request-head h"], "302", Tone::Accent));
        assert_eq!(shown(json!({"type": "urlRewrite", "pattern": "^a", "action": "reject-dict"})), row("^a", &[], "reject-dict", Tone::Warning));
        assert_eq!(shown(json!({"type": "headerRewrite", "phase": "response", "pattern": "^a", "action": "header-replace-regex", "name": "X", "regex": "r", "replacement": "s", "responseHead": "h"})),
            row("^a", &["header-replace-regex X: r → s", "response-head h"], "响应", Tone::Plain));
        assert_eq!(shown(json!({"type": "headerRewrite", "phase": "request", "pattern": "^a", "action": "header-del", "name": "X"})), row("^a", &["header-del X"], "请求", Tone::Plain));
        assert_eq!(shown(json!({"type": "bodyRewrite", "phase": "response", "pattern": "^a", "replacements": [{"regex": "r", "replacement": "s"}, {"regex": "t", "replacement": ""}]})),
            row("^a", &["r → s  +1"], "响应", Tone::Plain));
        assert_eq!(shown(json!({"type": "bodyRewrite", "phase": "request", "pattern": "^a", "jq": "del(.x)"})), row("^a", &["jq del(.x)"], "请求", Tone::Plain));
        assert_eq!(shown(json!({"type": "mapLocal", "pattern": "^a", "dataType": "text", "data": "{}", "status": 200, "contentType": "text/plain", "headers": [{"name": "X", "value": "1"}, {"name": "Y", "value": "2"}]})),
            row("^a", &["{}", "Content-Type: text/plain", "X: 1  +1"], "200", Tone::Plain));
        assert_eq!(shown(json!({"type": "mapLocal", "pattern": "^a", "dataType": "tiny-gif", "data": "x", "contentType": "image/gif"})),
            row("^a", &["tiny-gif", "Content-Type: image/gif"], "tiny-gif", Tone::Plain));
        assert_eq!(shown(json!({"type": "script", "name": "签到", "kind": "cron", "cronexp": "0 8 * * *", "path": "a.js", "requiresBody": true, "timeoutMs": 1500})),
            row("签到", &["0 8 * * *", "a.js", "requires-body  timeout 1.5s"], "定时", Tone::Plain));
        assert_eq!(shown(json!({"type": "hosts", "entries": [{"host": "::1", "port": 443, "exclude": true}]})), row("[::1]:443", &[], "排除", Tone::Warning));
        assert_eq!(shown(json!({"type": "sources", "entries": [{"network": "10.0.0.0/8"}, {"network": "10.1.0.0/16", "exclude": true}]})),
            row("10.0.0.0/8, -10.1.0.0/16", &[], "", Tone::Plain));
        assert_eq!((parts(&Value::Null), parts(&json!({"type": "later"}))), (None, None));
    }

    #[test]
    fn a_rule_row_names_its_type_payload_and_target() {
        let source = |name: &str| (name == "h4sh").then(|| "https://a.test/set.list".to_owned());
        let shown = |body: &str, target: &str| rule(body, target, source).map(|p| (p.primary, p.details[0].clone(), p.tag, p.tone));
        let row = |a: &str, b: &str, c: &str, tone| Some((a.into(), b.into(), c.into(), tone));
        assert_eq!(shown("domain,a.test", "REJECT"), row("DOMAIN", "a.test", "REJECT", Tone::Warning));
        assert_eq!(shown("RULE-SET,h4sh", "AI"), row("RULE-SET", "https://a.test/set.list", "AI", Tone::Accent));
        assert_eq!(shown("RULE-SET,mine", "DIRECT"), row("RULE-SET", "mine", "DIRECT", Tone::Success));
        assert_eq!(shown("AND,((DOMAIN,a),(NETWORK,udp))", "REJECT"), row("AND", "((DOMAIN,a),(NETWORK,udp))", "REJECT", Tone::Warning));
        assert_eq!((shown("USER-AGENT,x*", "REJECT"), shown("DOMAIN", "REJECT")), (None, None));
    }
}
