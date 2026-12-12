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

/// custom_proxies.dart _handleQuickEdit over the whole list, and the question
/// before it removes a proxy.
#[test]
#[ignore = "owned event core; the list's share-link quick edit"]
fn the_list_quick_edit_keeps_edits_and_asks_before_removing() {
    let h = Harness::new();
    h.open("2");
    h.section("proxies");
    let text = "trojan://fixture@a.invalid:443#A\ntrojan://fixture@b.invalid:443#B";
    let quick = |text: &str, confirmed: &str| {
        let token = h.section("proxies").configuration_custom_token;
        h.command("custom-proxies-quick", &[text, &token, confirmed]);
    };
    let count = |s: &Snapshot| s.settings.config_resources.local_proxies.len();
    quick(text, "");
    let s = h.wait(|s| count(s) == 2 || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    h.command("custom-proxies-links", &[]);
    let s = reply(&h, s.proxy_core_revision);
    assert_eq!(&s.proxy_core_reply[..2], &["list", "links"]);
    let links = s.proxy_core_reply[2].clone();
    assert_eq!(links.lines().count(), 2, "{links}");
    let only_a = links.lines().next().unwrap().to_string();
    quick(&only_a, "");
    let s = reply(&h, s.proxy_core_revision);
    assert_eq!(&s.proxy_core_reply[..2], &["list", "replaced"]);
    assert!(s.proxy_core_reply[2].starts_with("以下代理将被删除：B。"), "{}", s.proxy_core_reply[2]);
    assert_eq!(count(&s), 2, "nothing changes before the answer");
    quick(&only_a, "confirmed");
    let s = h.wait(|s| count(s) == 1 || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(s.settings.config_resources.local_proxies[0]["name"], "A");
    quick(&format!("{only_a}\nnot a link"), "");
    let s = h.wait(|s| !s.error_message.is_empty());
    assert_eq!(s.error_message, "第 2 行：无法从链接中读取代理");
}

/// advanced.dart customItems: the shared proxies open without a profile, and
/// a custom profile comes back to the section it was left at.
#[test]
#[ignore = "owned event core; shared proxies edited outside any profile"]
fn shared_proxies_are_edited_without_a_profile() {
    let h = Harness::new();
    h.open("2");
    h.section("rules");
    let s = h.open("");
    assert_eq!(s.configuration_custom_section, "proxies");
    assert!(s.configuration_custom_rows.is_empty() && !s.configuration_custom_token.is_empty());
    let node = |name: &str| format!("{{name: {name}, type: trojan, server: a.invalid, port: 443, password: fixture}}");
    h.command("custom-save", &["", &node("Shared"), &s.configuration_custom_token]);
    let s = h.wait(|s| s.configuration_custom_rows.len() == 1 || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    let row = s.configuration_custom_rows[0].clone();
    h.command("custom-save", &[&row.key, &node("Renamed"), &row.token]);
    let s = h.wait(|s| s.configuration_custom_rows.iter().any(|r| r.name == "Renamed") || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(s.settings.config_resources.local_proxies.len(), 1);
    let row = s.configuration_custom_rows[0].clone();
    h.command("custom-delete-preview", &[&row.key, &row.token, "t"]);
    let s = h.wait(|s| s.configuration_delete_revision > 0 || !s.error_message.is_empty());
    assert_eq!(&s.configuration_delete[..2], &["", "proxies"]);
    h.command("custom-delete", &[&row.key, &row.token]);
    let s = h.wait(|s| s.configuration_custom_rows.is_empty() || !s.error_message.is_empty());
    assert!(s.error_message.is_empty() && s.settings.config_resources.local_proxies.is_empty());
    h.fail("custom-section", &["rules"]);
    assert_eq!(h.open("2").configuration_custom_section, "rules");
}

/// profiles.dart addProfilesFromLinks: share links make one profile, and a
/// link that fails leaves the others.
#[test]
#[ignore = "owned event core; batch import from a loopback server"]
fn a_batch_of_links_imports_what_it_can_and_names_the_rest() {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    std::thread::spawn(move || {
        for socket in server.incoming() {
            let mut socket = socket.unwrap();
            let mut request = [0; 2048];
            let read = socket.read(&mut request).unwrap_or(0);
            let body = "proxies: [{name: n, type: direct}]\n";
            let answer = if request[..read].starts_with(b"GET /good") {
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
            };
            let _ = socket.write_all(answer.as_bytes());
        }
    });
    let h = Harness::new();
    h.tx
        .send(Command::ImportLinks(format!(
            "http://{address}/gone?token=secret\ntrojan://fixture@a.invalid:443#A\nhttp://{address}/good\ntrojan://fixture@b.invalid:443#B"
        )))
        .unwrap();
    let s = h.wait(|s| !s.error_message.is_empty());
    assert!(s.error_message.starts_with("1 项导入失败\n127.0.0.1: "), "{}", s.error_message);
    assert!(!s.error_message.contains("secret"));
    let profiles = h.fixture.0.profiles().unwrap();
    let new: Vec<_> = profiles.iter().filter(|p| !["1", "2", "3"].contains(&p.id.as_str())).collect();
    assert_eq!(new.len(), 2, "{:?}", new.iter().map(|p| &p.name).collect::<Vec<_>>());
    assert!(new[0].name.starts_with("A ") && new[0].name.contains('2'), "{}", new[0].name);
    assert!(new[0].source.is_empty() && !new[0].auto_update);
    assert!(new[1].source.ends_with("/good") && new[1].auto_update);
}
