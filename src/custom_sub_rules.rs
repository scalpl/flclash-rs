//! User-authorized extension (2026-11-19): custom profiles keep a `sub-rules`
//! section. Upstream FlClash be847366 custom profiles have none (custom import
//! drops SUB-RULE), so nothing here is a port. It only keeps the extension
//! consistent with the ported reference rules: proxy / group / rule-set
//! renames and deletion prompts read sub-rule lists the same way as `rules`,
//! and a SUB-RULE rule's last field names a `sub-rules` key.
use crate::configuration::Rule;
use anyhow::Result;
use serde_yaml::Value;
use std::collections::{HashMap, HashSet};

fn lists(y: &Value) -> impl Iterator<Item = &str> {
    y["sub-rules"]
        .as_mapping()
        .into_iter()
        .flat_map(|m| m.values())
        .flat_map(|list| list.as_sequence().into_iter().flatten())
        .filter_map(Value::as_str)
}
fn lists_mut(y: &mut Value) -> impl Iterator<Item = &mut Value> {
    y.get_mut("sub-rules")
        .and_then(Value::as_mapping_mut)
        .into_iter()
        .flat_map(|m| m.values_mut())
        .flat_map(|list| list.as_sequence_mut().into_iter().flatten())
}

/// Proxy / group targets inside sub-rule lists, as `rules` targets follow.
pub fn rename_targets(y: &mut Value, names: &HashMap<String, String>) -> Result<()> {
    for rule in lists_mut(y) {
        if let Some(raw) = rule.as_str() {
            let mut parsed = Rule::parse(raw)?;
            if parsed.action != "SUB-RULE" {
                if let Some(new) = names.get(&parsed.target) {
                    parsed.target = new.clone();
                    *rule = parsed.raw().into();
                }
            }
        }
    }
    Ok(())
}
pub fn rename_rule_sets(y: &mut Value, names: &HashMap<String, String>) -> bool {
    let mut changed = false;
    for rule in lists_mut(y) {
        changed |= crate::config_references::update(rule, |text| {
            crate::config_references::renamed_rule(text, names)
        });
    }
    changed
}
pub fn rule_sets(y: &Value) -> HashSet<String> {
    let mut result = HashSet::new();
    for rule in lists(y) {
        crate::config_references::collect_rule(rule, &mut result);
    }
    result
}
/// A renamed sub-rule key is followed by every SUB-RULE naming it.
pub fn rename_sub_rule(y: &mut Value, old: &str, new: &str) -> Result<()> {
    for rule in y
        .get_mut("rules")
        .and_then(Value::as_sequence_mut)
        .into_iter()
        .flatten()
    {
        rename_one(rule, old, new)?;
    }
    for rule in lists_mut(y) {
        rename_one(rule, old, new)?;
    }
    Ok(())
}
fn rename_one(rule: &mut Value, old: &str, new: &str) -> Result<()> {
    if let Some(raw) = rule.as_str() {
        let mut parsed = Rule::parse(raw)?;
        if parsed.action == "SUB-RULE" && parsed.target == old {
            parsed.target = new.into();
            *rule = parsed.raw().into();
        }
    }
    Ok(())
}
pub fn targets(y: &Value, name: &str) -> Result<bool> {
    for raw in lists(y) {
        let rule = Rule::parse(raw)?;
        if rule.action != "SUB-RULE" && rule.target == name {
            return Ok(true);
        }
    }
    Ok(false)
}
pub fn sub_rule_in_use(y: &Value, name: &str) -> Result<bool> {
    let top = y["rules"].as_sequence().into_iter().flatten().filter_map(Value::as_str);
    for raw in top.chain(lists(y)) {
        let rule = Rule::parse(raw)?;
        if rule.action == "SUB-RULE" && rule.target == name {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn yaml() -> Value {
        serde_yaml::from_str(
            "rules: ['SUB-RULE,(NETWORK,TCP),child', 'MATCH,G']\nsub-rules:\n  child: ['DOMAIN,a.invalid,Node', 'RULE-SET,set,G', 'SUB-RULE,(NETWORK,UDP),inner', 'MATCH,Node']\n  inner: ['OR,((RULE-SET,set),(NETWORK,UDP)),DIRECT']\n",
        )
        .unwrap()
    }
    #[test]
    fn targets_and_rule_sets_inside_sub_rules_follow_renames() {
        let mut y = yaml();
        rename_targets(&mut y, &HashMap::from([("Node".into(), "N2".into())])).unwrap();
        assert_eq!(y["sub-rules"]["child"][0], "DOMAIN,a.invalid,N2");
        assert_eq!(y["sub-rules"]["child"][3], "MATCH,N2");
        assert!(rename_rule_sets(&mut y, &HashMap::from([("set".into(), "S".into())])));
        assert_eq!(y["sub-rules"]["child"][1], "RULE-SET,S,G");
        assert_eq!(y["sub-rules"]["inner"][0], "OR,((RULE-SET,S),(NETWORK,UDP)),DIRECT");
        assert_eq!(rule_sets(&y), HashSet::from(["S".to_owned()]));
    }
    #[test]
    fn sub_rule_keys_are_followed_and_detected_but_not_confused_with_targets() {
        let mut y = yaml();
        assert!(sub_rule_in_use(&y, "child").unwrap());
        assert!(sub_rule_in_use(&y, "inner").unwrap());
        assert!(!targets(&y, "child").unwrap());
        assert!(targets(&y, "G").unwrap());
        assert!(!targets(&y, "inner").unwrap());
        rename_sub_rule(&mut y, "inner", "deep").unwrap();
        rename_sub_rule(&mut y, "child", "kid").unwrap();
        assert_eq!(y["rules"][0], "SUB-RULE,(NETWORK,TCP),kid");
        assert_eq!(y["rules"][1], "MATCH,G");
        assert_eq!(y["sub-rules"]["child"][2], "SUB-RULE,(NETWORK,UDP),deep");
        assert!(!sub_rule_in_use(&y, "inner").unwrap());
    }
}
