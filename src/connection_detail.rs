//! A connection's detail (tracker_info_detail.dart, tracker_timeline.dart,
//! tracker_detail_parts.dart): the timeline from its address to now, the
//! path from its app through the rule to the node, its traffic and its
//! addresses. The steps Concord timed carry their time; the Go cores time
//! none, so their timeline carries no times.
use crate::connection_filter::rule_text;
use crate::connection_log::{Context, EndReason, Tracker};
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
    /// "requests" opens the HTTP requests tab.
    pub action: &'static str,
}

fn notes(parts: &[Option<String>]) -> Vec<(String, bool)> {
    parts.iter().flatten().filter(|p| !p.is_empty()).map(|p| (p.clone(), false)).collect()
}

/// _milliseconds: the span between two step offsets.
fn milliseconds(from: u32, to: u32) -> String {
    format!("{} ms", ((f64::from(to) - f64::from(from)) / 1000.0).round())
}

/// _timeLabels: each second in full, and only the milliseconds in one
/// already given; a step without a time is blank, the open one "now".
fn time_labels(events: &mut [Rail], times: &[(Option<DateTime<Utc>>, bool)]) {
    let mut shown: Option<i64> = None;
    for (event, (at, now)) in events.iter_mut().zip(times) {
        let Some(at) = at.map(|t| t.with_timezone(&Local)) else {
            event.trailing = if *now { "现在".into() } else { String::new() };
            continue;
        };
        let second = at.timestamp_millis().div_euclid(1000);
        event.trailing = if shown == Some(second) {
            format!(".{:03}", at.timestamp_subsec_millis())
        } else {
            at.format("%H:%M:%S").to_string()
        };
        shown = Some(second);
    }
}

