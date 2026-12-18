//! Bounded, session-only request and DNS histories from FlClash core events.
use crate::{api::bytes, ItemRow};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

const LIMIT: usize = 1000;
/// common/constant.dart:maxDnsQueriesLength.
pub const DNS_LIMIT: usize = 3000;
fn text(value: &Value, limit: usize) -> String {
    value.as_str().unwrap_or("").chars().take(limit).collect()
}
fn port(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.as_u64().map(|p| p.to_string()).unwrap_or_default())
}
#[derive(Default)]
pub struct History {
    order: VecDeque<String>,
    requests: HashMap<String, Request>,
    dns: VecDeque<Dns>,
    pub request_total: u64,
    pub dns_total: u64,
    /// Changes with every DNS query kept or cleared.
    pub dns_revision: u64,
}
struct Request {
    raw: Value,
    id: String,
    host: String,
    destination: String,
    source: String,
    process: String,
    network: String,
    rule: String,
    chains: String,
    started: String,
    upload: u64,
    download: u64,
}
struct Dns {
    id: u64,
    domain: String,
    kind: String,
    upstream: String,
    initiator: String,
    answers: String,
    answer_list: Vec<String>,
    error: String,
    rcode: String,
    cached: bool,
    delay: i64,
    time: String,
}
impl History {
    /// dnsQuality: every query held, whether it was cached and how long it took.
    pub fn dns_quality(&self) -> crate::capture_overview::Quality {
        crate::capture_overview::dns_quality(self.dns.iter().map(|d| (d.cached, d.delay)))
    }

