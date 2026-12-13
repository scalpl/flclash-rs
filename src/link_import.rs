//! views/profiles/add.dart `_toAdd` and profiles.dart `addProfilesFromLinks /
//! _fromShareLinks`: a profile out of a subscription link or of share links,
//! one at a time or a line each.
use crate::rule_sets::{parse_lines, url_issue, ParsedUrls};
use anyhow::{bail, Result};
use serde_yaml::{Mapping, Value};
use std::collections::HashSet;

/// constant.dart shareLinkSchemes.
const SCHEMES: &[&str] = &[
    "hysteria", "hysteria2", "hy2", "hysteria2+realm", "hy2+realm", "tuic", "trojan", "vless", "vmess", "ss", "ssr",
    "socks", "socks5", "socks5h", "anytls", "mierus",
];

/// string.dart isShareLink.
pub fn is_share_link(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, rest)| {
        !rest.is_empty() && !text.contains('\n') && SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())
    })
}

fn valid(link: &str) -> bool {
    is_share_link(link) || url_issue(link).is_none()
}

/// _toAdd's urlValidator: what keeps a single link from being added.
pub fn link_issue(link: &str) -> String {
    let link = link.trim();
    if link.is_empty() {
        "链接不能为空".into()
    } else if valid(link) {
        String::new()
    } else {
        "不是有效的订阅链接或代理分享链接".into()
    }
}

/// parseUrlInput: a share link keeps its line, whose name may hold spaces.
pub fn parse(text: &str, existing: &HashSet<String>) -> ParsedUrls {
    parse_lines(text, existing, is_share_link, valid)
}

/// BatchInput.errorOf: the first three lines at fault, or, once `attempted`,
/// that there is nothing to add.
pub fn issue(parsed: &ParsedUrls, attempted: bool) -> String {
    if !parsed.issues.is_empty() {
        let mut lines: Vec<usize> = parsed.issues.iter().map(|(line, _)| *line).collect();
        lines.dedup();
        let lines = lines.iter().take(3).map(|line| format!("第 {line} 行：不是有效的订阅链接或代理分享链接"));
        return lines.collect::<Vec<_>>().join("\n");
    }
    if attempted && parsed.entries.is_empty() {
        return if parsed.skipped_existing > 0 { "这些 URL 均已存在" } else { "链接不能为空" }.into();
    }
    String::new()
}

/// _fromShareLinks: the profile of what the core read out of each of `links`,
/// and the name it goes by.
pub fn profile(reply: &serde_json::Value, links: usize) -> Result<(Vec<u8>, String)> {
    let mut taken: HashSet<String> = crate::configuration::RESERVED.iter().map(|s| s.to_string()).collect();
    let mut proxies = Vec::new();
    for index in 0..links {
        let found = crate::proxy_link::mappings(&reply[index]);
        if found.is_empty() {
            if links == 1 {
                bail!("无法从链接中读取代理");
            }
            bail!("第 {} 条分享链接中无法读取代理", index + 1);
        }
        for mut definition in found {
            let base = crate::custom_import::link_proxy_name(&Value::Mapping(definition.clone()));
            definition.insert("name".into(), crate::custom_import::free_proxy_name(&base, &mut taken).into());
            proxies.push(definition);
        }
    }
    let first = proxies[0]["name"].as_str().unwrap_or_default().to_string();
    let name = if proxies.len() == 1 { first } else { crate::i18n::tf("{} 等 {} 个代理", &[&first, &proxies.len()]) };
    let mut config = Mapping::new();
    config.insert("proxies".into(), Value::Sequence(proxies.into_iter().map(Value::Mapping).collect()));
    Ok((serde_yaml::to_string(&config)?.into_bytes(), name))
}

/// How a failed link is named: never whole, since it may carry a token.
pub fn label(link: &str) -> String {
    url::Url::parse(link)
        .ok()
        .map(|u| match u.host_str().filter(|_| matches!(u.scheme(), "http" | "https")) {
            Some(host) => host.to_string(),
            None => format!("{}://", u.scheme()),
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lines_give_links_once_each_and_name_what_is_wrong() {
        let held = HashSet::from(["https://a.invalid/held".to_string()]);
        let parsed = parse(
            "- \"https://a.invalid/one\",\nhttps://a.invalid/held https://a.invalid/one\nss://YWVzOng@b.invalid:1#Node One\nC:\\config.yaml",
            &held,
        );
        assert_eq!(parsed.entries, ["https://a.invalid/one", "ss://YWVzOng@b.invalid:1#Node One"]);
        assert_eq!(parsed.skipped_existing, 1);
        assert_eq!(issue(&parsed, false), "第 4 行：不是有效的订阅链接或代理分享链接");
        assert_eq!(issue(&parse("not a link", &held), false).lines().count(), 1, "a line is named once");
        let empty = parse(" \n", &held);
        assert!(issue(&empty, false).is_empty());
        assert_eq!(issue(&empty, true), "链接不能为空");
        assert!(!is_share_link("https://a.invalid/") && !is_share_link("ss://") && is_share_link("VMESS://x"));
    }

    #[test]
    fn share_links_make_one_profile_of_distinct_names() {
        let reply = json!([[{"name": "A", "type": "ss"}], [{"name": "A", "type": "ss"}, {"name": "", "type": "ss", "server": "b.invalid"}]]);
        let (yaml, name) = profile(&reply, 2).unwrap();
        let value: Value = serde_yaml::from_slice(&yaml).unwrap();
        let names: Vec<_> = value["proxies"].as_sequence().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["A", "A-01", "b.invalid"]);
        // The name follows the language, which other tests switch.
        assert!(name.starts_with("A ") && name.contains('3'), "{name}");
        assert_eq!(profile(&json!([[]]), 1).unwrap_err().to_string(), "无法从链接中读取代理");
        assert!(profile(&json!([[{"name": "A"}], []]), 2).unwrap_err().to_string().starts_with("第 2 条"));
    }

    #[test]
    fn a_failed_link_is_named_without_what_it_carries() {
        assert_eq!(label("https://sub.invalid/path?token=secret"), "sub.invalid");
        assert_eq!(label("trojan://secret@h.invalid:443"), "trojan://");
    }
}
