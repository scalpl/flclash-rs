//! Source: models/common.dart, common/log_payload.dart, search.dart and task.dart.
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

pub const LIMIT: usize = 5000;
pub const PAUSED_LIMIT: usize = LIMIT * 2;
pub const LEVELS: [&str; 5] = ["debug", "info", "warning", "error", "silent"];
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
static ROUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^((?:\[[^\]]+\]|[^\s\[\]()]+):\d+|mihomo)(?:\((.*)\))? --> (\S+) (?:(?:match (.+?)|(doesn't match any rule)) )?using (.+)$").unwrap()
});
static DIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)^dial (.+?) (?:\(match (.+?)\) )?((?:\[[^\]]+\]|[^\s\[\]()]+):\d+|mihomo)(?:\((.*)\))? --> (\S+) error: (.+)$").unwrap()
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
    pub levels: HashSet<String>,
    pub following: bool,
    latest: Vec<Entry>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            levels: HashSet::new(),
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
    pub fn visible(&self) -> Vec<&Entry> {
        let query = self.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        self.entries
            .iter()
            .filter(|entry| {
                (self.levels.is_empty() || self.levels.contains(&entry.level))
                    && terms.iter().all(|t| entry.search_text.contains(t))
            })
            .collect()
    }
    pub fn offered(&self) -> Vec<(String, usize, bool)> {
        LEVELS
            .iter()
            .filter_map(|level| {
                let count = self.entries.iter().filter(|e| e.level == *level).count();
                let selected = self.levels.contains(*level);
                (count > 0 || selected).then(|| (level.to_string(), count, selected))
            })
            .collect()
    }
    pub fn toggle(&mut self, level: &str) {
        if LEVELS.contains(&level) && !self.levels.remove(level) {
            self.levels.insert(level.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        view.toggle("info");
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
        view.toggle("warning");
        view.query = "ROW-1".into();
        assert_eq!(view.visible()[0].id, 1);
        view.resume();
        assert!(view.following);
        assert_eq!(view.entries.len(), 5000);
        assert_eq!(view.entries.first().unwrap().id, 2);
        assert_eq!(view.entries.last().unwrap().id, 5001);
        assert!(view.visible().is_empty());
        assert_eq!(view.query, "ROW-1");
        assert!(view.offered().contains(&("warning".into(), 0, true)));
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
    fn search_requires_all_terms_levels_are_or_and_selected_empty_level_survives() {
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
        v.toggle("info");
        v.toggle("error");
        assert_eq!(v.visible().len(), 2);
        v.toggle("info");
        assert_eq!(v.visible()[0].id, 2);
        v.entries.clear();
        assert_eq!(v.offered(), vec![("error".into(), 0, true)]);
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
