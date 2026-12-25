//! The requests page's capture overview (v0.9.6 `11a31709`,
//! views/connection/capture_overview.dart, capture_stats.dart,
//! capture_hosts.dart): what the pane beside the list shows while nothing
//! is picked. The counts, the live throughput, how the recent connections
//! left and how quickly HTTP and DNS answered, and the hosts they went to,
//! one of which narrows the list.
use crate::connection_log::Tracker;
use crate::mitm::MitmExchangeSummary;
use crate::{AppWindow, Capture, CaptureHost};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// captureWindow: how many recent connections and requests are summed up.
pub const WINDOW: usize = 100;

/// CaptureQuality.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    pub count: usize,
    pub mean_ms: Option<i64>,
    pub fraction: Option<f64>,
}

/// dnsQuality over every query the log holds: whether it was cached, and
/// how long it took.
pub fn dns_quality(queries: impl ExactSizeIterator<Item = (bool, i64)>) -> Quality {
    let count = queries.len();
    let (mut cached, mut time) = (0usize, 0i64);
    for (hit, delay) in queries {
        cached += usize::from(hit);
        time += delay;
    }
    Quality {
        count,
        mean_ms: (count > 0).then(|| (time as f64 / count as f64).round() as i64),
        fraction: (count > 0).then(|| cached as f64 / count as f64),
    }
}

/// httpQuality: the latest finished requests of the window.
pub fn http_quality(requests: &[MitmExchangeSummary]) -> Quality {
    let (mut finished, mut success, mut time) = (0usize, 0usize, 0i64);
    for request in requests.iter().rev().take(WINDOW) {
        if request.pending {
            continue;
        }
        finished += 1;
        success += usize::from(!crate::http_ui::is_failed(request));
        time += request.duration;
    }
    Quality {
        count: requests.len(),
        mean_ms: (finished > 0).then(|| (time as f64 / finished as f64).round() as i64),
        fraction: (finished > 0).then(|| success as f64 / finished as f64),
    }
}

/// HostTraffic: one host's recent connections.
#[derive(Clone, Debug, PartialEq)]
pub struct HostTraffic {
    pub host: String,
    /// The exit they all left by; `None` when they did not share one.
    pub exit: Option<String>,
    pub count: usize,
    pub bytes: u64,
    pub decrypted: bool,
    dial_micros: u64,
    dials: u64,
}

impl HostTraffic {
    /// handshakeMs: the mean of the dials the core timed.
    pub fn handshake_ms(&self) -> Option<i64> {
        (self.dials > 0).then(|| (self.dial_micros as f64 / self.dials as f64 / 1000.0).round() as i64)
    }

    fn add(&mut self, tracker: &Tracker, route: &str) {
        if self.exit.as_deref() != Some(route) {
            self.exit = None;
        }
        self.count += 1;
        self.bytes += tracker.upload + tracker.download;
        self.decrypted |= tracker.metadata["mitm"].as_bool() == Some(true);
        if let Some(timing) = tracker.timing {
            if let (Some(start), Some(end)) = (timing.dial_start, timing.dial_end) {
                if end >= start {
                    self.dial_micros += u64::from(end - start);
                    self.dials += 1;
                }
            }
        }
    }
}

/// RecentConnections: how the latest connections left, and by host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recent {
    /// In the order first seen, newest first.
    pub hosts: Vec<HostTraffic>,
    pub direct: usize,
    pub blocked: usize,
    pub other: usize,
}

impl Recent {
    /// Over the newest first.
    pub fn of<'a>(newest_first: impl Iterator<Item = &'a Tracker>) -> Self {
        let mut recent = Self::default();
        let mut index: HashMap<String, usize> = HashMap::new();
        for tracker in newest_first.take(WINDOW) {
            let exit = tracker.chains.first().map(String::as_str).unwrap_or("");
            match exit {
                "DIRECT" => recent.direct += 1,
                "REJECT" | "REJECT-DROP" => recent.blocked += 1,
                _ => recent.other += 1,
            }
            let host = crate::connection_filter::title(tracker).to_lowercase();
            if host.is_empty() {
                continue;
            }
            let at = *index.entry(host.clone()).or_insert_with(|| {
                recent.hosts.push(HostTraffic { host, exit: Some(exit.into()), count: 0, bytes: 0, decrypted: false, dial_micros: 0, dials: 0 });
                recent.hosts.len() - 1
            });
            recent.hosts[at].add(tracker, exit);
        }
        recent
    }

    pub fn count(&self) -> usize {
        self.direct + self.blocked + self.other
    }

    /// ranked: the most connections or bytes first, then by name.
    pub fn ranked(&self, by_traffic: bool) -> Vec<&HostTraffic> {
        let mut hosts: Vec<&HostTraffic> = self.hosts.iter().collect();
        hosts.sort_by(|a, b| {
            let order = if by_traffic { b.bytes.cmp(&a.bytes) } else { b.count.cmp(&a.count) };
            order.then_with(|| a.host.cmp(&b.host))
        });
        hosts
    }
}

