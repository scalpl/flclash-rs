//! A connection's detail (tracker_info_detail.dart, tracker_timeline.dart,
//! tracker_detail_parts.dart): the timeline from its address to now, the
//! path from its app through the rule to the node, its traffic and its
//! addresses. The open core times no steps, so the timeline carries none.
use crate::connection_filter::rule_text;
use crate::connection_log::{Context, Tracker};
use crate::connections_ui::{endpoint, failure_label, lifetime_text};
use crate::{ConnInfoRow, ConnLabel, ConnRail};
use chrono::{DateTime, Local, Utc};
use slint::{ModelRc, VecModel};

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn meta<'a>(t: &'a Tracker, key: &str) -> &'a str {
    t.metadata[key].as_str().unwrap_or("")
}

fn port(t: &Tracker, key: &str) -> String {
    let v = &t.metadata[key];
    v.as_str().map(str::to_owned).unwrap_or_else(|| v.as_u64().map(|p| p.to_string()).unwrap_or_default())
}

/// trackerRuleLine: type and payload as a profile writes them.
pub fn rule_line(t: &Tracker) -> String {
    if t.rule.is_empty() {
        rule_text(t)
    } else if t.rule_payload.is_empty() {
        t.rule.clone()
    } else {
        format!("{},{}", t.rule, t.rule_payload)
    }
}