/// trackerTimelineEvents.
pub fn timeline(t: &Tracker, context: &Context, now: DateTime<Utc>) -> Vec<Rail> {
    let timing = t.timing.as_ref();
    let at = |offset: Option<u32>| timing.and_then(|timing| timing.at(offset));
    // When each event happened, and whether it is the open one's "now".
    let mut times: Vec<(Option<DateTime<Utc>>, bool)> = Vec::new();
    let dns_time = timing.and_then(|t| Some(milliseconds(t.dns_start?, t.dns_end?)));
    let dial_time = timing.and_then(|t| Some(crate::i18n::tf("握手 {}", &[&milliseconds(t.dial_start?, t.dial_end?)])));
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
            action: "",
        });
        times.push((at(timing.and_then(|t| t.dns_start)), false));
    }
    let host = meta(t, "host");
    if queries.is_empty() && !host.is_empty() && (dns_mode.is_some() || dns_time.is_some()) {
        events.push(Rail { kind: "DNS".into(), title: host.into(), notes: notes(&[dns_mode.clone(), dns_time]), trailing: String::new(), mark: "step", action: "" });
        times.push((at(timing.and_then(|t| t.dns_start)), false));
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
        action: "",
    });
    times.push((at(timing.and_then(|t| t.routed)), false));
    if t.chains.len() > 1 {
        let picked = context.hops.get(&t.chains[1]).filter(|h| h.group).map(|h| h.kind.clone());
        let delay = context.hops.get(&t.chains[0]).and_then(|h| h.delay).map(|d| format!("延迟 {d} ms"));
        events.push(Rail { kind: "节点".into(), title: t.chains[0].clone(), notes: notes(&[picked, delay]), trailing: String::new(), mark: "step", action: "" });
        times.push((at(timing.and_then(|t| t.dial_start)), false));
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
            None => notes(&[dial_time]),
        },
        trailing: String::new(),
        mark: if t.failure.is_some() { "error" } else { "step" },
        action: "",
    });
    times.push((at(timing.and_then(|t| t.dial_end.or(t.connected))), false));
    // The decryption and the requests on it: upstream's core marks the
    // connection itself; here the MITM proxy's own connection to mihomo is
    // the one marked (`proxy::Link`).
    if t.metadata["mitm"].as_bool() == Some(true) {
        events.push(Rail {
            kind: "解密".into(),
            title: crate::i18n::t("已解密").into_owned(),
            notes: Vec::new(),
            trailing: String::new(),
            mark: "step",
            action: "",
        });
        times.push((at(timing.and_then(|t| t.decrypted)), false));
    }
    if t.metadata["mitmRefused"].as_bool() == Some(true) {
        events.push(Rail {
            kind: "解密".into(),
            title: crate::i18n::t("客户端拒绝了证书").into_owned(),
            notes: Vec::new(),
            trailing: String::new(),
            mark: "error",
            action: "",
        });
        times.push((None, false));
    }
    let exchanges = context.mitm.get(&t.id).filter(|l| l.capturing).map(|l| l.exchanges.as_slice()).unwrap_or_default();
    let first = exchanges.iter().min_by(|a, b| a.start.cmp(&b.start));
    let latest = exchanges.iter().rev().max_by(|a, b| a.start.cmp(&b.start));
    if let (Some(_), Some(latest)) = (first, latest) {
        let mut request = vec![latest.method.clone(), crate::mitm::list::path(&latest.url)];
        if latest.status > 0 {
            request.push(latest.status.to_string());
        }
        events.push(Rail {
            kind: "HTTP".into(),
            // httpRequestCount's plural: one request reads on its own.
            title: if exchanges.len() == 1 {
                crate::i18n::t("1 个 HTTP 请求").into_owned()
            } else {
                crate::i18n::tf("{} 个 HTTP 请求", &[&exchanges.len()])
            },
            notes: vec![(crate::i18n::tf("最近一次 {}", &[&request.join(" ")]), false)],
            trailing: String::new(),
            mark: "step",
            action: "requests",
        });
        let first = first.and_then(|e| DateTime::parse_from_rfc3339(&e.start).ok()).map(|s| s.with_timezone(&Utc));
        times.push((timing.and(first), false));
    }
    let lifetime = lifetime_text(t, now);
    let reason = t.end.as_ref().map(|e| e.reason);
    let failed = t.failure.is_some() || matches!(reason, Some(EndReason::Error | EndReason::Failed));
    if t.is_active() {
        events.push(Rail { kind: "状态".into(), title: format!("活动 {lifetime}"), notes: notes(&traffic), trailing: String::new(), mark: "end", action: "" });
        times.push((None, true));
    } else {
        let mut parts = vec![reason.and_then(EndReason::label).map(String::from)];
        parts.extend(traffic);
        events.push(Rail {
            kind: "状态".into(),
            title: format!("已关闭 {lifetime}"),
            notes: notes(&parts),
            trailing: String::new(),
            mark: if failed { "error" } else { "end" },
            action: "",
        });
        times.push((timing.and(t.ended_at()), false));
    }
    // The steps carry times only where the core timed the connection.
    if timing.is_some() {
        time_labels(&mut events, &times);
    }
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
            action: "",
        });
    }
    let hops: Vec<&String> = t.chains.iter().rev().collect();
    rows.push(Rail { kind: "规则".into(), title: rule_line(t), notes: Vec::new(), trailing: String::new(), mark: if hops.is_empty() { "end" } else { "step" }, action: "" });
    for (step, name) in hops.iter().enumerate() {
        let hop = context.hops.get(*name).cloned().unwrap_or_default();
        let last = step == hops.len() - 1;
        rows.push(Rail {
            kind: if hop.group { "策略组" } else { "节点" }.into(),
            title: (*name).clone(),
            notes: if hop.kind.is_empty() { Vec::new() } else { vec![(hop.kind.clone(), false)] },
            trailing: hop.delay.map(|d| format!("{d} ms")).unwrap_or_default(),
            mark: if last { "end" } else { "step" },
            action: "",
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
                action: r.action.into(),
                first: i == 0,
                last: i + 1 == n,
            })
            .collect(),
    )
}

/// MitmExchangesView: the tab's label, its rows, and what it says without
/// rows or below them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Requests {
    pub label: String,
    pub rows: Vec<Exchange>,
    pub empty: String,
    pub hint: String,
    pub footer: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exchange {
    pub id: String,
    pub url: String,
    pub title: String,
    pub method: String,
    /// outcomeLabels: (text, tone).
    pub labels: Vec<(String, &'static str)>,
}

/// TrackerInfoDetailView's requests tab: shown for a decrypted connection
/// while capture is on.
pub fn requests(t: &Tracker, context: &Context) -> Option<Requests> {
    let list = context.mitm.get(&t.id).filter(|l| l.capturing && t.metadata["mitm"].as_bool() == Some(true))?;
    let since = list.since.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok());
    let missing = since.is_some_and(|since| t.start < since);
    let rows: Vec<Exchange> = list.exchanges.iter().map(exchange_row).collect();
    let n = rows.len();
    let name = crate::i18n::t("HTTP 请求").into_owned();
    Some(Requests {
        label: if n == 0 { name } else { format!("{name} {n}") },
        rows,
        empty: if missing { "抓包开启前发出或已被清除的请求不在列表中。" } else { "还没有请求" }.into(),
        hint: if missing { "" } else { "这条连接已经解密，上面的 HTTP 请求会出现在这里" }.into(),
        footer: if missing { "抓包开启前发出或已被清除的请求不在列表中。" } else { "" }.into(),
    })
}