    pub fn event(&mut self, kind: &str, data: &Value) -> bool {
        match kind {
            "request" => {
                let id = text(&data["id"], 128);
                if id.is_empty() {
                    return false;
                }
                if let Some(old) = self.requests.get_mut(&id) {
                    old.upload = old.upload.max(data["upload"].as_u64().unwrap_or(0));
                    old.download = old.download.max(data["download"].as_u64().unwrap_or(0));
                    old.raw["upload"] = old.upload.into();
                    old.raw["download"] = old.download.into();
                    return true;
                }
                let m = &data["metadata"];
                let host = text(&m["host"], 256);
                let destination = format!(
                    "{}:{}",
                    text(&m["destinationIP"], 64),
                    port(&m["destinationPort"])
                );
                let process = if m["processPath"].as_str().is_some_and(|s| !s.is_empty()) {
                    text(&m["processPath"], 1024)
                } else {
                    text(&m["process"], 256)
                };
                let r = Request {
                    raw: data.clone(),
                    id: id.clone(),
                    host: if host.is_empty() {
                        destination.clone()
                    } else {
                        format!("{host}:{}", port(&m["destinationPort"]))
                    },
                    destination,
                    source: format!("{}:{}", text(&m["sourceIP"], 64), port(&m["sourcePort"])),
                    process,
                    network: text(&m["network"], 16),
                    rule: format!(
                        "{} {}",
                        text(&data["rule"], 128),
                        text(&data["rulePayload"], 256)
                    ),
                    chains: data["chains"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(16)
                        .map(|v| text(v, 256))
                        .collect::<Vec<_>>()
                        .join(" → "),
                    started: text(&data["start"], 64),
                    upload: data["upload"].as_u64().unwrap_or(0),
                    download: data["download"].as_u64().unwrap_or(0),
                };
                self.order.push_back(id.clone());
                self.requests.insert(id, r);
                self.request_total = self.request_total.saturating_add(1);
                while self.order.len() > LIMIT {
                    if let Some(id) = self.order.pop_front() {
                        self.requests.remove(&id);
                    }
                }
                true
            }
            "requestTraffic" => {
                let mut changed = false;
                for update in data.as_array().into_iter().flatten().take(4096) {
                    if let Some(r) = update["id"]
                        .as_str()
                        .and_then(|id| self.requests.get_mut(id))
                    {
                        r.upload = r.upload.max(update["upload"].as_u64().unwrap_or(0));
                        r.download = r.download.max(update["download"].as_u64().unwrap_or(0));
                        r.raw["upload"] = r.upload.into();
                        r.raw["download"] = r.download.into();
                        changed = true;
                    }
                }
                changed
            }
            "dns" => {
                let domain = text(&data["domain"], 256);
                if domain.is_empty() {
                    return false;
                }
                self.dns.push_back(Dns {
                    id: data["id"].as_u64().unwrap_or(0),
                    domain,
                    kind: text(&data["type"], 32),
                    upstream: text(&data["upstream"], 512),
                    initiator: text(&data["initiator"], 128),
                    answers: data["answers"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(32)
                        .map(|v| text(v, 256))
                        .collect::<Vec<_>>()
                        .join(", "),
                    answer_list: data["answers"].as_array().into_iter().flatten().take(32).map(|v| text(v, 256)).collect(),
                    error: text(&data["error"], 512),
                    rcode: text(&data["rcode"], 64),
                    cached: data["cached"].as_bool().unwrap_or(false),
                    delay: data["delay"].as_i64().unwrap_or(0),
                    time: text(&data["time"], 64),
                });
                self.dns_total = self.dns_total.saturating_add(1);
                self.dns_revision = self.dns_revision.wrapping_add(1);
                while self.dns.len() > DNS_LIMIT {
                    self.dns.pop_front();
                }
                true
            }
            _ => false,
        }
    }
    pub fn rows(&self, dns: bool, search: &str, filter: &str) -> Vec<ItemRow> {
        let search = search.to_lowercase();
        if dns {
            self.dns
                .iter()
                .rev()
                .enumerate()
                .filter(|(_, r)| {
                    (filter == "全部" || r.kind.eq_ignore_ascii_case(filter))
                        && format!(
                            "{} {} {} {} {} {}",
                            r.domain, r.upstream, r.initiator, r.answers, r.error, r.rcode
                        )
                        .to_lowercase()
                        .contains(&search)
                })
                .map(|(index, r)| ItemRow {
                    id: format!("dns:{}", self.dns_total.saturating_sub(index as u64)).into(),
                    title: format!("{}  {}", r.kind, r.domain).into(),
                    detail: format!(
                        "{} · {} · {}{} · {}",
                        r.time,
                        r.initiator,
                        r.upstream,
                        if r.cached { "（缓存）" } else { "" },
                        if r.error.is_empty() {
                            &r.answers
                        } else {
                            &r.error
                        }
                    )
                    .into(),
                    tail: format!("{} · {} ms", r.rcode, r.delay).into(),
                })
                .collect()
        } else {
            self.order
                .iter()
                .rev()
                .filter_map(|id| self.requests.get(id))
                .filter(|r| {
                    (filter == "全部" || r.network.eq_ignore_ascii_case(filter))
                        && format!(
                            "{} {} {} {} {} {}",
                            r.host, r.process, r.rule, r.chains, r.source, r.destination
                        )
                        .to_lowercase()
                        .contains(&search)
                })
                .map(|r| ItemRow {
                    id: r.id.clone().into(),
                    title: r.host.clone().into(),
                    detail: format!(
                        "{} · {} · {} · {} · {}",
                        r.started, r.network, r.process, r.rule, r.chains
                    )
                    .into(),
                    tail: format!("↓ {} ↑ {}", bytes(r.download), bytes(r.upload)).into(),
                })
                .collect()
        }
    }
    pub fn detail(&self, id: &str) -> String {
        if let Some(id) = id
            .strip_prefix("dns:")
            .and_then(|id| id.parse::<u64>().ok())
        {
            return self.dns_total.checked_sub(id).and_then(|index| self.dns.iter().rev().nth(index as usize))
                .map(|r| format!("域名：{}\n类型：{}\n时间：{}\n发起者：{}\n上游：{}\n缓存：{}\n耗时：{} ms\n响应码：{}\n结果：{}\n错误：{}",r.domain,r.kind,r.time,r.initiator,r.upstream,r.cached,r.delay,r.rcode,r.answers,r.error)).unwrap_or_default();
        }
        self.requests.get(id).map(|r| format!("目标：{}\n目标 IP：{}\n来源：{}\n进程：{}\n协议：{}\n时间：{}\n规则：{}\n代理链：{}\n下载：{}；上传：{}",r.host,r.destination,r.source,r.process,r.network,r.started,r.rule,r.chains,bytes(r.download),bytes(r.upload))).unwrap_or_default()
    }
    pub fn request_records(&self) -> Vec<crate::requests::Record> {
        self.order
            .iter()
            .filter_map(|id| self.requests.get(id))
            .map(|r| crate::requests::Record {
                data: r.raw.clone(),
                up: 0,
                down: 0,
            })
            .collect()
    }
    pub fn dashboard_rows(
        &self,
        dns: bool,
        limit: usize,
        search: &str,
        kind: &str,
    ) -> Vec<crate::FeedRow> {
        if dns {
            self.dns
                .iter()
                .rev()
                .enumerate()
                .filter(|(_, r)| {
                    (kind == "全部" || r.kind.eq_ignore_ascii_case(kind))
                        && format!(
                            "{} {} {} {} {} {}",
                            r.domain, r.upstream, r.initiator, r.answers, r.error, r.rcode
                        )
                        .to_lowercase()
                        .contains(&search.to_lowercase())
                })
                .take(limit.min(1000))
                .map(|(index, r)| crate::FeedRow {
                    id: format!("dns:{}", self.dns_total.saturating_sub(index as u64)).into(),
                    a: crate::dashboard::time(&r.time).into(),
                    b: r.domain.clone().into(),
                    c: r.kind.clone().into(),
                    d: r.initiator.clone().into(),
                    e: if r.error.is_empty() {
                        r.answers.clone()
                    } else {
                        r.error.clone()
                    }
                    .into(),
                    f: format!("{} ms", r.delay).into(),
                    timestamp: r.time.clone().into(),
                    elapsed_millis: r.delay.to_string().into(),
                    ..Default::default()
                })
                .collect()
        } else {
            self.order
                .iter()
                .rev()
                .filter_map(|id| self.requests.get(id))
                .take(limit.min(1000))
                .map(|r| {
                    let process = crate::requests::process_name(&r.process);
                    crate::FeedRow {
                        id: r.id.clone().into(),
                        initial: crate::dashboard::initial(process).into(),
                        a: crate::dashboard::time(&r.started).into(),
                        b: process.into(),
                        c: r.host.clone().into(),
                        d: r.rule.clone().into(),
                        e: r.raw["chains"]
                            .as_array()
                            .and_then(|c| c.first())
                            .and_then(Value::as_str)
                            .unwrap_or("—")
                            .into(),
                        f: bytes(r.upload.saturating_add(r.download)).into(),
                        timestamp: r.started.clone().into(),
                        download_bytes: r.download.to_string().into(),
                        upload_bytes: r.upload.to_string().into(),
                        ..Default::default()
                    }
                })
                .collect()
        }
    }
    /// DnsQuery: the queries kept, oldest first.
    pub fn dns_queries(&self) -> Vec<crate::dns_ui::DnsQuery> {
        self.dns
            .iter()
            .map(|d| crate::dns_ui::DnsQuery {
                id: d.id,
                domain: d.domain.clone(),
                kind: d.kind.clone(),
                initiator: d.initiator.clone(),
                upstream: d.upstream.clone(),
                answers: d.answer_list.clone(),
                error: d.error.clone(),
                rcode: d.rcode.clone(),
                cached: d.cached,
                delay: d.delay,
                time: chrono::DateTime::parse_from_rfc3339(&d.time).ok().map(|t| t.with_timezone(&chrono::Utc)),
            })
            .collect()
    }
    /// _LinkedQueries: the queries `ids` name, newest first, as far as the
    /// history still holds them.
    pub fn dns_links(&self, ids: &[u64]) -> Vec<crate::connection_log::DnsLink> {
        self.dns
            .iter()
            .rev()
            .filter(|d| d.id != 0 && ids.contains(&d.id))
            .take(ids.len())
            .map(|d| {
                let failed_rcode = !d.rcode.is_empty() && d.rcode != "NOERROR";
                crate::connection_log::DnsLink {
                    id: d.id,
                    kind: d.kind.clone(),
                    summary: if !d.error.is_empty() {
                        d.error.clone()
                    } else if failed_rcode {
                        d.rcode.clone()
                    } else {
                        d.answers.clone()
                    },
                    cached: d.cached,
                    delay: d.delay,
                    failed: !d.error.is_empty() || failed_rcode,
                }
            })
            .collect()
    }
    pub fn clear(&mut self, dns: bool) {
        if dns {
            self.dns.clear();
            self.dns_total = 0;
            self.dns_revision = self.dns_revision.wrapping_add(1);
        } else {
            self.requests.clear();
            self.order.clear();
            self.request_total = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn request_records_keep_full_metadata_chains_and_final_counters() {
        let mut h = History::default();
        let data = json!({"id":"raw","start":"2026-11-01T00:00:00Z","chains":["A → B","日本出口"],"metadata":{"mitm":true,"destinationGeoIP":["JP"],"destinationIPASN":"AS64500"},"upload":2,"download":3});
        h.event("request", &data);
        h.event(
            "requestTraffic",
            &json!([{"id":"raw","upload":100,"download":200}]),
        );
        let raw = &h.request_records()[0].data;
        assert_eq!(raw["chains"], data["chains"]);
        assert_eq!(raw["metadata"], data["metadata"]);
        assert_eq!(raw["upload"], 100);
        assert_eq!(raw["download"], 200);
    }
    #[test]
    fn dashboard_dns_filter_preserves_details_identity() {
        let mut h = History::default();
        h.event("dns",&json!({"domain":"older.invalid","type":"AAAA","time":"2026-11-06T01:00:00Z","answers":["::1"]}));
        h.event("dns",&json!({"domain":"newer.invalid","type":"A","time":"2026-11-06T02:00:00Z","answers":["127.0.0.1"]}));
        let rows = h.dashboard_rows(true, 100, "older", "AAAA");
        assert_eq!(rows.len(), 1);
        assert!(h.detail(&rows[0].id).contains("older.invalid"));
        assert_eq!(
            h.dashboard_rows(true, 100, "", "全部")[0].b,
            "newer.invalid"
        );
    }
    #[test]
    fn short_closed_requests_survive_without_connection_snapshots_and_are_bounded() {
        let mut h = History::default();
        for id in 0..1002 {
            h.event("request", &json!({"id":id.to_string(),"metadata":{"host":"example.test","network":"tcp","processPath":"app.exe","destinationPort":443},"rule":"DOMAIN"}));
        }
        assert_eq!(h.request_total, 1002);
        assert_eq!(h.rows(false, "", "全部").len(), 1000);
        assert!(h.detail("0").is_empty());
        h.event(
            "requestTraffic",
            &json!([{"id":"1001","upload":100,"download":200}]),
        );
        assert_eq!(h.requests["1001"].download, 200);
        h.event("request", &json!({"id":"1001"}));
        assert_eq!(h.request_total, 1002);
        assert_eq!(h.rows(false, "APP.EXE", "TCP").len(), 1000);
        assert!(h.rows(false, "", "UDP").is_empty());
    }
    #[test]
    fn dns_filters_errors_and_details_are_from_core_events() {
        let mut h = History::default();
        h.event("dns",&json!({"domain":"example.test","type":"AAAA","answers":[],"error":"timeout","upstream":"local","delay":23}));
        let rows = h.rows(true, "TIMEOUT", "AAAA");
        assert_eq!(rows.len(), 1);
        assert!(h.detail(rows[0].id.as_str()).contains("23 ms"));
        h.clear(true);
        assert!(h.rows(true, "", "全部").is_empty());
    }
}
