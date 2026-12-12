//! Stash YAML adapter, port of _ModuleParser.parseStash and its helpers.
use super::*;
use serde_yaml::{Mapping, Value};

static REFERENCE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(\$?)\$\{args\.(\w+)(\|json)?\}").unwrap());
static HEADER: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^(\S+)\s+(request|response)-(add|del|replace|replace-regex)\s+(.+)$")
        .unwrap()
});
static BODY: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(\S+)\s+(request|response)-(\S+)\s+(.+)$").unwrap());
fn get<'a>(map: &'a Mapping, key: &str) -> Option<&'a Value> {
    map.get(Value::String(key.into()))
}
fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "".into(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => serde_json::to_string(value).unwrap_or_default(),
    }
}
fn shown(value: &Value) -> String {
    if let Value::String(s) = value {
        s.clone()
    } else {
        serde_json::to_string(value).unwrap_or_default()
    }
}
fn text(
    value: Option<&Value>,
    arguments: &[Argument],
    values: &BTreeMap<String, String>,
) -> String {
    let original = value.map(scalar).unwrap_or_default();
    REFERENCE
        .replace_all(&original, |m: &regex::Captures| {
            let Some(arg) = arguments.iter().find(|a| a.name == m[2]) else {
                return m[0][m[1].len()..].to_string();
            };
            if !m[1].is_empty() {
                return m[0][m[1].len()..].to_string();
            }
            let value = values.get(&arg.name).unwrap_or(&arg.default_value);
            if m.get(3).is_none() {
                return value.clone();
            }
            if arg.kind == ArgumentType::Toggle {
                return (value == "true").to_string();
            }
            if arg.number && value.parse::<f64>().is_ok() {
                return value.clone();
            }
            serde_json::to_string(value).unwrap()
        })
        .into_owned()
}
fn arguments(value: Option<&Value>) -> Vec<Argument> {
    let Some(map) = value.and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, value) in map {
        let Some(value) = value.as_mapping() else {
            continue;
        };
        let kind = match get(value, "type").and_then(Value::as_str) {
            Some("select") => ArgumentType::Select,
            Some("switch") => ArgumentType::Toggle,
            _ => ArgumentType::Input,
        };
        let choices: Vec<_> = get(value, "options")
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(|v| {
                if let Some(m) = v.as_mapping() {
                    get(m, "value")
                } else {
                    Some(v)
                }
            })
            .filter(|v| !v.is_null())
            .collect();
        let options: Vec<_> = choices.iter().map(|v| scalar(v)).collect();
        let default_value = get(value, "default")
            .filter(|v| !v.is_null())
            .map(scalar)
            .unwrap_or_else(|| {
                if kind == ArgumentType::Toggle {
                    "false".into()
                } else {
                    options.first().cloned().unwrap_or_default()
                }
            });
        let label = get(value, "title")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = get(value, "description")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let number = get(value, "value-type").and_then(Value::as_str) == Some("integer")
            || (!choices.is_empty()
                && choices
                    .iter()
                    .all(|v| v.as_i64().is_some() || v.as_u64().is_some()));
        out.push(Argument {
            name: scalar(name),
            default_value,
            kind: kind.clone(),
            options: if kind == ArgumentType::Select {
                options
            } else {
                Vec::new()
            },
            label,
            description,
            number,
        });
    }
    out
}
pub(super) fn parse(
    document: &Mapping,
    source: &str,
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
) -> Content {
    let declarations = source
        .lines()
        .filter(|s| s.trim_start().starts_with("#!"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = super::parse(&format!("{declarations}\n[Argument]\n"), values, resources);
    for (key, target) in [("name", &mut out.name), ("desc", &mut out.description)] {
        if let Some(value) = get(document, key).filter(|v| !v.is_null()) {
            *target = Some(scalar(value).replace("\\n", "\n").trim().into())
                .filter(|s: &String| !s.is_empty());
        }
    }
    out.arguments.extend(arguments(get(document, "arguments")));
    let args = out.arguments.clone();
    let empty = Mapping::new();
    let providers = get(document, "script-providers")
        .and_then(Value::as_mapping)
        .unwrap_or(&empty);
    let stash_providers = rule_providers(&mut out, get(document, "rule-providers"), &args, values);
    let meta = [
        "rule-providers",
        "name",
        "desc",
        "icon",
        "category",
        "author",
        "homepage",
        "openUrl",
        "manual",
        "date",
        "version",
        "arguments",
        "arguments-version",
        "script-providers",
    ];
    for (key, value) in document {
        let Some(key) = key.as_str() else {
            out.skip(&scalar(key), &scalar(key), SkipReason::Section);
            continue;
        };
        if key == "http" && value.is_mapping() {
            for (name, value) in value.as_mapping().unwrap() {
                let name = scalar(name);
                if !value.is_sequence()
                    || !matches!(
                        name.as_str(),
                        "mitm"
                            | "url-rewrite"
                            | "rewrite"
                            | "header-rewrite"
                            | "body-rewrite"
                            | "mock"
                            | "script"
                    )
                {
                    out.skip("http", &name, SkipReason::Setting);
                    continue;
                }
                for item in value.as_sequence().unwrap() {
                    let line = text(Some(item), &args, values);
                    match name.as_str() {
                        "mitm" => {
                            let host = line.strip_suffix(":*").unwrap_or(&line).trim();
                            if !host.is_empty() {
                                out.mitm.hostname.push(host.into());
                            }
                        }
                        "url-rewrite" | "rewrite" => url_rewrite(&mut out, &name, &line),
                        "header-rewrite" => {
                            if let Some(m) = HEADER.captures(&line) {
                                out.mitm.header_rewrite.push(format!(
                                    "http-{} {} header-{} {}",
                                    &m[2],
                                    field(&m[1]),
                                    &m[3],
                                    &m[4]
                                ));
                            } else {
                                out.skip(&name, &line, SkipReason::Unreadable);
                            }
                        }
                        "body-rewrite" => match BODY.captures(&line) {
                            Some(m) if &m[3] == "replace-regex" => out
                                .mitm
                                .body_rewrite
                                .push(format!("http-{} {} {}", &m[2], field(&m[1]), &m[4])),
                            Some(m) if &m[3] == "jq" => out
                                .mitm
                                .body_rewrite
                                .push(format!("http-{}-jq {} {}", &m[2], field(&m[1]), &m[4])),
                            // _readStashBodyRewrite: JSON edits as jq that
                            // leaves null and false be.
                            Some(m) if matches!(&m[3], "json-add" | "json-replace" | "json-del") => {
                                let jq = super::loon::json_edit_args(&m[4])
                                    .and_then(|args| super::loon::json_edit_jq(&m[3][5..], &args, true));
                                match jq {
                                    Some(jq) => out
                                        .mitm
                                        .body_rewrite
                                        .push(format!("http-{}-jq {} {jq}", &m[2], field(&m[1]))),
                                    None => out.skip(&name, &line, SkipReason::Unreadable),
                                }
                            }
                            _ => out.skip(&name, &line, SkipReason::Unreadable),
                        },
                        "mock" => mock(&mut out, &name, item, &args, values, resources),
                        "script" => {
                            script(&mut out, &name, item, providers, &args, values, resources)
                        }
                        _ => unreachable!(),
                    }
                }
            }
        } else if key == "cron" && value.is_mapping() {
            for (name, value) in value.as_mapping().unwrap() {
                if name.as_str() == Some("script") && value.is_sequence() {
                    for item in value.as_sequence().unwrap() {
                        script(&mut out, "cron", item, providers, &args, values, resources);
                    }
                } else {
                    out.skip("cron", &scalar(name), SkipReason::Setting);
                }
            }
        } else if key == "rules" && value.is_sequence() {
            for item in value.as_sequence().unwrap() {
                let before = out.skipped.len();
                read_rule(&mut out, "rules", &text(Some(item), &args, values), &super::RuleContext { rulesets: &[], resources, stash_providers: &stash_providers });
                for skip in &mut out.skipped[before..] {
                    skip.line = shown(item);
                }
            }
        } else if key == "dns" && value.is_mapping() {
            // _readStashDns.
            let mut network = super::super::network::Builder::default();
            for (line, why) in network.read_stash_dns(value.as_mapping().unwrap(), source) {
                let reason = match why {
                    super::super::network::Refused::Setting => SkipReason::Setting,
                    super::super::network::Refused::Unreadable => SkipReason::Unreadable,
                };
                out.skip("dns", &line, reason);
            }
            out.network = network.finish(&[]);
        } else if !meta.contains(&key) {
            out.skip(key, key, SkipReason::Section);
        }
    }
    out
}
/// _readStashRuleProviders: http and inline providers become the module's
/// own rule sets, the path left to the core; a file names data the module
/// does not carry.
fn rule_providers(
    out: &mut Content,
    providers: Option<&Value>,
    args: &[Argument],
    values: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut names = Vec::new();
    let Some(providers) = providers.and_then(Value::as_mapping) else {
        return names;
    };
    for (name, value) in providers {
        let name = scalar(name);
        let kind = value.get("type").and_then(Value::as_str);
        let Some(fields) = value.as_mapping().filter(|_| matches!(kind, Some("http" | "inline"))) else {
            let reason = if kind == Some("file") { SkipReason::RelativeData } else { SkipReason::Unreadable };
            out.skip("rule-providers", &name, reason);
            continue;
        };
        let mut provider = Mapping::new();
        for (key, field) in fields {
            if key.as_str() == Some("path") {
                continue;
            }
            let field = if field.is_string() { Value::String(text(Some(field), args, values)) } else { field.clone() };
            provider.insert(key.clone(), field);
        }
        let provider = Value::Mapping(provider);
        let mapped = super::rule_set_name(&format!("stash:{name}:{}", serde_json::to_string(&provider).unwrap_or_default()));
        if !out.rule_providers.iter().any(|(n, _)| *n == mapped) {
            out.rule_providers.push((mapped.clone(), provider));
        }
        names.push((name, mapped));
    }
    names
}
fn url_rewrite(out: &mut Content, section: &str, line: &str) {
    let Some(tokens) = tokens(line).filter(|t| t.len() >= 2) else {
        out.skip(section, line, SkipReason::Unreadable);
        return;
    };
    let kind = tokens.last().unwrap().text.to_ascii_lowercase();
    if matches!(
        kind.as_str(),
        "reject" | "reject-img" | "reject-dict" | "reject-array" | "reject-200"
    ) {
        out.mitm
            .url_rewrite
            .push(format!("{} {kind}", field(&tokens[0].text)));
    } else if tokens.len() == 3 && matches!(kind.as_str(), "302" | "307" | "transparent") {
        out.mitm.url_rewrite.push(format!(
            "{} {} {}",
            field(&tokens[0].text),
            field(&tokens[1].text),
            if kind == "transparent" {
                "header"
            } else {
                &kind
            }
        ));
    } else {
        out.skip(section, line, SkipReason::Unreadable);
    }
}
fn mock(
    out: &mut Content,
    section: &str,
    item: &Value,
    args: &[Argument],
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
) {
    let Some(item_map) = item
        .as_mapping()
        .filter(|m| get(m, "match").is_some_and(|v| !v.is_null()))
    else {
        out.skip(section, &shown(item), SkipReason::Unreadable);
        return;
    };
    let t = |key: &str| text(get(item_map, key), args, values);
    let body = t("text");
    let (kind, data) = if get(item_map, "base64").is_some_and(|v| !v.is_null()) {
        ("base64", t("base64"))
    } else if body.contains(['\r', '\n']) {
        ("base64", super::super::base64::encode(body.as_bytes()))
    } else {
        ("text", body)
    };
    let mut params = vec![("data-type".into(), kind.into()), ("data".into(), data)];
    if get(item_map, "status-code").is_some_and(|v| !v.is_null()) {
        params.push(("status-code".into(), t("status-code")));
    }
    if let Some(headers) = get(item_map, "headers")
        .and_then(Value::as_mapping)
        .filter(|m| !m.is_empty())
    {
        params.push((
            "header".into(),
            headers
                .iter()
                .map(|(k, v)| format!("{}:{}", scalar(k), text(Some(v), args, values)))
                .collect::<Vec<_>>()
                .join("|"),
        ));
    }
    add_map_local(out, section, &shown(item), &t("match"), params, resources);
}
#[allow(clippy::too_many_arguments)]
fn script(
    out: &mut Content,
    section: &str,
    item: &Value,
    providers: &Mapping,
    args: &[Argument],
    values: &BTreeMap<String, String>,
    resources: &BTreeMap<String, String>,
) {
    let shown = shown(item);
    let Some(item) = item.as_mapping() else {
        out.skip(section, &shown, SkipReason::Unreadable);
        return;
    };
    let t = |key: &str| text(get(item, key), args, values);
    let cron = section == "cron";
    let declared = get(item, "type")
        .map(scalar)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let declared = if cron {
        "cron"
    } else {
        match declared.as_str() {
            "request" => "http-request",
            "response" => "http-response",
            other => other,
        }
    };
    if runnable(declared) {
        out.declared_script_lines.push(shown.clone());
    }
    let kind = if cron {
        "cron"
    } else {
        match t("type").to_ascii_lowercase().as_str() {
            "request" => "http-request",
            "response" => "http-response",
            _ => {
                out.skip(section, &shown, SkipReason::ScriptType);
                return;
            }
        }
    };
    let name = t("name");
    let provider = get(providers, &name).and_then(Value::as_mapping);
    let mut path = provider
        .map(|m| text(get(m, "url"), args, values))
        .unwrap_or_default();
    if path.is_empty() {
        if let Some(payload) = provider.and_then(|m| get(m, "payload")).filter(|v| v.is_string()) {
            path = out.inline(text(Some(payload), args, values));
        }
    }
    let mut fields = vec![("type", kind.into())];
    if let Some(v) = get(item, if cron { "cron" } else { "match" }).filter(|v| !v.is_null()) {
        fields.push((
            if cron { "cronexp" } else { "pattern" },
            text(Some(v), args, values),
        ));
    }
    let mut after = Vec::new();
    for (source, target) in [
        ("require-body", "requires-body"),
        ("binary-mode", "binary-body-mode"),
        ("max-size", "max-size"),
        ("timeout", "timeout"),
    ] {
        if let Some(v) = get(item, source).filter(|v| !v.is_null()) {
            after.push((target, text(Some(v), args, values)));
        }
    }
    if get(item, "argument").is_some_and(|v| !v.is_null()) {
        let arg = t("argument");
        if !arg.is_empty() {
            after.push(("argument", arg));
        }
    }
    add_script(out, section, &shown, &name, &path, fields, after, resources);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 'write out a script provider that carries its payload'.
    #[test]
    fn writes_out_a_script_provider_that_carries_its_payload() {
        let source = "name: Inline\nhttp:\n  script:\n    - match: ^https?://a\\.test/list\n      name: inline\n      type: response\nscript-providers:\n  inline:\n    payload: |\n      $done({})\n";
        let none = BTreeMap::new();
        let pending = crate::mitm::module::parse(source, &none, &none);
        let (key, text) = pending.inline_resources.first_key_value().unwrap();
        assert_eq!(text, "$done({})\n");
        // mitm_module.dart: sha256 of the text, 16 digits.
        assert!(key.starts_with("inline:") && key.ends_with(".js") && key.len() == "inline:.js".len() + 16);
        assert!(pending.resource_urls.is_empty());
        assert_eq!(pending.skipped.len(), 1);
        assert_eq!(pending.skipped[0].reason, SkipReason::NotDownloaded);
        let written = crate::mitm::module::parse(source, &none, &BTreeMap::from([(key.clone(), "in0.js".into())]));
        assert_eq!(written.mitm.script, [r"inline = type=http-response,pattern=^https?://a\.test/list,script-path=in0.js"]);
        assert!(written.skipped.is_empty());

        // A provider with an address downloads it, whatever its payload.
        let remote = source.replace("    payload: |", "    url: https://cdn.example.com/a.js\n    payload: |");
        let remote = crate::mitm::module::parse(&remote, &none, &none);
        assert!(remote.inline_resources.is_empty() && remote.resource_urls.contains("https://cdn.example.com/a.js"));
    }
    // Exact override fixture from test/common/mitm_module_test.dart (be847366).
    const SOURCE: &str = include_str!("../../../tests/fixtures/mitm-stash.yaml");
    #[test]
    fn stash_rule_providers_become_the_modules_rule_sets() {
        let source = "name: Sets\narguments:\n  host:\n    type: input\n    default: e.test\nrule-providers:\n  ads:\n    type: http\n    behavior: domain\n    url: https://${args.host}/ads.txt\n    path: ./ads.txt\n  inline-set:\n    type: inline\n    behavior: classical\n    payload: ['DOMAIN,a.example']\n  local:\n    type: file\n    path: ./local.txt\nrules:\n  - RULE-SET,ads,REJECT\n  - RULE-SET,inline-set,DIRECT\n  - RULE-SET,local,DIRECT\n";
        let c = super::super::parse(source, &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(c.rule_providers.len(), 2);
        let (ads, def) = &c.rule_providers[0];
        assert_eq!(def["url"], "https://e.test/ads.txt");
        assert!(def.get("path").is_none());
        assert_eq!(c.rule_providers[1].1["payload"][0], "DOMAIN,a.example");
        assert_eq!(c.rules, [format!("RULE-SET,{ads},REJECT"), format!("RULE-SET,{},DIRECT", c.rule_providers[1].0)]);
        let skipped: Vec<_> = c.skipped.iter().map(|s| (s.section.as_str(), s.line.as_str(), &s.reason)).collect();
        assert_eq!(
            skipped,
            [("rule-providers", "local", &SkipReason::RelativeData), ("rules", "RULE-SET,local,DIRECT", &SkipReason::Rule)]
        );
    }
    #[test]
    fn upstream_stash_fixture_preserves_lists_arguments_scripts_and_skip_reasons() {
        let values = BTreeMap::from([("region".into(), "JP".into())]);
        let resources = BTreeMap::from([
            ("https://cdn.test/list.js".into(), "list0.js".into()),
            ("https://cdn.test/checkin.js".into(), "checkin0.js".into()),
        ]);
        let c = super::super::parse(SOURCE, &values, &resources);
        assert_eq!(c.name.as_deref(), Some("Stash Ads"));
        assert_eq!(c.description.as_deref(), Some("Blocks ads"));
        assert_eq!(
            c.arguments
                .iter()
                .map(|a| (a.name.as_str(), a.default_value.as_str(), &a.kind))
                .collect::<Vec<_>>(),
            [
                ("policy", "REJECT", &ArgumentType::Select),
                ("verbose", "false", &ArgumentType::Toggle),
                ("region", "HK", &ArgumentType::Input)
            ]
        );
        assert_eq!(c.mitm.hostname, ["a.com", "*.b.com", "c.com:8443"]);
        assert_eq!(
            c.mitm.url_rewrite,
            [
                r"^https?://a\.com/ad reject-img",
                r"^https?://a\.com/old https://a.com/new 307",
                r"^https?://a\.com/in https://a.com/out header"
            ]
        );
        assert_eq!(
            c.mitm.header_rewrite,
            [
                r"http-request ^https?://a\.com header-del X-Ad",
                r"http-response ^https?://a\.com header-add X-Seen 1"
            ]
        );
        assert_eq!(
            c.mitm.body_rewrite,
            [
                r#"http-response ^https?://a\.com/api "ad":true "ad":false"#,
                r"http-response-jq ^https?://a\.com/api del(.ads)",
                r"http-response-jq ^https?://a\.com/api if (.ads | . != null and . != false) then del(.ads) else . end"
            ]
        );
        assert_eq!(
            c.mitm.map_local,
            [
                r#"^https?://a\.com/empty data-type="text" data="{}" status-code="200" header="Content-Type:application/json""#,
                r#"^https?://a\.com/blob data-type="base64" data="AAEC""#,
                r#"^https?://a\.com/lines data-type="base64" data="b25lCnR3bwo=""#
            ]
        );
        assert_eq!(
            c.mitm.script,
            [
                r#"list = type=http-response,pattern=^https?://a\.com/list,script-path=list0.js,requires-body=true,timeout=10,argument="{\"region\":\"JP\",\"verbose\":false}""#,
                r#"checkin = type=cron,cronexp="0 8 * * *",script-path=checkin0.js,timeout=60"#
            ]
        );
        assert_eq!(c.declared_script_lines.len(), 3);
        assert_eq!(c.resource_urls, resources.keys().cloned().collect());
        assert_eq!(
            c.rules,
            [
                "DOMAIN,ads.a.com,REJECT",
                "DOMAIN-SUFFIX,track.a.com,REJECT"
            ]
        );
        assert_eq!(
            c.skipped
                .iter()
                .map(|s| (s.section.as_str(), &s.reason))
                .collect::<Vec<_>>(),
            [
                ("http", &SkipReason::Setting),
                ("script", &SkipReason::RelativeData),
                ("script", &SkipReason::ScriptType),
                ("tiles", &SkipReason::Section),
                ("rules", &SkipReason::Rule),
                // An argument left unexpanded names no exit.
                ("rules", &SkipReason::Rule)
            ]
        );
        // 5766b05 _readStashDns: a list goes ahead of the profile's.
        assert_eq!(c.network.nameserver.as_ref().map(|e| (e.replace, e.before.clone())), Some((false, vec!["1.1.1.1".to_string()])));
        assert_eq!(c.skipped[5].line, r"DOMAIN,keep.a.com,$${args.policy}");
        let c = super::super::parse(
            SOURCE,
            &BTreeMap::from([("policy".into(), "DIRECT".into())]),
            &BTreeMap::new(),
        );
        assert_eq!(c.rules[0], "DOMAIN,ads.a.com,DIRECT");
    }
    #[test]
    fn typed_json_and_escaped_substitutions_keep_original_semantics() {
        let c=super::super::parse("arguments:\n  count:\n    type: input\n    value-type: integer\n    default: 3\n  flag:\n    type: switch\nhttp:\n  mock:\n    - match: '^x'\n      text: '${args.count|json},${args.flag|json},$${args.count},${args.missing}'\n",&BTreeMap::new(),&BTreeMap::new());
        assert!(c.mitm.map_local[0].contains("3,false,${args.count},${args.missing}"));
        assert!(c.arguments[0].number);
    }
}