/// _MitmExchangeItem: the path; the method, then its status, and its error,
/// or that it is in progress, or its size, time and mark.
fn exchange_row(e: &crate::mitm::MitmExchangeSummary) -> Exchange {
    let mut labels = Vec::new();
    if e.status != 0 {
        labels.push((e.status.to_string(), crate::http_ui::status_tone(e.status)));
    }
    if !e.error.is_empty() {
        labels.push((e.error.clone(), "error"));
    } else if e.pending {
        labels.push(("进行中".to_string(), ""));
    } else {
        labels.push((crate::api::bytes(e.response_size.max(0) as u64), ""));
        labels.push((crate::http_ui::millis_text(e.duration), ""));
        if let Some(mark) = crate::http_ui::mark(e) {
            labels.push((mark, ""));
        }
    }
    Exchange {
        id: e.id.to_string(),
        url: e.url.clone(),
        title: crate::mitm::list::path(&e.url),
        method: e.method.clone(),
        labels,
    }
}

pub fn exchange_rows(rows: Vec<Exchange>) -> ModelRc<crate::ConnExchange> {
    model(
        rows.into_iter()
            .map(|e| crate::ConnExchange {
                id: e.id.into(),
                url: e.url.into(),
                title: e.title.into(),
                method: e.method.into(),
                labels: model(e.labels.into_iter().map(|(text, tone)| crate::ConnTone { text: text.into(), tone: tone.into() }).collect()),
            })
            .collect(),
    )
}

