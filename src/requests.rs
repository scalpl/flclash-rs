//! Request table projections. Rates are computed from successive per-connection counters.
use crate::{api::bytes, RequestRow};
use serde_json::Value;
use std::{collections::HashMap, time::Instant};

#[derive(Clone, Debug)]
pub struct Record {
    pub data: Value,
    pub up: u64,
    pub down: u64,
}
#[derive(Clone)]
struct Sample {
    upload: u64,
    download: u64,
    at: Instant,
    up: u64,
    down: u64,
    rank: f64,
}
#[derive(Default)]
pub struct Rates {
    previous: HashMap<String, Sample>,
    positions: HashMap<String, usize>,
    order: Vec<String>,
}
impl Rates {
    pub fn update(&mut self, connections: &Value, now: Instant) {
        let mut next = HashMap::new();
        let list: Vec<_> = connections["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        for c in &list {
            let Some(id) = c["id"].as_str() else { continue };
            let upload = c["upload"].as_u64().unwrap_or(0);
            let download = c["download"].as_u64().unwrap_or(0);
            let sample = if let Some(old) = self.previous.get(id) {
                let elapsed = now.saturating_duration_since(old.at);
                if elapsed < std::time::Duration::from_millis(500) {
                    old.clone()
                } else {
                    let seconds = elapsed.as_secs_f64();
                    let up = upload.saturating_sub(old.upload) as f64 / seconds;
                    let down = download.saturating_sub(old.download) as f64 / seconds;
                    let rank = old.rank + (up + down - old.rank) * 0.5;
                    Sample {
                        upload,
                        download,
                        at: now,
                        up: up.round() as u64,
                        down: down.round() as u64,
                        rank: if rank < 1.0 { 0.0 } else { rank },
                    }
                }
            } else {
                Sample {
                    upload,
                    download,
                    at: now,
                    up: 0,
                    down: 0,
                    rank: 0.0,
                }
            };
            next.insert(id.to_owned(), sample);
        }
        let bucket = |id: &str| {
            let rank = next.get(id).map(|s| s.rank).unwrap_or(0.0);
            if rank < 1.0 {
                0
            } else {
                rank.log2().floor() as i32 + 1
            }
        };
        let mut sorted = list;
        sorted.sort_by(|a, b| {
            let aid = a["id"].as_str().unwrap_or("");
            let bid = b["id"].as_str().unwrap_or("");
            let ba = bucket(aid);
            let bb = bucket(bid);
            bb.cmp(&ba)
                .then_with(|| {
                    if ba > 0 {
                        self.positions
                            .get(aid)
                            .copied()
                            .unwrap_or(sorted_len(connections))
                            .cmp(
                                &self
                                    .positions
                                    .get(bid)
                                    .copied()
                                    .unwrap_or(sorted_len(connections)),
                            )
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| total(b).cmp(&total(a)))
                .then_with(|| {
                    crate::request_view::timestamp(b).cmp(&crate::request_view::timestamp(a))
                })
                .then_with(|| aid.cmp(bid))
        });
        self.order = sorted
            .iter()
            .filter_map(|c| c["id"].as_str().map(str::to_owned))
            .collect();
        self.positions = self
            .order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        self.previous = next;
    }
    /// The last sampled upload and download speeds of an open connection.
    pub fn speed(&self, id: &str) -> Option<(u64, u64)> {
        self.previous.get(id).map(|s| (s.up, s.down))
    }
    pub fn records(&self, connections: &Value) -> Vec<Record> {
        let map: HashMap<_, _> = connections["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["id"].as_str().map(|id| (id, c)))
            .collect();
        self.order
            .iter()
            .filter_map(|id| {
                map.get(id.as_str()).map(|c| {
                    let sample = self.previous.get(id);
                    Record {
                        data: (*c).clone(),
                        up: sample.map(|s| s.up).unwrap_or(0),
                        down: sample.map(|s| s.down).unwrap_or(0),
                    }
                })
            })
            .collect()
    }
}

fn sorted_len(c: &Value) -> usize {
    c["connections"].as_array().map(|a| a.len()).unwrap_or(0)
}
fn total(c: &Value) -> u64 {
    c["upload"]
        .as_u64()
        .unwrap_or(0)
        .saturating_add(c["download"].as_u64().unwrap_or(0))
}
pub fn process_name(path: &str) -> &str {
    path.rsplit(['\\', '/'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("未知进程")
}
pub fn from_connection(c: &Value, up_speed: &str, down_speed: &str) -> RequestRow {
    let m = &c["metadata"];
    let host = m["host"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| m["destinationIP"].as_str().unwrap_or("unknown"));
    let port = m["destinationPort"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            m["destinationPort"]
                .as_u64()
                .map(|n| n.to_string())
                .unwrap_or_default()
        });
    let path = m["processPath"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| m["process"].as_str().unwrap_or(""));
    let chain = c["chains"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let up = c["upload"].as_u64().unwrap_or(0);
    let down = c["download"].as_u64().unwrap_or(0);
    RequestRow {
        id: c["id"].as_str().unwrap_or("").into(),
        process: process_name(path).into(),
        target: format!("{host}:{port}").into(),
        outbound: chain.first().copied().unwrap_or("—").into(),
        network: m["network"].as_str().unwrap_or("").to_uppercase().into(),
        rule: c["rule"].as_str().unwrap_or("").into(),
        up_speed: up_speed.into(),
        down_speed: down_speed.into(),
        total: bytes(up.saturating_add(down)).into(),
        upload: bytes(up).into(),
        download: bytes(down).into(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;
    #[test]
    fn speed_ranker_ignores_tiny_refresh_gaps_and_stabilizes_same_bucket() {
        let mut rates = Rates::default();
        let now = Instant::now();
        let sample = |a, b| json!({"connections":[{"id":"a","upload":a,"download":0},{"id":"b","upload":b,"download":0}]});
        rates.update(&sample(100, 200), now);
        assert_eq!(rates.order, vec!["b", "a"]);
        rates.update(&sample(900, 999), now + Duration::from_millis(100));
        assert_eq!(rates.records(&sample(900, 999))[0].up, 0);
        rates.update(&sample(1100, 1200), now + Duration::from_secs(1));
        assert_eq!(rates.order, vec!["b", "a"]);
        assert_eq!(rates.records(&sample(1100, 1200))[0].up, 1000);
        rates.update(&sample(9100, 2200), now + Duration::from_secs(2));
        assert_eq!(rates.order, vec!["a", "b"]);
    }
    #[test]
    fn rates_track_individual_counters_and_remove_closed_connections() {
        let now = Instant::now();
        let mut rates = Rates::default();
        let sample = |up, down| json!({"connections":[{"id":"one","upload":up,"download":down,"metadata":{"network":"tcp","processPath":"C:\\Apps\\chrome.exe","host":"example.com","destinationPort":443},"rule":"DomainSuffix","chains":["日本 01","策略组"]}]});
        rates.update(&sample(100, 200), now);
        assert_eq!(rates.records(&sample(100, 200))[0].up, 0);
        rates.update(&sample(300, 600), now + Duration::from_secs(2));
        let rows = rates.records(&sample(300, 600));
        assert_eq!(rows[0].up, 100);
        assert_eq!(rows[0].down, 200);
        let projection = from_connection(&rows[0].data, "", "");
        assert_eq!(projection.process, "chrome.exe");
        assert_eq!(projection.outbound, "日本 01");
        rates.update(&json!({"connections":[]}), now + Duration::from_secs(3));
        assert!(rates.previous.is_empty());
    }
}