/// What the overview is drawn from, gathered where the logs are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overview {
    pub connected: bool,
    /// requestCountProvider: the connections of this run.
    pub count: u64,
    /// How many the connection log holds.
    pub logged: usize,
    pub active: usize,
    pub failures: usize,
    /// httpCapturing: the switch for capturing HTTP is on.
    pub enabled: bool,
    /// The captured requests' quality, while they are captured.
    pub http: Option<Quality>,
    pub rewritten: usize,
    pub dns: Quality,
    pub recent: Recent,
}

/// _percent.
fn percent(fraction: Option<f64>) -> String {
    fraction.map_or_else(|| "—".into(), |f| format!("{:.1}%", f * 100.0))
}

fn mean(ms: Option<i64>) -> String {
    ms.map_or_else(|| "—".into(), crate::http_ui::millis_text)
}

thread_local! {
    /// The last overview gathered, and whether the hosts rank by traffic.
    static LAST: RefCell<(Arc<Overview>, bool)> = RefCell::new((Arc::default(), false));
    /// The rows last shown, so an unchanged snapshot leaves the table be.
    static SHOWN: RefCell<Vec<CaptureHost>> = const { RefCell::new(Vec::new()) };
}

/// Takes a newer overview, if the worker sent one.
pub fn accept(overview: Option<Arc<Overview>>) {
    if let Some(overview) = overview {
        LAST.with_borrow_mut(|last| last.0 = overview);
    }
}

/// The hosts' sort, from its connected buttons.
pub fn rank_by_traffic(by_traffic: bool) {
    LAST.with_borrow_mut(|last| last.1 = by_traffic);
}