pub fn info_rows(rows: Vec<(String, String)>) -> ModelRc<ConnInfoRow> {
    let copies = |title: &str| matches!(title, "来源" | "目标地址" | "远程目标" | "主机");
    model(
        rows.into_iter()
            .map(|(title, value)| ConnInfoRow { copy: copies(&title), title: title.into(), value: value.into(), error: false })
            .collect(),
    )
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
        // The Go cores time no steps, so none carries a time, not even "now".
        assert_eq!((events[4].mark, events[4].trailing.as_str()), ("end", ""));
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
    fn a_refused_certificate_is_a_failed_step() {
        let mut tracker = sample(false);
        tracker.metadata["mitmRefused"] = json!(true);
        let events = timeline(&tracker, &context(), Utc::now());
        let refused = events.iter().find(|e| e.kind == "解密").unwrap();
        assert_eq!((refused.title.as_str(), refused.mark), ("客户端拒绝了证书", "error"));
    }

    /// Concord's ConnectionTiming and ConnectionEnd on the steps.
    #[test]
    fn timed_steps_carry_their_times_and_the_end_its_reason() {
        let now = DateTime::parse_from_rfc3339("2027-01-15T08:01:05Z").unwrap().with_timezone(&Utc);
        let accepted = DateTime::parse_from_rfc3339("2027-01-15T07:59:59.400Z").unwrap().with_timezone(&Utc);
        let mut data = json!({
            "id": "1", "start": "2027-01-15T08:00:00Z", "upload": 1024, "download": 2048,
            "metadata": {"host": "api.example.com", "network": "tcp", "destinationIP": "1.2.3.4", "destinationPort": "443"},
            "chains": ["香港 01", "Proxy"], "rule": "MATCH",
            // dnsStart 0.1 ms, dnsEnd 12.6 ms, routed 13 ms, dial 20–700.4 ms.
            "timing": {"accepted": accepted.timestamp_millis(), "dnsStart": 100, "dnsEnd": 12_600, "routed": 13_000, "dialStart": 20_000, "dialEnd": 700_400},
        });
        let open = timeline(&Tracker::from_json(&data).unwrap(), &Context::default(), now);
        let local = |ms: i64| (accepted + chrono::Duration::milliseconds(ms)).with_timezone(&Local).format("%H:%M:%S").to_string();
        let times: Vec<_> = open.iter().map(|e| e.trailing.as_str()).collect();
        // 07:59:59.400 and .413 share a second; the dial ends in the next.
        assert_eq!(times, [local(0).as_str(), ".413", ".420", local(700).as_str(), "现在"]);
        assert_eq!(open[0].notes, [("13 ms".to_string(), false)]);
        assert_eq!(open[3].notes, [("握手 680 ms".to_string(), false)]);
        // A reset after it closed: the core's end time and why.
        data["closedAt"] = json!("2027-01-15T08:00:09Z");
        let mut log = crate::connection_log::ConnectionLog::new(10);
        let mut tracker = Tracker::from_json(&data).unwrap();
        tracker.closed_at = None;
        log.open(tracker);
        let ended = json!([{"id": "1", "closed": true, "end": {"reason": "reset", "endedAt": "2027-01-15T08:00:05.250Z", "message": "reset by peer"}}]);
        log.event("requestTraffic", &ended, now);
        let closed = timeline(log.get("1").unwrap(), &Context::default(), now);
        let status = closed.last().unwrap();
        assert_eq!(status.notes[0], ("被重置".to_string(), false));
        assert_eq!(status.trailing, local(5850));
        assert_eq!(status.mark, "end");
        // An error ends it marked as one.
        let mut log = crate::connection_log::ConnectionLog::new(10);
        let mut tracker = Tracker::from_json(&data).unwrap();
        tracker.closed_at = None;
        log.open(tracker);
        log.event("requestTraffic", &json!([{"id": "1", "closed": true, "end": {"reason": "error", "endedAt": "2027-01-15T08:00:05Z"}}]), now);
        let status = timeline(log.get("1").unwrap(), &Context::default(), now).pop().unwrap();
        assert_eq!((status.mark, status.notes[0].0.as_str()), ("error", "错误"));
    }

    fn exchange(id: i64, start: &str, status: i64, pending: bool, error: &str) -> crate::mitm::MitmExchangeSummary {
        serde_json::from_value(json!({
            "id": id, "start": start, "pending": pending, "duration": 1234, "method": "GET",
            "url": format!("https://api.example.com/v{id}?q=1"), "status": status, "response-size": 2048, "error": error,
        }))
        .unwrap()
    }

    /// TrackerTimeline and MitmExchangesView over a decrypted connection.
    #[test]
    fn a_decrypted_connection_shows_its_requests() {
        let now = DateTime::parse_from_rfc3339("2027-01-15T08:01:05Z").unwrap().with_timezone(&Utc);
        let mut tracker = sample(false);
        let list = |exchanges, since: Option<&str>, capturing| crate::mitm::MitmExchangeList { capturing, since: since.map(String::from), exchanges, closed: false };
        let mut c = context();
        c.mitm.insert("1".into(), list(vec![exchange(2, "2027-01-15T08:00:01Z", 200, false, ""), exchange(3, "2027-01-15T08:00:02Z", 0, true, "")], None, true));
        // Not marked decrypted: no step and no tab, whatever the list says.
        assert!(requests(&tracker, &c).is_none());
        assert!(!timeline(&tracker, &c, now).iter().any(|e| e.kind == "解密"));
        tracker.metadata["mitm"] = true.into();
        let events = timeline(&tracker, &c, now);
        let kinds: Vec<_> = events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["DNS", "规则", "节点", "连接", "解密", "HTTP", "状态"]);
        let http = &events[5];
        assert_eq!((http.title.as_str(), http.action), ("2 个 HTTP 请求", "requests"));
        assert_eq!(http.notes, [("最近一次 GET /v3?q=1".to_string(), false)]);
        let tab = requests(&tracker, &c).unwrap();
        assert_eq!(tab.label, "HTTP 请求 2");
        assert_eq!((tab.footer.as_str(), tab.hint.is_empty()), ("", false));
        assert_eq!(tab.rows[0].title, "/v2?q=1");
        assert_eq!(tab.rows[0].labels, [("200".to_string(), "success"), ("2.0 KB".into(), ""), ("1.2 s".into(), "")]);
        assert_eq!(tab.rows[1].labels, [("进行中".to_string(), "")]);
        // A failed one leads with its error; capture opened after the
        // connection did, so the earlier requests are missing.
        c.mitm.insert("1".into(), list(vec![exchange(4, "2027-01-15T08:00:04Z", 502, false, "MITM 转发失败")], Some("2027-01-15T08:00:03Z"), true));
        let tab = requests(&tracker, &c).unwrap();
        assert_eq!(tab.rows[0].labels, [("502".to_string(), "error"), ("MITM 转发失败".into(), "error")]);
        assert_eq!(tab.footer, "抓包开启前发出或已被清除的请求不在列表中。");
        c.mitm.insert("1".into(), list(Vec::new(), Some("2027-01-15T08:00:03Z"), true));
        let tab = requests(&tracker, &c).unwrap();
        assert_eq!((tab.label.as_str(), tab.empty.as_str(), tab.hint.as_str()), ("HTTP 请求", "抓包开启前发出或已被清除的请求不在列表中。", ""));
        c.mitm.insert("1".into(), list(Vec::new(), None, true));
        assert_eq!(requests(&tracker, &c).unwrap().empty, "还没有请求");
        // Capture off: the decryption step stays, the tab and HTTP step go.
        c.mitm.insert("1".into(), list(vec![exchange(2, "2027-01-15T08:00:01Z", 200, false, "")], None, false));
        assert!(requests(&tracker, &c).is_none());
        let kinds: Vec<_> = timeline(&tracker, &c, now).iter().map(|e| e.kind.clone()).collect();
        assert!(kinds.contains(&"解密".to_string()) && !kinds.contains(&"HTTP".to_string()));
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
