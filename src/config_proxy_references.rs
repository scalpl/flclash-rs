//! FlClash models/references.dart: DNS dialers, group defaults and saved picks.
use serde_yaml::Value;
use std::collections::HashMap;

fn decoded_or_self(text: &str) -> std::borrow::Cow<'_, str> {
    // Dart Uri.decodeComponent rejects any malformed escape or invalid UTF-8.
    let bytes = text.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'%'
            && (i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit())
        {
            return text.into();
        }
    }
    percent_encoding::percent_decode_str(text)
        .decode_utf8()
        .unwrap_or_else(|_| text.into())
}
fn fragment_name(text: &str) -> String {
    text.replace('%', "%25")
        .replace(' ', "%20")
        .replace(',', "%2C")
        .replace(';', "%3B")
}
/// mihomo decodes the whole fragment, then the last part without '=' wins.
pub fn dns_proxies(server: &str) -> Vec<String> {
    let (head, fragment) = server
        .split_once('#')
        .map_or((server, None), |(h, f)| (h, Some(f)));
    let mut result = Vec::new();
    if let Some((scheme, host)) = head.split_once("://") {
        if matches!(
            scheme.to_ascii_lowercase().as_str(),
            "ts" | "tailscale" | "et" | "easytier"
        ) {
            let host = &host[..host.find(['/', '?']).unwrap_or(host.len())];
            if !host.is_empty() {
                result.push(decoded_or_self(host).into_owned());
            }
        }
    }
    if let Some(fragment) = fragment {
        if let Some(dialer) = decoded_or_self(fragment)
            .split('&')
            .filter(|p| !p.contains('='))
            .last()
            .filter(|p| !p.is_empty())
        {
            result.push(dialer.into());
        }
    }
    result
}
pub fn dns_server(server: &str, names: &HashMap<String, String>) -> String {
    let (head, fragment) = server
        .split_once('#')
        .map_or((server, None), |(h, f)| (h, Some(f)));
    let mut head = head.to_string();
    if let Some((scheme, host)) = head.split_once("://") {
        if matches!(
            scheme.to_ascii_lowercase().as_str(),
            "ts" | "tailscale" | "et" | "easytier"
        ) {
            let start = scheme.len() + 3;
            let end = start + host.find(['/', '?']).unwrap_or(host.len());
            if let Some(new) = names.get(decoded_or_self(&head[start..end]).as_ref()) {
                head.replace_range(start..end, new);
            }
        }
    }
    let Some(fragment) = fragment else {
        return head;
    };
    let parts = fragment
        .split('&')
        .map(|part| {
            if part.contains('=') {
                return part.to_string();
            }
            names
                .get(decoded_or_self(part).as_ref())
                .map(|new| fragment_name(new))
                .unwrap_or_else(|| part.to_string())
        })
        .collect::<Vec<_>>();
    format!("{head}#{}", parts.join("&"))
}
fn policy(value: &str, names: &HashMap<String, String>) -> String {
    let parts: Vec<_> = value
        .split([',', ' ', ';'])
        .filter(|s| !s.is_empty())
        .collect();
    // The upstream extension returns the original string for zero/one part.
    let parts = if parts.len() > 1 { parts } else { vec![value] };
    let next: Vec<_> = parts.iter().map(|s| dns_server(s, names)).collect();
    if parts.iter().zip(&next).all(|(a, b)| *a == b) {
        value.into()
    } else {
        next.join(", ")
    }
}
fn named(value: &mut Value, names: &HashMap<String, String>) {
    if let Some(new) = value.as_str().and_then(|s| names.get(s)) {
        *value = new.clone().into();
    }
}
pub fn rename_overrides(value: &mut Value, names: &HashMap<String, String>) {
    if names.is_empty() {
        return;
    }
    if let Some(groups) = value
        .get_mut("proxy-groups")
        .and_then(Value::as_sequence_mut)
    {
        for group in groups {
            for key in ["default-selected", "empty-fallback"] {
                if let Some(v) = group.get_mut(key) {
                    named(v, names);
                }
            }
        }
    }
    if let Some(dns) = value.get_mut("dns") {
        for key in [
            "default-nameserver",
            "nameserver",
            "fallback",
            "proxy-server-nameserver",
            "direct-nameserver",
        ] {
            if let Some(list) = dns.get_mut(key).and_then(Value::as_sequence_mut) {
                for value in list {
                    if let Value::String(text) = value {
                        *text = dns_server(text, names);
                    }
                }
            }
        }
        for key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
            if let Some(map) = dns.get_mut(key).and_then(Value::as_mapping_mut) {
                for value in map.values_mut() {
                    match value {
                        Value::String(text) => *text = policy(text, names),
                        Value::Sequence(list) => {
                            for value in list {
                                if let Value::String(text) = value {
                                    *text = dns_server(text, names);
                                }
                            }
                        }
                        _ => (),
                    }
                }
            }
        }
    }
    if let Some(ntp) = value.get_mut("ntp").and_then(|v| v.get_mut("dialer-proxy")) {
        named(ntp, names);
    }
}
/// A provider may supply a node with the same name as a local group.
pub fn can_rename_node(value: &Value, old: &str, new: &str) -> bool {
    !value["proxy-groups"]
        .as_sequence()
        .into_iter()
        .flatten()
        .any(|g| {
            g["name"]
                .as_str()
                .is_some_and(|name| name == old || name == new)
        })
}
pub fn rename_picks(
    profile: &mut crate::store::Profile,
    original: &Value,
    names: &HashMap<String, String>,
    groups: bool,
) {
    let key = |s: &str| {
        if groups {
            names.get(s).cloned().unwrap_or_else(|| s.into())
        } else {
            s.into()
        }
    };
    profile.selected_map = profile
        .selected_map
        .iter()
        .map(|(group, pick)| {
            let explicit = original["proxy-groups"]
                .as_sequence()
                .into_iter()
                .flatten()
                .find(|g| g["name"].as_str() == Some(group))
                .and_then(|g| g["proxies"].as_sequence())
                .is_some_and(|members| members.iter().any(|v| v.as_str() == Some(pick)));
            (
                key(group),
                if explicit {
                    names.get(pick).cloned().unwrap_or_else(|| pick.clone())
                } else {
                    pick.clone()
                },
            )
        })
        .collect();
    profile.current_group_name = key(&profile.current_group_name);
    profile.unfold_set = profile.unfold_set.iter().map(|s| key(s)).collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names() -> HashMap<String, String> {
        HashMap::from([
            ("Old".into(), "New, Proxy;1%".into()),
            ("Tail".into(), "Tail2".into()),
        ])
    }
    #[test]
    fn upstream_dns_fragments_hosts_parameters_and_escaping() {
        assert_eq!(
            dns_server("TLS://1.1.1.1#Old&ecs=Old&Tail", &names()),
            "TLS://1.1.1.1#New%2C%20Proxy%3B1%25&ecs=Old&Tail2"
        );
        assert_eq!(
            dns_server("EasyTier://Tail/path?x=Old#Old", &names()),
            "EasyTier://Tail2/path?x=Old#New%2C%20Proxy%3B1%25"
        );
        assert_eq!(
            dns_server("https://Tail/path#Tail", &names()),
            "https://Tail/path#Tail2"
        );
        let map = HashMap::from([
            ("a+b".into(), "plus".into()),
            ("a b".into(), "space".into()),
            ("%FF".into(), "bad-utf8".into()),
            ("%GG%20".into(), "bad-escape".into()),
        ]);
        assert_eq!(dns_server("1#%61+b", &map), "1#plus");
        assert_eq!(dns_server("1#a%20b", &map), "1#space");
        assert_eq!(dns_server("1#%FF", &map), "1#bad-utf8");
        assert_eq!(dns_server("1#%GG%20", &map), "1#bad-escape");
        assert_eq!(dns_server("1#ecs=%4Fld", &names()), "1#ecs=%4Fld");
    }
    #[test]
    fn upstream_policy_separators_and_unknown_fields_are_preserved() {
        let mut v: Value = serde_yaml::from_str("dns:\n  nameserver: ['1#Old']\n  default-nameserver: ['2#Old']\n  fallback: ['3#Old']\n  proxy-server-nameserver: ['4#Old']\n  direct-nameserver: ['5#Old']\n  nameserver-policy: {'+.a': '1#Old; 2', '+.keep': ' 1 ; 2 ', '+.array': ['1#Old', 42]}\n  proxy-server-nameserver-policy: {'+.a': '1#Old'}\nntp: {dialer-proxy: Old}\nproxy-groups: [{name: Old, default-selected: Old, empty-fallback: Old}]\nunknown: Old\n").unwrap();
        rename_overrides(&mut v, &names());
        for k in [
            "nameserver",
            "default-nameserver",
            "fallback",
            "proxy-server-nameserver",
            "direct-nameserver",
        ] {
            assert!(v["dns"][k][0]
                .as_str()
                .unwrap()
                .ends_with("#New%2C%20Proxy%3B1%25"));
        }
        assert_eq!(
            v["dns"]["nameserver-policy"]["+.a"],
            "1#New%2C%20Proxy%3B1%25, 2"
        );
        assert_eq!(v["dns"]["nameserver-policy"]["+.keep"], " 1 ; 2 ");
        assert_eq!(v["dns"]["nameserver-policy"]["+.array"][1], 42);
        assert_eq!(v["ntp"]["dialer-proxy"], "New, Proxy;1%");
        assert_eq!(v["proxy-groups"][0]["name"], "Old");
        assert_eq!(v["proxy-groups"][0]["empty-fallback"], "New, Proxy;1%");
        assert_eq!(v["proxy-groups"][0]["default-selected"], "New, Proxy;1%");
        assert_eq!(v["unknown"], "Old");
    }
    #[test]
    fn editing_a_node_shadowed_by_a_group_does_not_rewrite_virtual_dialers() {
        let raw = b"proxies: [{name: Old, type: direct}, {name: Other, type: direct, dialer-proxy: Old}]\nproxy-groups: [{name: Old, type: select, proxies: [REJECT]}, {name: Parent, type: select, proxies: [Old]}]\nrules: ['MATCH,Old']\ndns: {nameserver: ['1#Old']}\n";
        let next =
            crate::custom_profiles::edit(raw, "proxies", "0", Some("name: New\ntype: direct\n"))
                .unwrap();
        let y: Value = serde_yaml::from_slice(&next).unwrap();
        assert_eq!(y["proxies"][0]["name"], "New");
        assert_eq!(y["proxies"][1]["dialer-proxy"], "Old");
        assert_eq!(y["proxy-groups"][1]["proxies"][0], "Old");
        assert_eq!(y["rules"][0], "MATCH,Old");
        assert_eq!(y["dns"]["nameserver"][0], "1#Old");
    }
    #[test]
    fn upstream_picks_follow_only_explicit_members_and_group_keys() {
        let original: Value = serde_yaml::from_str("proxy-groups: [{name: Auto, proxies: [HK, Old]}, {name: Pool, use: [subscription]}, {name: Old, proxies: [US]}]").unwrap();
        let mut p = crate::store::Profile {
            selected_map: HashMap::from([
                ("Auto".into(), "HK".into()),
                ("Pool".into(), "HK".into()),
                ("Old".into(), "US".into()),
            ]),
            current_group_name: "Old".into(),
            unfold_set: ["Old".into(), "Auto".into()].into(),
            ..Default::default()
        };
        rename_picks(
            &mut p,
            &original,
            &HashMap::from([("HK".into(), "HK2".into())]),
            false,
        );
        assert_eq!(p.selected_map["Auto"], "HK2");
        assert_eq!(p.selected_map["Pool"], "HK");
        p.selected_map.insert("Auto".into(), "Old".into());
        rename_picks(
            &mut p,
            &original,
            &HashMap::from([("Old".into(), "New".into())]),
            true,
        );
        assert_eq!(p.selected_map["Auto"], "New");
        assert_eq!(p.selected_map["New"], "US");
        assert_eq!(p.current_group_name, "New");
        assert!(p.unfold_set.contains("New"));
        assert!(!can_rename_node(&original, "Old", "Renamed"));
        assert!(!can_rename_node(&original, "Node", "Pool"));
        assert!(can_rename_node(&original, "HK", "HK2"));
    }
}