/// CaptureOverview and CaptureHosts as the pane shows them; `selected` says
/// whether the list is narrowed to a host.
pub fn render(w: &AppWindow, selected: &dyn Fn(&str) -> bool) {
    let capture = w.global::<Capture>();
    LAST.with_borrow(|(o, by_traffic)| {
        let count = crate::dashboard_cards::grouped;
        let available = o.connected || o.count > 0 || o.logged > 0;
        let dash = |value: String, shown: bool| if shown { value } else { "—".into() };
        let recording = w.get_page() == 24 && o.enabled && o.http.is_some();
        capture.set_recording(recording);
        capture.set_status(
            if recording {
                "抓包中"
            } else if !o.enabled {
                "抓包已关闭"
            } else if o.http.is_none() {
                "尚未读取 HTTP"
            } else {
                "HTTP 快照"
            }
            .into(),
        );
        capture.set_live(dash(count(o.active as u64), available).into());
        capture.set_live_total(dash(count(o.count), available).into());
        capture.set_http(o.http.map_or_else(|| "—".into(), |h| count(h.count as u64)).into());
        capture.set_rewritten(dash(count(o.rewritten as u64), o.http.is_some()).into());
        capture.set_dns(dash(count(o.dns.count as u64), o.connected || o.dns.count > 0).into());
        capture.set_dns_cache(percent(o.dns.fraction).into());
        capture.set_failures(dash(count(o.failures as u64), available).into());
        capture.set_failed(o.failures > 0);
        capture.set_available(available);
        capture.set_recent(o.recent.count() as i32);
        capture.set_other(o.recent.other as i32);
        capture.set_direct(o.recent.direct as i32);
        capture.set_blocked(o.recent.blocked as i32);
        capture.set_http_mean(mean(o.http.and_then(|h| h.mean_ms)).into());
        capture.set_http_success(percent(o.http.and_then(|h| h.fraction)).into());
        capture.set_dns_mean(mean(o.dns.mean_ms).into());
        capture.set_dns_hit(percent(o.dns.fraction).into());
        capture.set_by_traffic(*by_traffic);
        let hosts: Vec<CaptureHost> = o
            .recent
            .ranked(*by_traffic)
            .into_iter()
            .map(|h| CaptureHost {
                host: h.host.as_str().into(),
                letter: h.host.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into(),
                exit: match h.exit.as_deref() {
                    None => crate::i18n::t("多个出口").into_owned(),
                    Some("") => "—".into(),
                    Some(exit) => exit.into(),
                }
                .into(),
                count: count(h.count as u64).into(),
                traffic: crate::api::bytes(h.bytes).into(),
                time: mean(h.handshake_ms()).into(),
                decrypted: h.decrypted,
                selected: selected(&h.host),
            })
            .collect();
        SHOWN.with_borrow_mut(|shown| {
            if *shown != hosts {
                capture.set_hosts(ModelRc::new(VecModel::from(hosts.clone())));
                *shown = hosts;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tracker(id: u32, host: &str, exit: &str, bytes: u64, dial: Option<(u32, u32)>) -> Tracker {
        let mut data = json!({
            "id": id.to_string(), "start": "2027-01-15T08:00:00Z", "upload": bytes, "download": 0,
            "metadata": {"host": host, "destinationIP": "1.2.3.4"}, "chains": [exit, "Proxy"],
        });
        if let Some((start, end)) = dial {
            data["timing"] = json!({"accepted": 0, "dialStart": start, "dialEnd": end});
        }
        Tracker::from_json(&data).unwrap()
    }

    /// RecentConnections and HostTraffic over the newest connections.
    #[test]
    fn recent_connections_tally_exits_and_hosts() {
        let log = [
            tracker(1, "A.example", "DIRECT", 100, Some((1_000, 21_000))),
            tracker(2, "a.example", "香港 01", 50, Some((0, 40_000))),
            tracker(3, "b.example", "REJECT", 0, None),
            tracker(4, "c.example", "香港 01", 400, None),
            tracker(5, "", "REJECT-DROP", 0, None),
        ];
        let recent = Recent::of(log.iter().rev());
        assert_eq!((recent.other, recent.direct, recent.blocked, recent.count()), (2, 1, 2, 5));
        // Hosts read in lower case; the destination stands in for a missing one.
        let by_count: Vec<_> = recent.ranked(false).iter().map(|h| (h.host.as_str(), h.count)).collect();
        assert_eq!(by_count, [("a.example", 2), ("1.2.3.4", 1), ("b.example", 1), ("c.example", 1)]);
        let by_traffic: Vec<_> = recent.ranked(true).iter().map(|h| h.host.as_str()).collect();
        assert_eq!(by_traffic, ["c.example", "a.example", "1.2.3.4", "b.example"]);
        let a = &recent.hosts.iter().find(|h| h.host == "a.example").unwrap();
        // Two exits are no one exit; the two dials average 30 ms.
        assert_eq!((a.exit.as_deref(), a.bytes, a.handshake_ms()), (None, 150, Some(30)));
        let c = recent.hosts.iter().find(|h| h.host == "c.example").unwrap();
        assert_eq!((c.exit.as_deref(), c.handshake_ms()), (Some("香港 01"), None));
        // Only the window's newest count.
        let many: Vec<_> = (0..150).map(|i| tracker(i, "x.example", "DIRECT", 1, None)).collect();
        assert_eq!(Recent::of(many.iter().rev()).count(), WINDOW);
    }

    #[test]
    fn qualities_average_what_finished() {
        let dns = dns_quality([(true, 10), (false, 31), (true, 0)].into_iter());
        assert_eq!((dns.count, dns.mean_ms, dns.fraction.map(|f| (f * 1000.0).round())), (3, Some(14), Some(667.0)));
        assert_eq!(dns_quality(std::iter::empty()), Quality::default());
        let exchange = |pending: bool, status: i64, duration: i64| -> MitmExchangeSummary {
            serde_json::from_value(json!({"id": 1, "start": "", "pending": pending, "duration": duration, "method": "GET", "url": "https://a/", "status": status})).unwrap()
        };
        let http = http_quality(&[exchange(false, 200, 100), exchange(false, 502, 300), exchange(true, 0, 0)]);
        assert_eq!((http.count, http.mean_ms, http.fraction), (3, Some(200), Some(0.5)));
        assert_eq!(percent(Some(0.5)), "50.0%");
        assert_eq!(percent(None), "—");
    }
}
