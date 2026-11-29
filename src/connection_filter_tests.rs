use super::*;
use serde_json::json;

fn tracker(id: &str, host: &str, process: &str, chains: &[&str], network: &str, closed: bool, failed: bool) -> Tracker {
    let mut data = json!({
        "id": id,
        "start": "2027-01-15T08:00:00Z",
        "metadata": {"host": host, "process": process, "processPath": format!("C:\\Apps\\{process}"),
                     "network": network, "destinationIP": "203.0.113.7", "destinationPort": "443", "sourceIP": "192.168.1.2"},
        "chains": chains,
        "rule": "DOMAIN-SUFFIX",
        "rulePayload": "example.com",
    });
    if closed || failed {
        data["closedAt"] = json!("2027-01-15T08:00:05Z");
    }
    if failed {
        data["failure"] = json!({"kind": "timeout", "message": "i/o timeout"});
    }
    Tracker::from_json(&data).unwrap()
}

fn sample() -> Vec<Tracker> {
    vec![
        tracker("1", "github.com", "chrome.exe", &["香港 01", "Proxy"], "tcp", false, false),
        tracker("2", "api.github.com", "code.exe", &["DIRECT"], "tcp", true, false),
        tracker("3", "", "chrome.exe", &["日本 02", "Proxy"], "udp", true, true),
        tracker("4", "example.org", "my app.exe", &["DIRECT"], "tcp", false, false),
    ]
}

fn shown(filters: &Filters, trackers: &[Tracker]) -> Vec<String> {
    let matches = filters.matcher();
    trackers.iter().filter(|t| matches(t)).map(|t| t.id.clone()).collect()
}

#[test]
fn a_query_reads_its_conditions_out() {
    let (conditions, rest) = parse_query("tls host:github -app:=\"my app.exe\" exit:\"香港 01 rule: words");
    assert_eq!(rest, "tls");
    assert_eq!(
        conditions,
        [
            Condition { field: Field::Host, value: "github".into(), excludes: false, equals: false },
            Condition { field: Field::App, value: "my app.exe".into(), excludes: true, equals: true },
            Condition { field: Field::Exit, value: "香港 01 rule: words".into(), excludes: false, equals: false },
        ]
    );
    // An unclosed quote runs to the end.
    let (conditions, rest) = parse_query("exit:\"香港 01");
    assert_eq!((conditions[0].value.as_str(), rest.as_str()), ("香港 01", ""));
    // Unknown fields and empty values stay as words.
    let (conditions, rest) = parse_query("port:443 host: ip:=");
    assert!(conditions.is_empty());
    assert_eq!(rest, "port:443 host: ip:=");
    let condition = Condition { field: Field::App, value: "my app.exe".into(), excludes: true, equals: true };
    assert_eq!(condition.text(), "-app:=\"my app.exe\"");
    assert_eq!(parse_query(&condition.text()).0, [condition]);
}

#[test]
fn one_field_widens_and_different_fields_narrow() {
    let trackers = sample();
    let mut filters = Filters::default();
    assert_eq!(shown(&filters, &trackers), ["1", "2", "3", "4"]);
    filters.add_condition(Condition { field: Field::Host, value: "github".into(), excludes: false, equals: false });
    filters.add_condition(Condition { field: Field::Host, value: "example".into(), excludes: false, equals: false });
    assert_eq!(shown(&filters, &trackers), ["1", "2", "4"]);
    filters.add_condition(Condition { field: Field::App, value: "chrome".into(), excludes: false, equals: false });
    assert_eq!(shown(&filters, &trackers), ["1"]);
    // An excluding condition drops what it holds, whatever else holds.
    filters.clear_conditions();
    filters.query = "-exit:direct".into();
    assert_eq!(shown(&filters, &trackers), ["1", "3"]);
    // A host condition also reads the address when there is no host.
    filters.query = "host:203.0.113".into();
    assert_eq!(shown(&filters, &trackers), ["3"]);
    filters.query = "ip:192.168.1.2 net:udp".into();
    assert_eq!(shown(&filters, &trackers), ["3"]);
    filters.query = "rule:\"DOMAIN-SUFFIX(example.com)\" chrome".into();
    assert_eq!(shown(&filters, &trackers), ["1", "3"]);
}

#[test]
fn statuses_count_and_facets_pick() {
    let trackers = sample();
    assert_eq!(status_counts(trackers.iter()), [4, 2, 1]);
    let mut filters = Filters { status: Status::Active, ..Default::default() };
    assert!(!filters.narrows_past_status());
    assert_eq!(shown(&filters, &trackers), ["1", "4"]);
    filters.status = Status::Failed;
    assert_eq!(shown(&filters, &trackers), ["3"]);
    filters.status = Status::All;
    let apps = filters.facet_values(Facet::App, trackers.iter());
    assert_eq!(apps[0], ("chrome.exe".to_string(), 2));
    let exits = filters.facet_values(Facet::Exit, trackers.iter());
    assert_eq!(exits.iter().find(|(v, _)| v == "Proxy").unwrap().1, 2);
    filters.toggle_pick(Facet::Exit, "DIRECT");
    filters.toggle_pick(Facet::Exit, "香港 01");
    assert!(filters.narrows_past_status());
    assert_eq!(shown(&filters, &trackers), ["1", "2", "4"]);
    filters.toggle_pick(Facet::Exit, "DIRECT");
    assert_eq!(shown(&filters, &trackers), ["1"]);
    // only drops what widened the facet's field, keeping exclusions.
    filters.add_condition(Condition { field: Field::App, value: "code".into(), excludes: false, equals: false });
    filters.add_condition(Condition { field: Field::App, value: "my".into(), excludes: true, equals: false });
    filters.only(Facet::App, "chrome.exe");
    assert_eq!(filters.conditions.len(), 1);
    assert_eq!(Facet::Net.value_label("udp"), "UDP");
    assert_eq!(Status::Failed.empty_label(), "暂无失败的连接");
}

#[test]
fn rule_text_names_unruled_routes() {
    let mut t = tracker("x", "a.test", "a", &["GLOBAL"], "tcp", false, false);
    assert_eq!(rule_text(&t), "DOMAIN-SUFFIX(example.com)");
    t.rule.clear();
    assert_eq!(rule_text(&t), "全局模式");
    t.chains = vec!["DIRECT".into()];
    assert_eq!(rule_text(&t), "未经规则");
    let failed = &sample()[2];
    assert_eq!(repeat_key(failed).2, "203.0.113.7");
}
