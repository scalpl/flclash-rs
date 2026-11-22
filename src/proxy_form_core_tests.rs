//! custom_proxies.dart _validate / _handleQuickEdit through the worker and
//! the owned event core: replies carry their ticket, a link without a name
//! keeps the node's, and a link naming a group takes a free name.
use super::*;

fn reply(h: &Harness, after: u64) -> Snapshot {
    h.wait(|s| s.proxy_core_revision > after || !s.error_message.is_empty())
}

#[test]
#[ignore = "owned event core; node form validation and share-link quick edit"]
fn node_form_core_calls_validate_encode_and_decode_with_tickets() {
    let h = Harness::new();
    h.open("2");
    let first = h.section("proxies");
    let start = first.proxy_core_revision;
    h.command("proxy-validate", &["t1", "{name: bad, server: example.invalid, port: 443}"]);
    let s = reply(&h, start);
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(&s.proxy_core_reply[..2], &["t1", "validate"]);
    assert!(!s.proxy_core_reply[2].is_empty(), "a proxy without a type is refused");
    let node = "{name: Mine, type: trojan, server: a.invalid, port: 443, password: fixture, udp: true}";
    h.command("proxy-validate", &["t2", node]);
    let s = reply(&h, s.proxy_core_revision);
    assert_eq!(s.proxy_core_reply, ["t2", "validate", "", ""]);
    h.command("share-link-encode", &["l1", node]);
    let s = reply(&h, s.proxy_core_revision);
    assert_eq!(&s.proxy_core_reply[..2], &["l1", "encode"]);
    let link = s.proxy_core_reply[2].clone();
    assert!(link.starts_with("trojan://") && !link.contains("udp"), "{link}");
    // Same type: what the link cannot carry (udp) stays; no name keeps Mine.
    let edited = link.replace("a.invalid", "b.invalid");
    let edited = edited.split('#').next().unwrap().to_string();
    h.command("share-link-decode", &["l2", &edited, node, "Mine"]);
    let s = reply(&h, s.proxy_core_revision);
    assert_eq!(&s.proxy_core_reply[..2], &["l2", "decode"]);
    assert!(s.proxy_core_reply[3].is_empty(), "{}", s.proxy_core_reply[3]);
    let decoded: serde_yaml::Value = serde_yaml::from_str(&s.proxy_core_reply[2]).unwrap();
    assert_eq!(decoded["server"], "b.invalid");
    assert_eq!(decoded["udp"], true);
    assert_eq!(decoded["name"], "Mine");
    // A link named after this profile's group "C" takes a free name.
    let named = format!("{edited}#C");
    h.command("share-link-decode", &["l3", &named, node, "Mine"]);
    let s = reply(&h, s.proxy_core_revision);
    let decoded: serde_yaml::Value = serde_yaml::from_str(&s.proxy_core_reply[2]).unwrap();
    assert_eq!(decoded["name"], "C-01");
    h.command("share-link-decode", &["l4", "not a link", node, "Mine"]);
    let s = reply(&h, s.proxy_core_revision);
    assert_eq!(s.proxy_core_reply[3], "无法从链接中读取代理");
    assert!(s.error_message.is_empty());
}
