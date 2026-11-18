//! models/references.dart: rule-provider references in rules and overrides.
//! This is deliberately schema-specific, not a recursive string replacement.
use regex::{Captures, Regex};
use serde_yaml::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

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
fn entry_names(text: &str, policy_key: bool) -> Option<&str> {
    const PREFIX: &str = "rule-set:";
    if !text
        .get(..PREFIX.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(PREFIX))
    {
        return None;
    }
    let start = PREFIX.len();
    let end = if policy_key && !text[start..].contains(',') {
        text.len()
    } else {
        text[start..]
            .find(':')
            .map_or(text.len(), |index| start + index)
    };
    Some(&text[start..end])
}
fn entry(text: &str, names: &HashMap<String, String>, policy_key: bool) -> String {
    let Some(part) = entry_names(text, policy_key) else {
        return text.into();
    };
    let start = "rule-set:".len();
    let end = start + part.len();
    let renamed = part
        .split(',')
        .map(|name| names.get(name).map(String::as_str).unwrap_or(name))
        .collect::<Vec<_>>()
        .join(",");
    format!("{}{renamed}{}", &text[..start], &text[end..])
}

fn collect_rule(text: &str, result: &mut HashSet<String>) {
    match text
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase()
        .as_str()
    {
        "RULE-SET" => {
            if let Some(capture) = leading().captures(text) {
                result.insert(capture[2].into());
            }
        }
        "AND" | "OR" | "NOT" | "SUB-RULE" => {
            for capture in nested().captures_iter(text) {
                result.insert(capture[2].into());
            }
        }
        _ => (),
    }
}
fn collect_entry(text: &str, policy: bool, result: &mut HashSet<String>) {
    if let Some(names) = entry_names(text, policy) {
        result.extend(names.split(',').map(str::to_owned));
    }
}
/// RuleReferences.ruleSets and ProfileOverrides.ruleSets; values are not references.
pub fn rule_sets(config: &Value) -> HashSet<String> {
    let mut result = HashSet::new();
    for rule in config["rules"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        collect_rule(rule, &mut result);
    }
    let dns = &config["dns"];
    for key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
        for name in dns[key]
            .as_mapping()
            .into_iter()
            .flat_map(|m| m.keys())
            .filter_map(Value::as_str)
        {
            collect_entry(name, true, &mut result);
        }
    }
    for filter in dns["fake-ip-filter"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if dns["fake-ip-filter-mode"].as_str() == Some("rule") {
            collect_rule(filter, &mut result);
        } else {
            collect_entry(filter, false, &mut result);
        }
    }
    for key in [
        "force-domain",
        "skip-domain",
        "skip-src-address",
        "skip-dst-address",
    ] {
        for entry in config["sniffer"][key]
            .as_sequence()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            collect_entry(entry, false, &mut result);
        }
    }
    result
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
    fn provider_reads_use_nested_rules_policy_keys_and_all_sniffer_sites() {
        let value: Value = serde_yaml::from_str("rules: ['RULE-SET,a,DIRECT','SUB-RULE,(AND,((RULE-SET,b),(NETWORK,TCP))),child','DOMAIN-REGEX,(RULE-SET,ignored),DIRECT']\ndns:\n  nameserver-policy: {'rule-set:c,d:suffix': 'rule-set:ignored', 'rule-set:e:f': '1'}\n  proxy-server-nameserver-policy: {'RULE-SET:g': '1'}\n  fake-ip-filter: ['rule-set:h:suffix','RULE-SET,ignored,fake-ip']\nsniffer:\n  force-domain: ['rule-set:i']\n  skip-domain: ['RULE-SET:j']\n  skip-src-address: ['rule-set:k']\n  skip-dst-address: ['rule-set:l']\n").unwrap();
        let expected: HashSet<String> = ["a", "b", "c", "d", "e:f", "g", "h", "i", "j", "k", "l"]
            .map(str::to_owned)
            .into();
        assert_eq!(rule_sets(&value), expected);
    }
    #[test]
    fn fake_ip_rule_mode_reads_rules_instead_of_matcher_prefixes() {
        let mut value: Value = serde_yaml::from_str("dns:\n  fake-ip-filter-mode: rule\n  fake-ip-filter: ['RULE-SET,a,fake-ip','AND,((RULE-SET,b),(NETWORK,UDP)),real-ip','rule-set:ignored']\n").unwrap();
        assert_eq!(rule_sets(&value), ["a".to_owned(), "b".to_owned()].into());
        value["dns"]["fake-ip-filter-mode"] = "blacklist".into();
        assert_eq!(rule_sets(&value), ["ignored".to_owned()].into());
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