/// _dnsModeLabel.
fn dns_mode_label(mode: &str) -> Option<&'static str> {
    match mode {
        "fake-ip" | "fakeip" | "fakeIp" => Some("fake-ip 映射"),
        "redir-host" | "mapping" => Some("redir-host"),
        "hosts" => Some("来自 hosts"),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rail {
    pub kind: String,
    pub title: String,
    pub notes: Vec<(String, bool)>,
    pub trailing: String,
    /// "step", "end" or "error".
    pub mark: &'static str,
}

fn notes(parts: &[Option<String>]) -> Vec<(String, bool)> {
    parts.iter().flatten().filter(|p| !p.is_empty()).map(|p| (p.clone(), false)).collect()
}

/// trackerTimelineEvents.
pub fn timeline(t: &Tracker, context: &Context, now: DateTime<Utc>) -> Vec<Rail> {
    let dns_mode = dns_mode_label(meta(t, "dnsMode")).map(String::from);
    let bytes = crate::api::bytes;
    let traffic = [Some(format!("下载 {}", bytes(t.download))), Some(format!("上传 {}", bytes(t.upload)))];
    let mut queries: Vec<_> = t.dns_queries.iter().filter_map(|id| context.dns.get(id)).collect();
    queries.sort_by(|a, b| b.id.cmp(&a.id));
    let mut events = Vec::new();
    for q in &queries {
        events.push(Rail {
            kind: "DNS".into(),
            title: format!("{} → {}", q.kind, q.summary),
            notes: notes(&[dns_mode.clone(), q.cached.then(|| "缓存".to_string()), Some(format!("{} ms", q.delay))]),
            trailing: String::new(),
            mark: if q.failed { "error" } else { "step" },
        });
    }
    let host = meta(t, "host");
    if queries.is_empty() && !host.is_empty() && dns_mode.is_some() {
        events.push(Rail { kind: "DNS".into(), title: host.into(), notes: notes(&[dns_mode.clone()]), trailing: String::new(), mark: "step" });
    }
    events.push(Rail {
        kind: "规则".into(),
        title: rule_line(t),
        notes: notes(&[
            t.rule_index.filter(|_| context.standing.contains(&t.id)).map(|i| format!("第 {} 条", i + 1)),
            t.chains.last().map(|c| format!("→ {c}")),
        ]),
        trailing: String::new(),
        mark: "step",
    });
    if t.chains.len() > 1 {
        let picked = context.hops.get(&t.chains[1]).filter(|h| h.group).map(|h| h.kind.clone());
        let delay = context.hops.get(&t.chains[0]).and_then(|h| h.delay).map(|d| format!("延迟 {d} ms"));
        events.push(Rail { kind: "节点".into(), title: t.chains[0].clone(), notes: notes(&[picked, delay]), trailing: String::new(), mark: "step" });
    }
    let address = if meta(t, "destinationIP").is_empty() { host } else { meta(t, "destinationIP") };
    let target = endpoint(address, &port(t, "destinationPort"));
    events.push(Rail {
        kind: "连接".into(),
        title: format!("{} {target}", meta(t, "network").to_uppercase()),
        notes: match &t.failure {
            Some(f) => {
                let mut n = vec![(failure_label(f.kind).to_string(), true)];
                n.extend(notes(&[Some(f.message.clone())]));
                n
            }
            None => Vec::new(),
        },
        trailing: String::new(),
        mark: if t.failure.is_some() { "error" } else { "step" },
    });
    let lifetime = lifetime_text(t, now);
    events.push(if t.is_active() {
        Rail { kind: "状态".into(), title: format!("活动 {lifetime}"), notes: notes(&traffic), trailing: "现在".into(), mark: "end" }
    } else {
        Rail {
            kind: "状态".into(),
            title: format!("已关闭 {lifetime}"),
            notes: notes(&traffic),
            trailing: String::new(),
            mark: if t.failure.is_some() { "error" } else { "end" },
        }
    });
    events
}

/// TrackerPathSection: the app, the rule, then the chain from the group the
/// rule chose to the node it left by.
pub fn path(t: &Tracker, context: &Context) -> Vec<Rail> {
    let mut rows = Vec::new();
    let process = meta(t, "process");
    let uid = t.metadata["uid"].as_i64().unwrap_or(0);
    if !process.is_empty() || uid != 0 {
        rows.push(Rail {
            kind: "进程".into(),
            title: if process.is_empty() { uid.to_string() } else { process.into() },
            notes: if uid != 0 { vec![(format!("UID {uid}"), false)] } else { Vec::new() },
            trailing: String::new(),
            mark: "step",
        });
    }
    let hops: Vec<&String> = t.chains.iter().rev().collect();
    rows.push(Rail { kind: "规则".into(), title: rule_line(t), notes: Vec::new(), trailing: String::new(), mark: if hops.is_empty() { "end" } else { "step" } });
    for (step, name) in hops.iter().enumerate() {
        let hop = context.hops.get(*name).cloned().unwrap_or_default();
        let last = step == hops.len() - 1;
        rows.push(Rail {
            kind: if hop.group { "策略组" } else { "节点" }.into(),
            title: (*name).clone(),
            notes: if hop.kind.is_empty() { Vec::new() } else { vec![(hop.kind.clone(), false)] },
            trailing: hop.delay.map(|d| format!("{d} ms")).unwrap_or_default(),
            mark: if last { "end" } else { "step" },
        });
    }
    rows
}

/// _buildAddress.
pub fn addresses(t: &Tracker) -> Vec<(String, String)> {
    let full = |at: DateTime<Utc>| at.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string();
    let geo: Vec<String> =
        t.metadata["destinationGeoIP"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
    [
        ("来源", endpoint(meta(t, "sourceIP"), &port(t, "sourcePort"))),
        ("目标地址", endpoint(meta(t, "destinationIP"), &port(t, "destinationPort"))),
        ("远程目标", meta(t, "remoteDestination").into()),
        ("主机", meta(t, "host").into()),
        ("目标地理定位", geo.join(" ")),
        ("目标IP ASN", meta(t, "destinationIPASN").into()),
        ("网络类型", meta(t, "network").into()),
        ("DNS模式", meta(t, "dnsMode").into()),
        ("特殊代理", meta(t, "specialProxy").into()),
        ("特殊规则", meta(t, "specialRules").into()),
        ("创建时间", full(t.start)),
        ("关闭时间", t.closed_at.map(full).unwrap_or_default()),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

pub fn rail_rows(rails: Vec<Rail>) -> ModelRc<ConnRail> {
    let n = rails.len();
    model(
        rails
            .into_iter()
            .enumerate()
            .map(|(i, r)| ConnRail {
                kind: r.kind.into(),
                title: r.title.into(),
                labels: model(r.notes.into_iter().map(|(text, error)| ConnLabel { text: text.into(), error }).collect()),
                trailing: r.trailing.into(),
                mark: r.mark.into(),
                first: i == 0,
                last: i + 1 == n,
            })
            .collect(),
    )
}

pub fn info_rows(rows: Vec<(String, String)>) -> ModelRc<ConnInfoRow> {
    model(rows.into_iter().map(|(title, value)| ConnInfoRow { title: title.into(), value: value.into() }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection_log::{DnsLink, Hop};
    use serde_json::json;

    fn sample(failed: bool) -> Tracker {
        let mut data = json!({
            "id": "1", "start": "2027-01-15T08:00:00Z", "upload": 1024, "download": 2048,
            "metadata": {"host": "api.example.com", "process": "Code.exe", "network": "tcp", "dnsMode": "fake-ip",
                         "destinationIP": "198.18.0.7", "destinationPort": "443", "sourceIP": "192.168.1.2", "sourcePort": "5000"},
            "chains": ["香港 01", "Proxy"], "rule": "DOMAIN-SUFFIX", "rulePayload": "example.com", "ruleIndex": 4, "dnsQueries": [7],
        });
        if failed {
            data["closedAt"] = json!("2027-01-15T08:00:03Z");
            data["failure"] = json!({"kind": "refused", "message": "connection refused"});
        }
        Tracker::from_json(&data).unwrap()
    }

    fn context() -> Context {
        let mut c = Context::default();
        c.standing.insert("1".into());
        c.dns.insert(7, DnsLink { id: 7, kind: "A".into(), summary: "198.18.0.7".into(), cached: true, delay: 12, failed: false });
        c.hops.insert("Proxy".into(), Hop { group: true, kind: "Selector".into(), delay: None });
        c.hops.insert("香港 01".into(), Hop { group: false, kind: "Trojan".into(), delay: Some(88) });
        c
    }

    #[test]
    fn the_timeline_follows_tracker_timeline_events() {
        let now = DateTime::parse_from_rfc3339("2027-01-15T08:01:05Z").unwrap().with_timezone(&Utc);
        let events = timeline(&sample(false), &context(), now);
        let titles: Vec<_> = events.iter().map(|e| (e.kind.as_str(), e.title.as_str())).collect();
        assert_eq!(
            titles,
            [("DNS", "A → 198.18.0.7"), ("规则", "DOMAIN-SUFFIX,example.com"), ("节点", "香港 01"), ("连接", "TCP 198.18.0.7:443"), ("状态", "活动 1:05")]
        );
        assert_eq!(events[0].notes, [("fake-ip 映射".to_string(), false), ("缓存".into(), false), ("12 ms".into(), false)]);
        assert_eq!(events[1].notes, [("第 5 条".to_string(), false), ("→ Proxy".into(), false)]);
        assert_eq!(events[2].notes, [("Selector".to_string(), false), ("延迟 88 ms".into(), false)]);
        assert_eq!((events[4].mark, events[4].trailing.as_str()), ("end", "现在"));
        // A rule the reload moved shows no index.
        let moved = timeline(&sample(false), &Context { standing: Default::default(), ..context() }, now);
        assert_eq!(moved[1].notes, [("→ Proxy".to_string(), false)]);
        let failed = timeline(&sample(true), &Context::default(), now);
        // Without the query the log no longer holds, the host stands for it.
        assert_eq!(failed[0].title, "api.example.com");
        let connection = failed.iter().find(|e| e.kind == "连接").unwrap();
        assert_eq!((connection.mark, connection.notes[0].clone()), ("error", ("连接被拒绝".to_string(), true)));
        assert_eq!(failed.last().unwrap().title, "已关闭 3 s");
    }

    #[test]
    fn the_path_runs_from_the_app_to_the_node() {
        let rows = path(&sample(false), &context());
        let shown: Vec<_> = rows.iter().map(|r| (r.kind.as_str(), r.title.as_str(), r.mark)).collect();
        assert_eq!(
            shown,
            [("进程", "Code.exe", "step"), ("规则", "DOMAIN-SUFFIX,example.com", "step"), ("策略组", "Proxy", "step"), ("节点", "香港 01", "end")]
        );
        assert_eq!(rows[3].trailing, "88 ms");
        let address = addresses(&sample(true));
        assert!(address.iter().any(|(k, v)| k == "来源" && v == "192.168.1.2:5000"));
        assert!(address.iter().any(|(k, _)| k == "关闭时间"));
    }
}
