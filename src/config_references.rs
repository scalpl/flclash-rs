//! models/references.dart: rule-provider references in rules and overrides.
//! This is deliberately schema-specific, not a recursive string replacement.
use regex::{Captures, Regex};
use serde_yaml::Value;
use std::{collections::HashMap, sync::OnceLock};

fn nested() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(\(\s*RULE-SET\s*,\s*)([^,()]+?)(\s*[,)])").unwrap())
}
fn leading() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(\s*RULE-SET\s*,\s*)([^,]+?)(\s*(?:,|$))").unwrap())
}

fn replacement(capture: &Captures<'_>, names: &HashMap<String, String>) -> String {
    format!(
        "{}{}{}",
        &capture[1],
        names
            .get(&capture[2])
            .map(String::as_str)
            .unwrap_or(&capture[2]),
        &capture[3]
    )
}
fn rule_text(text: &str, names: &HashMap<String, String>) -> String {
    let first = leading().replace(text, |capture: &Captures<'_>| replacement(capture, names));
    nested()
        .replace_all(&first, |capture: &Captures<'_>| replacement(capture, names))
        .into_owned()
}

/// A policy key naming one set consumes its whole suffix; comma lists and
/// other matcher fields consume up to the next colon, exactly as upstream.
fn entry(text: &str, names: &HashMap<String, String>, policy_key: bool) -> String {
    const PREFIX: &str = "rule-set:";
    if !text
        .get(..PREFIX.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(PREFIX))
    {
        return text.into();
    }
    let start = PREFIX.len();
    let end = if policy_key && !text[start..].contains(',') {
        text.len()
    } else {
        text[start..]
            .find(':')
            .map_or(text.len(), |index| start + index)
    };
    let renamed = text[start..end]
        .split(',')
        .map(|name| names.get(name).map(String::as_str).unwrap_or(name))
        .collect::<Vec<_>>()
        .join(",");
    format!("{}{renamed}{}", &text[..start], &text[end..])
}

fn update(value: &mut Value, rename: impl FnOnce(&str) -> String) -> bool {
    let Value::String(text) = value else {
        return false;
    };
    let next = rename(text);
    if *text == next {
        return false;
    }
    *text = next;
    true
}

/// Does not rename provider definitions: the caller validates/moves that key
/// in the same transaction. Unknown fields and non-string values are retained.
pub fn rename_rule_sets(config: &mut Value, names: &HashMap<String, String>) -> bool {
    if names.is_empty() {
        return false;
    }
    let mut changed = false;
    if let Some(rules) = config.get_mut("rules").and_then(Value::as_sequence_mut) {
        for rule in rules {
            changed |= update(rule, |text| {
                match text
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_uppercase()
                    .as_str()
                {
                    "RULE-SET" => leading()
                        .replace(text, |capture: &Captures<'_>| replacement(capture, names))
                        .into_owned(),
                    "AND" | "OR" | "NOT" | "SUB-RULE" => nested()
                        .replace_all(text, |capture: &Captures<'_>| replacement(capture, names))
                        .into_owned(),
                    _ => text.into(),
                }
            });
        }
    }
    if let Some(dns) = config.get_mut("dns") {
        for key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
            if let Some(policy) = dns.get_mut(key).and_then(Value::as_mapping_mut) {
                let previous = std::mem::take(policy);
                for (mut key, value) in previous {
                    changed |= update(&mut key, |text| entry(text, names, true));
                    policy.insert(key, value);
                }
            }
        }
        if let Some(filters) = dns
            .get_mut("fake-ip-filter")
            .and_then(Value::as_sequence_mut)
        {
            for filter in filters {
                changed |= update(filter, |text| rule_text(&entry(text, names, false), names));
            }
        }
    }
    if let Some(sniffer) = config.get_mut("sniffer") {
        for key in [
            "force-domain",
            "skip-domain",
            "skip-src-address",
            "skip-dst-address",
        ] {
            if let Some(entries) = sniffer.get_mut(key).and_then(Value::as_sequence_mut) {
                for item in entries {
                    changed |= update(item, |text| entry(text, names, false));
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(values: &[(&str, &str)]) -> HashMap<String, String> {
        values
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }
    #[test]
    fn upstream_nested_sets_and_direct_rules_change_only_exact_names() {
        let mut value: Value=serde_yaml::from_str("rules:\n  - 'OR,((RULE-SET,a),(RULE-SET,ab)),DIRECT'\n  - ' RULE-SET , a ,DIRECT,no-resolve,src,custom-option'\n  - 'SUB-RULE,(AND,((RULE-SET,a),(NETWORK,TCP))),child'\n  - 'DOMAIN-REGEX,(RULE-SET,a),DIRECT'\n  - 'MATCH,a'\nunknown: {text: 'RULE-SET,a,DIRECT'}\n").unwrap();
        let unchanged = value.clone();
        assert!(rename_rule_sets(&mut value, &names(&[("a", "z")])));
        assert_eq!(value["rules"][0], "OR,((RULE-SET,z),(RULE-SET,ab)),DIRECT");
        assert_eq!(
            value["rules"][1],
            " RULE-SET , z ,DIRECT,no-resolve,src,custom-option"
        );
        assert_eq!(
            value["rules"][2],
            "SUB-RULE,(AND,((RULE-SET,z),(NETWORK,TCP))),child"
        );
        assert_eq!(value["rules"][3], unchanged["rules"][3]);
        assert_eq!(value["rules"][4], unchanged["rules"][4]);
        assert_eq!(value["unknown"], unchanged["unknown"]);
    }
    #[test]
    fn upstream_policy_colons_and_matcher_suffixes_are_preserved() {
        let mut value:Value=serde_yaml::from_str("dns:\n  nameserver-policy: {'rule-set:a,b:c': '1.1.1.1', 'rule-set:d:e': '8.8.8.8', 'geosite:cn': '9.9.9.9'}\n  proxy-server-nameserver-policy: {'RULE-SET:a': ['127.0.0.1']}\nsniffer:\n  force-domain: ['rule-set:a,b:c']\n  skip-domain: ['rule-set:a:suffix']\n  skip-src-address: ['rule-set:a']\n  skip-dst-address: ['rule-set:b']\n").unwrap();
        rename_rule_sets(&mut value, &names(&[("a", "A"), ("d:e", "D")]));
        assert_eq!(
            value["dns"]["nameserver-policy"]["rule-set:A,b:c"],
            "1.1.1.1"
        );
        assert_eq!(value["dns"]["nameserver-policy"]["rule-set:D"], "8.8.8.8");
        assert_eq!(value["dns"]["nameserver-policy"]["geosite:cn"], "9.9.9.9");
        assert_eq!(
            value["dns"]["proxy-server-nameserver-policy"]["RULE-SET:A"][0],
            "127.0.0.1"
        );
        assert_eq!(value["sniffer"]["force-domain"][0], "rule-set:A,b:c");
        assert_eq!(value["sniffer"]["skip-domain"][0], "rule-set:A:suffix");
        assert_eq!(value["sniffer"]["skip-src-address"][0], "rule-set:A");
        assert_eq!(value["sniffer"]["skip-dst-address"][0], "rule-set:b");
    }
    #[test]
    fn upstream_fake_ip_forms_round_trip_without_rewriting_values_or_other_fields() {
        let mut value:Value=serde_yaml::from_str("dns:\n  fake-ip-filter-mode: rule\n  fake-ip-filter: ['RULE-SET,a,fake-ip','AND,((RULE-SET,b),(NETWORK,UDP)),real-ip','rule-set:c','+.example.com']\n  nameserver-policy: {'rule-set:a': 'https://example.invalid/RULE-SET,a'}\n  custom-field: ['rule-set:a']\n").unwrap();
        let original = value.clone();
        rename_rule_sets(&mut value, &names(&[("a", "A"), ("b", "B"), ("c", "C")]));
        assert_eq!(value["dns"]["fake-ip-filter"][0], "RULE-SET,A,fake-ip");
        assert_eq!(
            value["dns"]["fake-ip-filter"][1],
            "AND,((RULE-SET,B),(NETWORK,UDP)),real-ip"
        );
        assert_eq!(value["dns"]["fake-ip-filter"][2], "rule-set:C");
        assert_eq!(
            value["dns"]["nameserver-policy"]["rule-set:A"],
            "https://example.invalid/RULE-SET,a"
        );
        assert_eq!(
            value["dns"]["custom-field"],
            original["dns"]["custom-field"]
        );
        rename_rule_sets(&mut value, &names(&[("A", "a"), ("B", "b"), ("C", "c")]));
        assert_eq!(value, original);
    }
    #[test]
    fn swaps_and_replacement_metacharacters_are_literal_and_single_pass() {
        let mut value:Value=serde_yaml::from_str("rules: ['OR,((RULE-SET,a),(RULE-SET,b)),DIRECT']\ndns: {nameserver-policy: {'rule-set:a': one,'rule-set:b': two}}\n").unwrap();
        rename_rule_sets(&mut value, &names(&[("a", "b"), ("b", "a")]));
        assert_eq!(value["rules"][0], "OR,((RULE-SET,b),(RULE-SET,a)),DIRECT");
        assert_eq!(value["dns"]["nameserver-policy"]["rule-set:b"], "one");
        assert_eq!(value["dns"]["nameserver-policy"]["rule-set:a"], "two");
        rename_rule_sets(&mut value, &names(&[("a", r"$literal\name")]));
        assert_eq!(
            value["rules"][0],
            r"OR,((RULE-SET,b),(RULE-SET,$literal\name)),DIRECT"
        );
        let before = value.clone();
        assert!(!rename_rule_sets(&mut value, &names(&[("absent", "new")])));
        assert_eq!(value, before);
    }
}
