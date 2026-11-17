//! Import links and exchange-to-module editing helpers from mitm_module.dart.
use super::{field, section};
use std::collections::BTreeSet;
fn decode_path(s: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut at = 0;
    while at < s.len() {
        if s.as_bytes()[at] == b'%' {
            let end = at.checked_add(3)?;
            let hex = s.get(at + 1..end)?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            at = end;
        } else {
            bytes.push(s.as_bytes()[at]);
            at += 1;
        }
    }
    String::from_utf8(bytes).ok()
}
pub fn urls(input: &str) -> Vec<String> {
    let input = input.trim();
    let Ok(uri) = url::Url::parse(input) else {
        return Vec::new();
    };
    let action = format!("{}{}", uri.host_str().unwrap_or(""), uri.path()).replace('/', "");
    let query: std::collections::BTreeMap<_, _> = uri
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let value = |key: &str| query.get(key).cloned().into_iter().collect::<Vec<_>>();
    let candidates = match uri.scheme() {
        "http" | "https" if uri.host_str() == Some("link.stash.ws") => {
            let segments: Option<Vec<_>> = uri
                .path()
                .trim_start_matches('/')
                .split('/')
                .map(decode_path)
                .collect();
            let Some(segments) = segments.filter(|s| s.len() >= 2 && s[0] == "install-override")
            else {
                return Vec::new();
            };
            vec![format!(
                "{}://{}",
                query.get("scheme").map(String::as_str).unwrap_or("https"),
                segments[1..].join("/")
            )]
        }
        "http" | "https" => vec![input.into()],
        "surge" if action == "install-module" => value("url"),
        "loon" if action == "import" => value("plugin"),
        "shadowrocket" if action == "install" => value("module"),
        "stash" | "clash" if action == "install-override" => value("url"),
        "quantumult-x" if matches!(action.as_str(), "add-resource" | "update-configuration") => {
            let json: serde_json::Value = match serde_json::from_str(
                query
                    .get("remote-resource")
                    .map(String::as_str)
                    .unwrap_or(""),
            ) {
                Ok(v) => v,
                Err(_) => return Vec::new(),
            };
            json["rewrite_remote"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .map(|s| s.split(',').next().unwrap_or("").trim().to_string())
                .collect()
        }
        _ => Vec::new(),
    };
    candidates
        .into_iter()
        .filter(|s| {
            url::Url::parse(s)
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        })
        .collect()
}
pub fn url_pattern(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let mut escaped = String::from("^");
    for c in path.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped.push_str(r"(\?|$)");
    escaped
}
pub fn reject_line(url: &str) -> String {
    format!("{} reject", field(&url_pattern(url)))
}
pub fn map_local_line(url: &str, file: Option<&str>, status: i64, content_type: &str) -> String {
    let mut out = format!(
        "{} data-type={} data={}",
        field(&url_pattern(url)),
        if file.is_some() { "file" } else { "text" },
        field(file.unwrap_or(""))
    );
    if status > 200 && status <= 999 {
        out.push_str(&format!(" status-code={status}"));
    }
    if !content_type.is_empty() {
        out.push_str(&format!(
            " header={}",
            field(&format!("Content-Type:{content_type}"))
        ));
    }
    out
}
pub fn attachment_name(url: &str, taken: &BTreeSet<String>) -> String {
    let path = url::Url::parse(url)
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| url.split(['?', '#']).next().unwrap_or("").into());
    let segment = path
        .split('/')
        .rfind(|s| !s.is_empty())
        .and_then(decode_path)
        .unwrap_or_default();
    let base: String = segment
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = if base.is_empty() || base.starts_with('.') {
        format!("response{base}")
    } else {
        base
    };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name.as_str(), String::new()),
    };
    let mut candidate = name.clone();
    let mut index = 2;
    while taken.contains(&candidate) {
        candidate = format!("{stem}-{index}{extension}");
        index += 1;
    }
    candidate
}
pub fn add_line(text: &str, target: &str, line: &str) -> Option<String> {
    if !text.lines().any(|l| section(l.trim()).is_some()) {
        if let Ok(serde_yaml::Value::Mapping(map)) = serde_yaml::from_str(text) {
            if ["http", "script-providers", "cron", "rules", "tiles"]
                .iter()
                .any(|k| map.contains_key(serde_yaml::Value::String((*k).into())))
            {
                return None;
            }
        }
    }
    let mut lines: Vec<_> = text.split('\n').map(str::to_string).collect();
    let header = lines
        .iter()
        .position(|s| section(s.trim()).is_some_and(|name| name.eq_ignore_ascii_case(target)));
    let Some(header) = header else {
        let head = text.trim_end();
        return Some(format!(
            "{}[{target}]\n{line}\n",
            if head.is_empty() {
                String::new()
            } else {
                format!("{head}\n\n")
            }
        ));
    };
    let mut end = header + 1;
    for (at, item) in lines.iter().enumerate().skip(end) {
        if section(item.trim()).is_some() {
            break;
        }
        if !item.trim().is_empty() {
            end = at + 1;
        }
    }
    lines.insert(end, line.into());
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_install_links_resolve_web_modules_and_filter_other_resource_types() {
        for (input, expected) in [
            (
                "surge:///install-module?url=https%3A%2F%2Fcdn.test%2Fa.sgmodule",
                "https://cdn.test/a.sgmodule",
            ),
            (
                "loon://import?plugin=https%3A%2F%2Fcdn.test%2Fa.plugin",
                "https://cdn.test/a.plugin",
            ),
            (
                "shadowrocket://install?module=https%3A%2F%2Fcdn.test%2Fa.conf",
                "https://cdn.test/a.conf",
            ),
            (
                "stash://install-override?url=https%3A%2F%2Fcdn.test%2Fa.yaml",
                "https://cdn.test/a.yaml",
            ),
            (
                "https://link.stash.ws/install-override/cdn.test/a.yaml?scheme=http",
                "http://cdn.test/a.yaml",
            ),
        ] {
            assert_eq!(urls(input), [expected]);
        }
        assert!(urls("surge:///install-config?url=https://cdn.test/a").is_empty());
        assert!(urls("stash://install-override?url=file:///x").is_empty());
        let payload=serde_json::json!({"rewrite_remote":["https://cdn.test/a.conf, tag=demo",12],"server_remote":["https://cdn.test/sub"]}).to_string();
        let link = format!(
            "quantumult-x:///add-resource?{}",
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair("remote-resource", &payload)
                .finish()
        );
        assert_eq!(urls(&link), ["https://cdn.test/a.conf"]);
    }
    #[test]
    fn exchange_rules_escape_url_and_preserve_section_content() {
        let rule = reject_line("https://example.com/a.b?q=1#x");
        assert_eq!(rule, r"^https://example\.com/a\.b(\?|$) reject");
        assert_eq!(
            add_line(
                "#!name=demo\n[URL Rewrite]\na reject\n\n[MITM]\nhostname=x\n",
                "url rewrite",
                &rule
            )
            .unwrap(),
            format!("#!name=demo\n[URL Rewrite]\na reject\n{rule}\n\n[MITM]\nhostname=x\n")
        );
        assert!(add_line("http:\n  mitm: [example.com]", "URL Rewrite", &rule).is_none());
        assert_eq!(
            map_local_line(
                "https://example.com/a",
                Some("reply.json"),
                403,
                "application/json"
            ),
            r"^https://example\.com/a(\?|$) data-type=file data=reply.json status-code=403 header=Content-Type:application/json"
        );
        assert!(map_local_line("https://example.com", None, 200, "")
            .ends_with("data-type=text data=\"\""));
    }
    #[test]
    fn attachment_names_are_sanitized_without_overwriting_existing_files() {
        assert_eq!(
            attachment_name(
                "https://example.com/a%20b.json",
                &BTreeSet::from(["a_b.json".into(), "a_b-2.json".into()])
            ),
            "a_b-3.json"
        );
        assert_eq!(
            attachment_name("https://example.com/.hidden", &BTreeSet::new()),
            "response.hidden"
        );
        assert_eq!(
            attachment_name("https://example.com/", &BTreeSet::new()),
            "response"
        );
    }
}
