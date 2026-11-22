//! Port of FlClash be847366 node-form helpers around the core:
//! `providers/state/custom.dart:withUnlinkedFields / importedCustomProxies`,
//! `views/profiles/custom/custom_proxies.dart:_handleQuickEdit /
//! _fillFromLink / _validate`, and `core/interface.dart:_issues`. The core
//! calls themselves (proxy.validate, shareLink.encode / decode) are the
//! caller's; this module only reads and shapes their results.
use anyhow::{bail, Result};
use serde_yaml::{Mapping, Value};
use std::collections::HashSet;

/// interface.dart `_issues`: the message the core gives the proxy at `index`.
pub fn issue_at(reply: &serde_json::Value, index: u64) -> Option<String> {
    reply.as_array()?.iter().find_map(|item| {
        (item["index"].as_u64() == Some(index))
            .then(|| item["message"].as_str().map(str::to_owned))
            .flatten()
    })
}

/// `withUnlinkedFields`: `next`, read from an edited link, plus what
/// `previous` holds that its own link (read back as `linked`) cannot carry.
pub fn with_unlinked_fields(next: Mapping, previous: &Mapping, linked: Option<&Mapping>) -> Mapping {
    let Some(linked) = linked else {
        return next;
    };
    if next.get("type") != previous.get("type") {
        return next;
    }
    with_unlinked(next, previous, linked)
}
fn with_unlinked(next: Mapping, previous: &Mapping, linked: &Mapping) -> Mapping {
    let mut result = next;
    for (key, value) in previous {
        let carried = linked.get(key);
        match carried {
            None => {
                if !result.contains_key(key) {
                    result.insert(key.clone(), value.clone());
                }
            }
            Some(Value::Mapping(carried)) => {
                if let (Value::Mapping(previous), Some(Value::Mapping(edited))) = (value, result.get(key)) {
                    let merged = with_unlinked(edited.clone(), previous, carried);
                    result.insert(key.clone(), Value::Mapping(merged));
                }
            }
            Some(_) => {}
        }
    }
    result
}

fn mappings(value: &serde_json::Value) -> Vec<Mapping> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| serde_yaml::to_value(item).ok()?.as_mapping().cloned())
        .collect()
}

/// `_handleQuickEdit` read + `_fillFromLink`: the definition the edited link
/// gives, keeping what the node's own link could not carry and taking a name
/// no other node or group holds (or the node's name when the link has none).
/// `reply` is shareLink.decode over `[text, own link]`.
pub fn decoded(
    reply: &serde_json::Value,
    previous: &Mapping,
    taken: &HashSet<String>,
) -> Result<Mapping> {
    let results = reply.as_array().map(Vec::as_slice).unwrap_or(&[]);
    let definitions = results.first().map(mappings).unwrap_or_default();
    if definitions.is_empty() {
        bail!("无法从链接中读取代理");
    }
    if definitions.len() > 1 {
        bail!("这里只能填写一条链接，多条请在列表的快速编辑中填写");
    }
    let linked = results.get(1).map(mappings).filter(|l| l.len() == 1);
    let mut definition = with_unlinked_fields(
        definitions.into_iter().next().unwrap(),
        previous,
        linked.as_ref().map(|l| &l[0]),
    );
    let current = previous.get("name").and_then(crate::proxy_schema::scalar_text).unwrap_or_default();
    let link_name = definition.get("name").and_then(crate::proxy_schema::scalar_text).unwrap_or_default();
    let name = if link_name.is_empty() && !current.is_empty() {
        current
    } else {
        // importedCustomProxies: freeProxyName(linkProxyName(...), taken).
        let mut taken: HashSet<String> = taken.clone();
        taken.extend(crate::configuration::RESERVED.iter().map(|s| s.to_string()));
        crate::custom_import::free_proxy_name(
            &crate::custom_import::link_proxy_name(&Value::Mapping(definition.clone())),
            &mut taken,
        )
    };
    definition.insert("name".into(), name.into());
    Ok(definition)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn m(text: &str) -> Mapping {
        serde_yaml::from_str(text).unwrap()
    }
    #[test]
    fn issues_read_the_core_reply_by_index() {
        let reply = json!([{"index": 0, "message": "missing type"}, {"index": 2, "message": "x"}]);
        assert_eq!(issue_at(&reply, 0).as_deref(), Some("missing type"));
        assert_eq!(issue_at(&reply, 1), None);
        assert_eq!(issue_at(&json!(null), 0), None);
    }
    #[test]
    fn unlinked_fields_survive_a_link_edit_of_the_same_type_only() {
        let previous = m("{type: vless, server: a, udp: true, ws-opts: {path: /a, headers: {X: y}}}");
        let linked = m("{type: vless, server: a, ws-opts: {path: /a}}");
        let next = m("{type: vless, server: b, ws-opts: {path: /b}}");
        let merged = with_unlinked_fields(next.clone(), &previous, Some(&linked));
        assert_eq!(Value::Mapping(merged), serde_yaml::from_str::<Value>("{type: vless, server: b, ws-opts: {path: /b, headers: {X: y}}, udp: true}").unwrap());
        let other = m("{type: trojan, server: b}");
        assert_eq!(with_unlinked_fields(other.clone(), &previous, Some(&linked)), other);
        assert_eq!(with_unlinked_fields(next.clone(), &previous, None), next);
    }
    #[test]
    fn decoding_names_and_refuses_like_the_quick_edit_dialog() {
        let previous = m("{name: Mine, type: trojan, server: a, password: p, udp: true}");
        let taken = HashSet::from(["Other".to_string()]);
        let reply = json!([[{"name": "", "type": "trojan", "server": "b", "password": "p"}], [{"name": "Mine", "type": "trojan", "server": "a", "password": "p"}]]);
        let d = decoded(&reply, &previous, &taken).unwrap();
        assert_eq!(d["name"], "Mine");
        assert_eq!(d["server"], "b");
        assert_eq!(d["udp"], true);
        let renamed = json!([[{"name": "Other", "type": "ss", "server": "c"}]]);
        assert_eq!(decoded(&renamed, &previous, &taken).unwrap()["name"], "Other-01");
        let reserved = json!([[{"name": "DIRECT", "type": "ss", "server": "c"}]]);
        assert_eq!(decoded(&reserved, &previous, &taken).unwrap()["name"], "DIRECT-01");
        assert_eq!(decoded(&json!([[]]), &previous, &taken).unwrap_err().to_string(), "无法从链接中读取代理");
        let two = json!([[{"name": "a", "type": "ss"}, {"name": "b", "type": "ss"}]]);
        assert!(decoded(&two, &previous, &taken).unwrap_err().to_string().starts_with("这里只能填写一条链接"));
    }
}
