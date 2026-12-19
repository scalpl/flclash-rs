//! Source: models/common.dart, common/log_payload.dart, search.dart and task.dart.
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};

pub const LIMIT: usize = 5000;
pub const PAUSED_LIMIT: usize = LIMIT * 2;
pub const LEVELS: [&str; 5] = ["debug", "info", "warning", "error", "silent"];
/// logs.dart _LogStatus: all, then the levels from the loudest; "" is all.
pub const STATUSES: [&str; 5] = ["", "error", "warning", "info", "debug"];
pub fn hint_index(count: usize, fraction: f32) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let fraction = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some((fraction * (count - 1) as f32).round() as usize)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub time: String,
    pub level: String,
    pub payload: String,
    pub parsed: Payload,
    search_text: String,
}
impl Entry {
    pub fn new(id: u64, line: &str) -> Self {
        let (level, payload) = line
            .strip_prefix('[')
            .and_then(|s| s.split_once("] "))
            .filter(|(level, _)| LEVELS.contains(level))
            .unwrap_or(("info", line));
        Self {
            id,
            time: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            level: level.into(),
            payload: payload.into(),
            parsed: Payload::parse(payload),
            search_text: format!("{payload}\n{level}").to_lowercase(),
        }
    }
    #[cfg(test)]
    pub fn diagnostic(&self) -> String {
        format!("[{}] {}", self.level, self.payload)
    }
    /// logs.dart _timeOf: the time of day.
    pub fn time_of_day(&self) -> &str {
        self.time.rsplit(' ').next().unwrap_or(&self.time)
    }
    /// logs.dart _sourceOf: the app a route names, else the tag.
    pub fn source(&self) -> &str {
        match &self.parsed.route {
            Some(route) if !route.source_detail.is_empty() => &route.source_detail,
            _ => &self.parsed.tag,
        }
    }
    /// logs.dart _copyText.
    pub fn copy_text(&self) -> String {
        format!("{} [{}] {}", self.time, self.level, self.payload)
    }
    pub fn export(&self) -> String {
        // The upstream encoder joins Freezed Log.toString(), not the filtered view.
        format!(
            "Log(logLevel: LogLevel.{}, payload: {}, dateTime: {})",
            self.level, self.payload, self.time
        )
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Route {
    pub source: String,
    pub source_detail: String,
    pub destination: String,
    pub rule: String,
    pub proxy: String,
    pub error: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Payload {
    pub tag: String,
    pub message: String,
    pub route: Option<Route>,
}
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^\[([^\]]+)\] (.+)$").unwrap());
// common/log_payload.dart _endpoint, plus the legacy core's local source.
// Keep the same capture groups for routed messages and dial failures.
const ENDPOINT: &str = r"((?:\[[^\]]+\]|[^\s\[\]()]+):\d+|concord|mihomo)(?:\((.*)\))?";
static ROUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^{ENDPOINT} --> (\S+) (?:(?:match (.+?)|(doesn't match any rule)) )?using (.+)$"
    )).unwrap()
});
static DIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?s)^dial (.+?) (?:\(match (.+?)\) )?{ENDPOINT} --> (\S+) error: (.+)$"
    )).unwrap()
});
impl Payload {
    pub fn parse(payload: &str) -> Self {
        let Some(tag) = TAG.captures(payload) else {
            return Self {
                message: payload.into(),
                ..Default::default()
            };
        };
        let message = tag[2].to_owned();
        let route = if let Some(c) = ROUTE.captures(&message) {
            Some(Route {
                source: c[1].into(),
                source_detail: c.get(2).map_or("", |m| m.as_str()).into(),
                destination: c[3].into(),
                rule: c
                    .get(4)
                    .or_else(|| c.get(5))
                    .map_or("", |m| m.as_str())
                    .into(),
                proxy: c[6].into(),
                error: String::new(),
            })
        } else {
            DIAL.captures(&message).map(|c| Route {
                proxy: c[1].into(),
                rule: c.get(2).map_or("", |m| m.as_str()).into(),
                source: c[3].into(),
                source_detail: c.get(4).map_or("", |m| m.as_str()).into(),
                destination: c[5].into(),
                error: c[6].into(),
            })
        };
        Self {
            tag: tag[1].into(),
            message,
            route,
        }
    }
}
pub fn encode(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(Entry::export)
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn export_file(entries: &[Entry], path: &std::path::Path) -> anyhow::Result<()> {
    use std::io::Write;
    // The file dialog confirms overwrite; the worker also accepts a path for isolated tests.
    let mut file = std::fs::File::create(path)?;
    file.write_all(encode(entries).as_bytes())?;
    file.sync_all()?;
    Ok(())
}
pub struct View {
    pub entries: Vec<Entry>,
    pub query: String,
    /// The status shown, one of STATUSES.
    pub status: &'static str,
    pub following: bool,
    latest: Vec<Entry>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            status: "",
            following: true,
            latest: Vec::new(),
        }
    }
}
impl View {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.latest.clear();
    }
    pub fn accept(&mut self, latest: Vec<Entry>) -> bool {
        if self.latest == latest {
            return false;
        }
        self.entries = if self.following || self.entries.is_empty() || latest.is_empty() {
            latest.clone()
        } else {
            // common/fixed.dart:retainTrimmedHead, using stable receipt IDs.
            let index = self.entries.iter().position(|e| e.id == latest[0].id);
            let head = index.unwrap_or(self.entries.len());
            self.entries[..head]
                .iter()
                .chain(&latest)
                .take(PAUSED_LIMIT)
                .cloned()
                .collect()
        };
        self.latest = latest;
        true
    }
    pub fn resume(&mut self) {
        self.following = true;
        self.entries = self.latest.clone();
    }
    /// Rows are displayed newest first, but the retained feed is in receipt
    /// order. Resolve the row ID in that feed even when paused or filtered.
    pub fn entry(&self, key: &str) -> Option<&Entry> {
        let id = key.parse::<u64>().ok()?;
        let index = self.entries.binary_search_by_key(&id, |e| e.id).ok()?;
        self.entries.get(index)
    }
    pub fn visible(&self) -> Vec<&Entry> {
        let query = self.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        self.entries
            .iter()
            .filter(|entry| {
                (self.status.is_empty() || entry.level == self.status)
                    && terms.iter().all(|t| entry.search_text.contains(t))
            })
            .collect()
    }
    /// ConditionFilterController.countOf: each status over the records kept,
    /// whatever the search.
    pub fn counts(&self) -> [(&'static str, usize); 5] {
        STATUSES.map(|status| {
            let count = if status.is_empty() {
                self.entries.len()
            } else {
                self.entries.iter().filter(|e| e.level == status).count()
            };
            (status, count)
        })
    }
    pub fn pick(&mut self, status: &str) {
        if let Some(status) = STATUSES.iter().find(|s| **s == status) {
            self.status = status;
        }
    }
}
/// logs.dart _logColumns.
pub const COLUMNS: [(&str, &str, Option<f64>); 4] = [
    ("time", "时间", Some(100.0)),
    ("level", "日志等级", Some(104.0)),
    ("source", "来源", Some(152.0)),
    ("content", "内容", None),
];
pub const COLUMN_MIN: f64 = 48.0;
/// prism table_layout.dart tableColumnWidths: the dragged or set widths, the
/// content taking the rest; past the window everything scales to fit.
pub fn column_widths(width: f64, overrides: &BTreeMap<String, f64>) -> [f64; 4] {
    let sized = COLUMNS.map(|(id, _, size)| overrides.get(id).copied().or(size));
    let fixed: f64 = sized.iter().flatten().sum();
    let flexible = sized.iter().filter(|s| s.is_none()).count();
    let free = width - fixed;
    if overrides.is_empty() || (flexible > 0 && free >= flexible as f64 * COLUMN_MIN) {
        let share = free.max(0.0) / flexible.max(1) as f64;
        return sized.map(|s| s.unwrap_or(share));
    }
    let natural = sized.map(|s| s.unwrap_or(COLUMN_MIN));
    let total: f64 = natural.iter().sum();
    natural.map(|s| s * width / total)
}
/// table_layout.dart resizedTableColumns: a boundary dragged right takes from
/// the columns after it down to their least, dragged left gives to the next.
pub fn resize_columns(
    widths: [f64; 4],
    overrides: &BTreeMap<String, f64>,
    boundary: usize,
    delta: f64,
) -> BTreeMap<String, f64> {
    let mut resized = widths;
    if boundary + 1 < resized.len() && delta.is_finite() {
        if delta > 0.0 {
            let mut rest = delta;
            for size in resized.iter_mut().skip(boundary + 1) {
                if rest <= 0.0 {
                    break;
                }
                let taken = rest.min((*size - COLUMN_MIN).max(0.0));
                *size -= taken;
                rest -= taken;
            }
            resized[boundary] += delta - rest;
        } else {
            let given = (-delta).min((resized[boundary] - COLUMN_MIN).max(0.0));
            resized[boundary] -= given;
            resized[boundary + 1] += given;
        }
    }
    let mut next = overrides.clone();
    for (index, (id, _, _)) in COLUMNS.iter().enumerate() {
        if resized[index] != widths[index] {
            next.insert((*id).into(), resized[index]);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concord_routes_and_failures_keep_the_original_message() {
        let line = "[TCP] concord(resolver) --> dns.example:443 match Domain(example) using Group[Node]";
        let entry = Entry::new(1, line);
        assert_eq!(entry.payload, line);
        assert_eq!(entry.source(), "resolver");
        let route = entry.parsed.route.unwrap();
        assert_eq!(route.source, "concord");
        assert_eq!(route.destination, "dns.example:443");
        assert_eq!(route.rule, "Domain(example)");
        assert_eq!(route.proxy, "Group[Node]");
        let dial = Entry::new(2, "[error] [UDP] dial DIRECT concord --> dns.example:53 error: timeout\nretry");
        assert_eq!(dial.source(), "UDP");
        let route = dial.parsed.route.unwrap();
        assert_eq!(route.source, "concord");
        assert_eq!(route.error, "timeout\nretry");
        assert_eq!(route.proxy, "DIRECT");
        assert!(route.rule.is_empty());
        assert!(Payload::parse("[TCP] concordX --> a:80 using DIRECT").route.is_none());
    }

    #[test]
    fn paused_lookup_retains_full_date_across_midnight_and_expires_on_resume() {
        let mut view = View::default();
        let mut before = Entry::new(8, "[warning] before");
        before.time = "2026-12-18 23:59:59".into();
        let mut after = Entry::new(9, "[info] after");
        after.time = "2026-12-19 00:00:01".into();
        view.accept(vec![before, after.clone()]);
        view.following = false;
        view.accept(vec![after]);
        view.pick("warning");
        let key = view.visible()[0].id.to_string();
        assert_eq!(view.entry(&key).unwrap().time, "2026-12-18 23:59:59");
        assert_eq!(view.entry("9").unwrap().time_of_day(), "00:00:01");
        assert!(view.entry("invalid").is_none());
        view.resume();
        assert!(view.entry(&key).is_none());
    }

    #[test]
    fn hint_fraction_uses_filtered_feed_order_and_handles_empty_single_and_bounds() {
        assert_eq!(hint_index(0, 0.5), None);
        assert_eq!(hint_index(1, 1.0), Some(0));
        assert_eq!(hint_index(5, -2.0), Some(0));
        assert_eq!(hint_index(5, 0.5), Some(2));
        assert_eq!(hint_index(5, 4.0), Some(4));
        assert_eq!(hint_index(5, f32::NAN), Some(0));
        let mut view = View::default();
        view.accept(vec![
            Entry::new(1, "[info] first"),
            Entry::new(2, "[error] middle"),
            Entry::new(3, "[info] last"),
        ]);
        view.pick("info");
        let visible = view.visible();
        assert_eq!(visible[hint_index(visible.len(), 1.0).unwrap()].id, 3);
    }
    fn records(first: u64, last: u64) -> Vec<Entry> {
        (first..=last)
            .map(|id| {
                Entry::new(
                    id,
                    &format!("[{}] row-{id}", if id == 1 { "warning" } else { "info" }),
                )
            })
            .collect()
    }
    #[test]
    fn paused_feed_retains_trimmed_head_and_resumes_only_latest_without_resetting_filters() {
        let mut view = View::default();
        assert!(view.following);
        view.accept(records(1, 5000));
        view.following = false;
        let latest = records(2, 5001);
        assert!(view.accept(latest.clone()));
        assert_eq!(view.entries.len(), 5001);
        assert_eq!(view.entries.first().unwrap().id, 1);
        assert!(!view.accept(latest));
        assert!(!view.following);
        view.pick("warning");
        view.query = "ROW-1".into();
        assert_eq!(view.visible()[0].id, 1);
        view.resume();
        assert!(view.following);
        assert_eq!(view.entries.len(), 5000);
        assert_eq!(view.entries.first().unwrap().id, 2);
        assert_eq!(view.entries.last().unwrap().id, 5001);
        assert!(view.visible().is_empty());
        assert_eq!(view.query, "ROW-1");
        assert_eq!(view.status, "warning");
        assert_eq!(view.counts()[2], ("warning", 0));
    }
    #[test]
    fn paused_feed_disjoint_batches_keep_oldest_ten_thousand_and_clear_is_not_undone() {
        let mut view = View::default();
        view.accept(records(1, 5000));
        view.following = false;
        view.accept(records(5001, 10000));
        assert_eq!(view.entries.len(), PAUSED_LIMIT);
        view.accept(records(10001, 15000));
        assert_eq!(view.entries.len(), PAUSED_LIMIT);
        assert_eq!(view.entries.first().unwrap().id, 1);
        assert_eq!(view.entries.last().unwrap().id, 10000);
        view.resume();
        assert_eq!(view.entries.first().unwrap().id, 10001);
        assert_eq!(view.entries.last().unwrap().id, 15000);
        view.following = false;
        view.accept(Vec::new());
        assert!(view.entries.is_empty());
        assert!(!view.following);
        view.resume();
        assert!(view.entries.is_empty());
        assert!(view.following);
    }
    #[test]
    fn routes_match_upstream_ipv6_process_no_match_and_dial_fallbacks() {
        let p=Payload::parse("[TCP] [::1]:123(chrome.exe) --> example.test:443 match DomainSuffix(test) using Proxy[node]");
        let r = p.route.unwrap();
        assert_eq!(p.tag, "TCP");
        assert_eq!(r.source, "[::1]:123");
        assert_eq!(r.source_detail, "chrome.exe");
        assert_eq!(r.rule, "DomainSuffix(test)");
        assert_eq!(r.proxy, "Proxy[node]");
        let r =
            Payload::parse("[UDP] mihomo --> example.test:53 doesn't match any rule using DIRECT")
                .route
                .unwrap();
        assert_eq!(r.rule, "doesn't match any rule");
        let r=Payload::parse("[TCP] dial DIRECT (match GeoIP(cn)) 127.0.0.1:12(app.exe) --> example.test:443 error: refused\nretry failed").route.unwrap();
        assert_eq!(r.error, "refused\nretry failed");
        assert_eq!(r.rule, "GeoIP(cn)");
        assert!(Payload::parse("[DNS] unknown future wording")
            .route
            .is_none());
        assert_eq!(Payload::parse("plain message").message, "plain message");
    }
    #[test]
    fn search_requires_all_terms_and_a_status_keeps_one_level() {
        let mut v = View {
            entries: vec![
                Entry::new(1, "[info] Example HOST"),
                Entry::new(2, "[error] Example refused"),
                Entry::new(3, "[warning] other"),
            ],
            ..Default::default()
        };
        v.query = "EXAMPLE info".into();
        assert_eq!(v.visible().iter().map(|e| e.id).collect::<Vec<_>>(), [1]);
        v.query = "example".into();
        assert_eq!(v.visible().len(), 2);
        v.pick("error");
        assert_eq!(v.visible().iter().map(|e| e.id).collect::<Vec<_>>(), [2]);
        v.pick("silent");
        assert_eq!(v.status, "error");
        // Counted over every record kept, whatever the search.
        assert_eq!(
            v.counts(),
            [("", 3), ("error", 1), ("warning", 1), ("info", 1), ("debug", 0)]
        );
        v.pick("");
        assert_eq!(v.visible().len(), 2);
    }
    #[test]
    fn rows_show_the_time_of_day_the_app_and_copy_as_upstream() {
        let mut e = Entry::new(1, "[warning] [TCP] 127.0.0.1:1(app.exe) --> example.test:443 match Match using DIRECT");
        e.time = "2026-12-18 09:10:11".into();
        assert_eq!(e.time_of_day(), "09:10:11");
        assert_eq!(e.source(), "app.exe");
        assert_eq!(e.copy_text(), "2026-12-18 09:10:11 [warning] [TCP] 127.0.0.1:1(app.exe) --> example.test:443 match Match using DIRECT");
        assert_eq!(Entry::new(2, "[info] [DNS] resolved").source(), "DNS");
        assert_eq!(Entry::new(3, "[info] plain").source(), "");
    }
    #[test]
    fn columns_follow_prism_table_layout() {
        let none = BTreeMap::new();
        assert_eq!(column_widths(800.0, &none), [100.0, 104.0, 152.0, 444.0]);
        // The window below the fixed widths: the content has none left.
        assert_eq!(column_widths(300.0, &none), [100.0, 104.0, 152.0, 0.0]);
        let widths = column_widths(800.0, &none);
        let dragged = resize_columns(widths, &none, 0, 30.0);
        assert_eq!(dragged, BTreeMap::from([("time".into(), 130.0), ("level".into(), 74.0)]));
        // Past the next column's least it takes from the ones after.
        let dragged = resize_columns(widths, &none, 0, 100.0);
        assert_eq!(dragged["level"], COLUMN_MIN);
        assert_eq!(dragged["source"], 108.0);
        assert_eq!(dragged["time"], 200.0);
        let back = resize_columns(widths, &none, 2, -500.0);
        assert_eq!(back["source"], COLUMN_MIN);
        assert_eq!(back["content"], 548.0);
        // Dragged widths past the window scale down together.
        let wide = BTreeMap::from([("source".into(), 600.0)]);
        let scaled = column_widths(400.0, &wide);
        assert!((scaled.iter().sum::<f64>() - 400.0).abs() < 1e-9);
        assert!((scaled[2] / scaled[0] - 6.0).abs() < 1e-9);
    }
    #[test]
    fn export_preserves_full_payload_time_order_and_is_independent_of_filters() {
        let mut v = View {
            entries: vec![
                Entry::new(1, "[info] 第一条\nsecond line"),
                Entry::new(2, "[error] hidden"),
            ],
            query: "第一条".into(),
            ..Default::default()
        };
        v.entries[0].time = "2026-11-09 13:00:00".into();
        assert_eq!(v.visible().len(), 1);
        let output = encode(&v.entries);
        assert!(output.starts_with("Log(logLevel: LogLevel.info, payload: 第一条\nsecond line, dateTime: 2026-11-09 13:00:00)\n"));
        assert!(output.contains("payload: hidden"));
        let path =
            std::env::temp_dir().join(format!("flclash-log-export-{}.txt", std::process::id()));
        export_file(&v.entries, &path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), output);
        std::fs::remove_file(path).unwrap();
    }
}
