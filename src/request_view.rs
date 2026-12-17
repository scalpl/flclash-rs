//! Business rules ported from record_filter.dart, tracker_info_table.dart and Prism table_layout.dart.
use crate::{api::bytes, requests::Record};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet},
};
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preferences {
    /// The page's style (user-authorised, not upstream): "列表" is v0.9.5's
    /// connections list, "表格" v0.9.4's running / recent table.
    pub style: String,
    pub recent: bool,
    pub grouping: String,
    pub widths: BTreeMap<String, BTreeMap<String, f64>>,
    /// RequestsViewProps.segment: the list style's last segment.
    pub segment: String,
    /// RequestsViewProps.filters: each segment's filters as last left.
    pub filters: BTreeMap<String, RecordFilterProps>,
}
/// RecordFilterProps (lib/models/config.dart): a status by its name in the
/// list's own enum, the connections' order, the conditions and the values
/// picked on the facets. The search text is not kept.
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RecordFilterProps {
    pub status: Option<String>,
    pub order: String,
    pub conditions: Vec<ConditionProps>,
    pub facets: Vec<FacetProps>,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ConditionProps {
    pub field: String,
    pub value: String,
    pub excludes: bool,
    /// ConditionMatch: "contains" or "equals".
    #[serde(rename = "match")]
    pub matching: String,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FacetProps {
    /// RecordFacetKind's name.
    pub kind: String,
    pub value: String,
}
impl RecordFilterProps {
    /// The order as saved; anything else keeps time.
    pub fn order(&self) -> &str {
        match self.order.as_str() {
            "total" | "speed" => &self.order,
            _ => "time",
        }
    }
    /// requests_memory.dart _changed: what moved between [previous] and
    /// [next] goes into [self]; the conditions and the picked values change
    /// as one filter.
    pub fn changed(&self, previous: &Self, next: &Self) -> Self {
        let refiltered = previous.conditions != next.conditions || previous.facets != next.facets;
        Self {
            status: if next.status == previous.status { self.status.clone() } else { next.status.clone() },
            order: if next.order == previous.order { self.order.clone() } else { next.order.clone() },
            conditions: if refiltered { next.conditions.clone() } else { self.conditions.clone() },
            facets: if refiltered { next.facets.clone() } else { self.facets.clone() },
        }
    }
}
impl Preferences {
    pub fn table(&self) -> bool {
        self.style == "表格"
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(["", "列表", "表格"].contains(&self.style.as_str()), "无效请求样式");
        anyhow::ensure!(
            ["", "app", "host", "rule", "exit"].contains(&self.grouping.as_str()),
            "无效请求分组"
        );
        anyhow::ensure!(
            self.widths.len() <= 2
                && self.widths.iter().all(|(feed, map)| ["live", "recent"]
                    .contains(&feed.as_str())
                    && map.len() <= 16
                    && map
                        .values()
                        .all(|n| n.is_finite() && *n >= 1.0 && *n <= 10000.0)),
            "无效列宽设置"
        );
        anyhow::ensure!(["", "connections", "http", "dns"].contains(&self.segment.as_str()), "无效请求分段");
        anyhow::ensure!(
            self.filters.len() <= 3
                && self.filters.iter().all(|(segment, f)| ["connections", "http", "dns"].contains(&segment.as_str())
                    && f.status.as_ref().is_none_or(|s| s.len() <= 32)
                    && f.order.len() <= 16
                    && f.conditions.len() <= 64
                    && f.facets.len() <= 64
                    && f.conditions.iter().all(|c| c.field.len() <= 32 && c.value.len() <= 1024 && c.matching.len() <= 16)
                    && f.facets.iter().all(|c| c.kind.len() <= 32 && c.value.len() <= 1024)),
            "无效请求筛选"
        );
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub kind: String,
    pub value: String,
}
#[derive(Clone, Debug)]
pub struct Column {
    pub id: &'static str,
    pub label: &'static str,
    pub fixed: Option<f64>,
    pub flex: f64,
    pub numeric: bool,
    pub descending_first: bool,
    pub size: f64,
    pub x: f64,
}
pub(crate) fn fixed(id: &'static str, label: &'static str, size: f64, numeric: bool) -> Column {
    Column {
        id,
        label,
        fixed: Some(size),
        flex: 0.0,
        numeric,
        descending_first: numeric,
        size: 0.0,
        x: 0.0,
    }
}
pub(crate) fn flex(id: &'static str, label: &'static str, share: f64) -> Column {
    Column {
        id,
        label,
        fixed: None,
        flex: share,
        numeric: false,
        descending_first: false,
        size: 0.0,
        x: 0.0,
    }
}
pub fn columns(width: f64, recent: bool, overrides: &BTreeMap<String, f64>) -> Vec<Column> {
    let wide = width >= 1000.0;
    let detailed = wide && (recent || width >= 1200.0);
    let mut cols = Vec::new();
    if recent {
        let mut c = fixed("time", "时间", 80.0, false);
        c.descending_first = true;
        cols.push(c);
    }
    cols.push(fixed(
        "process",
        "进程",
        if wide { 160.0 } else { 140.0 },
        false,
    ));
    cols.push(flex("target", "目标", if wide { 1.4 } else { 1.3 }));
    if detailed {
        cols.push(fixed("protocol", "协议", 56.0, false));
    }
    if wide || recent {
        cols.push(flex("rule", "规则", 1.0));
    }
    cols.push(fixed("exit", "出口", 120.0, false));
    if !recent {
        cols.push(fixed("downloadSpeed", "下载", 100.0, true));
        cols.push(fixed("uploadSpeed", "上传", 100.0, true));
    }
    if wide {
        cols.push(fixed(
            "download",
            if recent { "下载" } else { "累计下载" },
            if recent { 100.0 } else { 88.0 },
            true,
        ));
        cols.push(fixed(
            "upload",
            if recent { "上传" } else { "累计上传" },
            if recent { 100.0 } else { 88.0 },
            true,
        ));
    } else {
        cols.push(fixed("traffic", "流量", 88.0, true));
    }
    if !recent && detailed {
        cols.push(fixed("duration", "时长", 80.0, true));
    }
    layout(&mut cols, width, overrides);
    cols
}
pub(crate) fn layout(cols: &mut [Column], width: f64, overrides: &BTreeMap<String, f64>) {
    let sizes: Vec<_> = cols
        .iter()
        .map(|c| overrides.get(c.id).copied().or(c.fixed))
        .collect();
    let total_fixed: f64 = sizes.iter().flatten().sum();
    let free = width - 16.0 - total_fixed;
    let flex_count = sizes.iter().filter(|s| s.is_none()).count();
    let flex_sum: f64 = cols
        .iter()
        .zip(&sizes)
        .filter(|(_, s)| s.is_none())
        .map(|(c, _)| c.flex)
        .sum();
    let scale = !(overrides.is_empty() || (flex_count > 0 && free >= flex_count as f64 * 48.0));
    let natural: f64 = sizes.iter().map(|s| s.unwrap_or(48.0)).sum();
    let mut x = 8.0;
    for (c, size) in cols.iter_mut().zip(sizes) {
        c.size = if scale {
            size.unwrap_or(48.0) * (width - 16.0) / natural
        } else {
            size.unwrap_or_else(|| free.max(0.0) * c.flex / flex_sum)
        };
        c.x = x;
        x += c.size;
    }
}
pub fn resize(cols: &[Column], saved: &mut BTreeMap<String, f64>, index: usize, delta: f64) {
    if index + 1 >= cols.len() || !delta.is_finite() {
        return;
    }
    let mut widths: Vec<_> = cols.iter().map(|c| c.size).collect();
    if delta > 0.0 {
        let mut rest = delta;
        for size in widths.iter_mut().skip(index + 1) {
            let take = rest.max(0.0).min((*size - 48.0).max(0.0));
            *size -= take;
            rest -= take;
        }
        widths[index] += delta - rest;
    } else {
        let given = (-delta).min((widths[index] - 48.0).max(0.0));
        widths[index] -= given;
        widths[index + 1] += given;
    }
    for (c, w) in cols.iter().zip(widths) {
        if (c.size - w).abs() > 0.001 {
            saved.insert(c.id.into(), w);
        }
    }
}
pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
pub fn value_text(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
        .unwrap_or_default()
}
pub fn endpoint(ip: &str, port: &Value) -> String {
    if ip.is_empty() {
        return String::new();
    }
    let p = value_text(port);
    if p.is_empty() {
        ip.into()
    } else {
        format!("{ip}:{p}")
    }
}
pub fn target(c: &Value) -> String {
    let m = &c["metadata"];
    let host = text(m, "host");
    if host.is_empty() {
        endpoint(text(m, "destinationIP"), &m["destinationPort"])
    } else {
        endpoint(host, &m["destinationPort"])
    }
}
pub fn process(c: &Value) -> String {
    let m = &c["metadata"];
    let name = text(m, "process");
    if !name.is_empty() {
        name.into()
    } else {
        let p = text(m, "processPath");
        if p.is_empty() {
            String::new()
        } else {
            crate::requests::process_name(p).into()
        }
    }
}
pub fn chains(c: &Value) -> Vec<String> {
    c["chains"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
pub fn rule(c: &Value) -> String {
    let r = text(c, "rule");
    let p = text(c, "rulePayload");
    if p.is_empty() {
        r.into()
    } else {
        format!("{r}({p})")
    }
}
pub fn facet(c: &Value, kind: &str) -> Vec<String> {
    let m = &c["metadata"];
    match kind {
        "network" => vec![text(m, "network").to_lowercase()],
        "rule" => vec![text(c, "rule").into()],
        "mitm" => {
            if m["mitm"].as_bool() == Some(true) {
                vec!["MITM".into()]
            } else {
                vec![]
            }
        }
        "app" => vec![process(c)],
        "proxy" => chains(c),
        _ => vec![],
    }
}
pub fn group_key(c: &Value, key: &str) -> String {
    match key {
        "app" => process(c),
        "host" => {
            let m = &c["metadata"];
            let host = text(m, "host");
            if host.is_empty() {
                text(m, "destinationIP").into()
            } else {
                host.into()
            }
        }
        "rule" => rule(c),
        "exit" => chains(c).first().cloned().unwrap_or_default(),
        _ => String::new(),
    }
}
pub fn search_matches(c: &Value, query: &str) -> bool {
    let m = &c["metadata"];
    let mut fields = Vec::new();
    for key in [
        "network",
        "host",
        "destinationIP",
        "destinationPort",
        "sourceIP",
        "sourcePort",
        "process",
        "processPath",
        "remoteDestination",
        "destinationIPASN",
        "specialProxy",
        "specialRules",
    ] {
        fields.push(value_text(&m[key]));
    }
    fields.extend(
        m["destinationGeoIP"]
            .as_array()
            .into_iter()
            .flatten()
            .map(value_text),
    );
    fields.push(text(c, "rule").into());
    fields.push(text(c, "rulePayload").into());
    fields.extend(chains(c));
    let fields = fields.join("\n").to_lowercase();
    query
        .split_whitespace()
        .all(|word| fields.contains(&word.to_lowercase()))
}
pub fn progress(c: &Value) -> String {
    let p = process(c);
    let uid = c["metadata"]["uid"].as_i64().unwrap_or(0);
    if uid != 0 {
        format!("{p}({uid})").trim().into()
    } else {
        p.trim().into()
    }
}
pub fn filters_match(c: &Value, filters: &[Filter]) -> bool {
    let kinds: HashSet<_> = filters.iter().map(|f| f.kind.as_str()).collect();
    kinds.iter().all(|kind| {
        let values = facet(c, kind);
        filters
            .iter()
            .filter(|f| &f.kind == kind)
            .any(|f| values.contains(&f.value))
    })
}
pub fn offered(records: &[Record], filters: &[Filter]) -> Vec<Filter> {
    let mut result = Vec::new();
    for kind in ["network", "rule", "mitm"] {
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut order = Vec::new();
        for record in records {
            for value in facet(&record.data, kind) {
                if !value.is_empty() {
                    if !counts.contains_key(&value) {
                        order.push(value.clone());
                    }
                    *counts.entry(value).or_default() += 1;
                }
            }
        }
        let mut values: Vec<_> = order
            .into_iter()
            .map(|v| {
                let count = counts[&v];
                (v, count)
            })
            .collect();
        values.sort_by(|a, b| b.1.cmp(&a.1));
        let mut set: HashSet<String> = values.into_iter().take(12).map(|p| p.0).collect();
        set.extend(
            filters
                .iter()
                .filter(|f| f.kind == kind)
                .map(|f| f.value.clone()),
        );
        let mut values: Vec<_> = set.into_iter().collect();
        values.sort_by(|a, b| {
            let rank = |s: &str| {
                if kind == "network" {
                    match s {
                        "tcp" => 0,
                        "udp" => 1,
                        _ => 2,
                    }
                } else {
                    0
                }
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
        });
        result.extend(values.into_iter().map(|value| Filter {
            kind: kind.into(),
            value,
        }));
    }
    result
}
pub fn timestamp(c: &Value) -> i64 {
    chrono::DateTime::parse_from_rfc3339(text(c, "start"))
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}
pub fn seconds(c: &Value) -> u64 {
    let now = chrono::Utc::now().timestamp_millis();
    now.saturating_sub(timestamp(c)).max(0) as u64 / 1000
}
pub fn age(c: &Value, recent: bool) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(text(c, "start")) else {
        return "—".into();
    };
    if recent {
        return t
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
    }
    let s = seconds(c);
    if s < 60 {
        "刚刚".into()
    } else if s < 3600 {
        format!("{} 分钟前", s / 60)
    } else if s < 86400 {
        format!("{} 小时前", s / 3600)
    } else {
        format!("{} 天前", s / 86400)
    }
}
pub fn duration(c: &Value) -> String {
    let s = seconds(c);
    if s < 60 {
        format!("{s} s")
    } else if s < 600 {
        format!("{:.1} min", s as f64 / 60.0)
    } else if s < 3600 {
        format!("{:.0} min", s as f64 / 60.0)
    } else {
        format!("{:.1} h", s as f64 / 3600.0)
    }
}
fn amount(r: &Record, key: &str) -> u64 {
    match key {
        "uploadSpeed" => r.up,
        "downloadSpeed" => r.down,
        "upload" => r.data["upload"].as_u64().unwrap_or(0),
        "download" => r.data["download"].as_u64().unwrap_or(0),
        "duration" => seconds(&r.data),
        _ => r.data["upload"]
            .as_u64()
            .unwrap_or(0)
            .saturating_add(r.data["download"].as_u64().unwrap_or(0)),
    }
}
pub fn cell(r: &Record, id: &str) -> String {
    let c = &r.data;
    match id {
        "time" => crate::dashboard::time(text(c, "start")),
        "process" => progress(c),
        "target" => target(c),
        "protocol" => text(&c["metadata"], "network").to_uppercase(),
        "rule" => {
            let p = text(c, "rulePayload");
            format!(
                "{}{}{}",
                text(c, "rule"),
                if p.is_empty() { "" } else { " " },
                p
            )
        }
        "exit" => chains(c).first().cloned().unwrap_or_default(),
        "duration" => duration(c),
        "uploadSpeed" | "downloadSpeed" => format!("{}/s", bytes(amount(r, id))),
        _ => bytes(amount(r, id)),
    }
}
fn compare(a: &Record, b: &Record, col: &Column) -> Ordering {
    if col.id == "time" {
        timestamp(&a.data).cmp(&timestamp(&b.data))
    } else if col.id == "duration" {
        timestamp(&b.data).cmp(&timestamp(&a.data))
    } else if col.numeric {
        amount(a, col.id).cmp(&amount(b, col.id))
    } else {
        cell(a, col.id)
            .to_lowercase()
            .cmp(&cell(b, col.id).to_lowercase())
    }
}
#[derive(Default)]
pub struct State {
    pub prefs: Preferences,
    pub recent: bool,
    pub filters: Vec<Filter>,
    pub query: String,
    pub records: Vec<Record>,
    pub latest: Vec<Record>,
    pub following: bool,
    pub sort_live: Option<(String, bool)>,
    pub sort_recent: Option<(String, bool)>,
    pub collapsed: HashSet<String>,
}
impl State {
    pub fn new() -> Self {
        Self {
            following: true,
            ..Default::default()
        }
    }
    pub fn accept(&mut self, records: Vec<Record>) {
        self.latest = records;
        if self.recent && !self.following && !self.records.is_empty() && !self.latest.is_empty() {
            let first = text(&self.latest[0].data, "id");
            let index = self
                .records
                .iter()
                .position(|r| text(&r.data, "id") == first)
                .unwrap_or(self.records.len());
            let mut next = self.records[..index].to_vec();
            next.extend(self.latest.clone());
            next.truncate(2000);
            self.records = next;
        } else {
            self.records = self.latest.clone();
        }
    }
    pub fn resume(&mut self) {
        self.following = true;
        self.records = self.latest.clone();
    }
    pub fn toggle(&mut self, kind: &str, value: &str) {
        if let Some(i) = self
            .filters
            .iter()
            .position(|f| f.kind == kind && f.value == value)
        {
            self.filters.remove(i);
        } else {
            self.filters.push(Filter {
                kind: kind.into(),
                value: value.into(),
            });
        }
    }
    pub fn sort(&self) -> &Option<(String, bool)> {
        if self.recent {
            &self.sort_recent
        } else {
            &self.sort_live
        }
    }
    pub fn toggle_sort(&mut self, id: &str, cols: &[Column]) {
        let Some(col) = cols.iter().find(|c| c.id == id) else {
            return;
        };
        let current = if self.recent {
            &mut self.sort_recent
        } else {
            &mut self.sort_live
        };
        *current = match current {
            Some((old, descending)) if old == id => {
                if *descending == col.descending_first {
                    Some((id.into(), !col.descending_first))
                } else {
                    None
                }
            }
            _ => Some((id.into(), col.descending_first)),
        };
    }
    pub fn visible(&self, cols: &[Column]) -> Vec<(String, Vec<Record>)> {
        let mut rows: Vec<_> = self
            .records
            .iter()
            .filter(|r| {
                search_matches(&r.data, &self.query) && filters_match(&r.data, &self.filters)
            })
            .cloned()
            .collect();
        if self.recent {
            rows.reverse();
        }
        if let Some((id, descending)) = self.sort() {
            if let Some(col) = cols.iter().find(|c| c.id == id) {
                rows.sort_by(|a, b| {
                    let order = compare(a, b, col);
                    if *descending {
                        order.reverse()
                    } else {
                        order
                    }
                });
            }
        }
        if self.prefs.grouping.is_empty() {
            return vec![(String::new(), rows)];
        }
        let mut groups: Vec<(String, Vec<Record>)> = Vec::new();
        for row in rows {
            let key = group_key(&row.data, &self.prefs.grouping);
            if let Some((_, items)) = groups.iter_mut().find(|(k, _)| k == &key) {
                items.push(row);
            } else {
                groups.push((key, vec![row]));
            }
        }
        groups
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn record(id: &str, network: &str, rule: &str, proxy: &str) -> Record {
        Record {
            data: json!({"id":id,"start":"2026-11-01T00:00:00Z","upload":10,"download":20,"rule":rule,"rulePayload":"example.invalid","chains":[proxy,"Group → name"],"metadata":{"network":network,"host":"example.invalid","destinationIP":"192.0.2.1","destinationPort":443,"sourceIP":"127.0.0.1","sourcePort":"23456","process":"app.exe","processPath":"C:\\Apps\\app.exe","destinationGeoIP":["EX"],"destinationIPASN":"AS64500","remoteDestination":"remote.invalid"}}),
            up: 0,
            down: 0,
        }
    }
    #[test]
    fn responsive_columns_match_upstream_breakpoints() {
        let saved = BTreeMap::new();
        let ids = |w, r| {
            columns(w, r, &saved)
                .iter()
                .map(|c| c.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(720.0, false),
            vec![
                "process",
                "target",
                "exit",
                "downloadSpeed",
                "uploadSpeed",
                "traffic"
            ]
        );
        assert!(!ids(999.0, false).contains(&"rule"));
        assert!(ids(1000.0, false).contains(&"download"));
        assert!(!ids(1199.0, false).contains(&"protocol"));
        assert!(ids(1200.0, false).contains(&"protocol"));
        assert!(ids(1200.0, false).contains(&"duration"));
        assert!(ids(1000.0, true).contains(&"protocol"));
        assert_eq!(
            ids(720.0, true),
            vec!["time", "process", "target", "rule", "exit", "traffic"]
        );
        for (w, r) in [
            (720.0, false),
            (1000.0, false),
            (1200.0, false),
            (720.0, true),
            (1000.0, true),
        ] {
            let c = columns(w, r, &saved);
            assert!((c.iter().map(|c| c.size).sum::<f64>() - (w - 16.0)).abs() < 0.001);
            assert!(c.iter().all(|c| c.size > 0.0));
        }
    }
    #[test]
    fn resize_borrows_forward_and_saved_widths_fit_smaller_window() {
        let cols = columns(1200.0, false, &BTreeMap::new());
        let mut saved = BTreeMap::new();
        resize(&cols, &mut saved, 0, 1000.0);
        let next = columns(1200.0, false, &saved);
        assert!(next.iter().skip(1).all(|c| c.size >= 48.0 - 0.001));
        assert!((next.iter().map(|c| c.size).sum::<f64>() - 1184.0).abs() < 0.001);
        let narrow = columns(720.0, false, &saved);
        assert!((narrow.iter().map(|c| c.size).sum::<f64>() - 704.0).abs() < 0.001);
        assert!(narrow.iter().all(|c| c.size > 0.0));
    }
    #[test]
    fn same_facet_or_different_facet_and_and_all_search_terms() {
        let a = record("a", "tcp", "DomainSuffix", "JP");
        let b = record("b", "udp", "GeoIP", "DIRECT");
        let mut state = State::new();
        state.records = vec![a.clone(), b.clone()];
        state.toggle("network", "tcp");
        state.toggle("network", "udp");
        assert!(filters_match(&a.data, &state.filters) && filters_match(&b.data, &state.filters));
        state.toggle("rule", "DomainSuffix");
        assert!(filters_match(&a.data, &state.filters));
        assert!(!filters_match(&b.data, &state.filters));
        assert!(search_matches(&a.data, "APP 64500 23456 REMOTE EX"));
        assert!(!search_matches(&a.data, "app absent"));
        let mut private = a.data.clone();
        private["id"] = json!("only-private-id");
        assert!(!search_matches(&private, "only-private-id"));
    }
    #[test]
    fn offered_values_cap_frequent_but_keep_selected_missing_and_order_network() {
        let mut records = vec![
            record("udp", "udp", "Z", "p"),
            record("tcp", "tcp", "A", "p"),
        ];
        records.extend((0..20).map(|i| record(&i.to_string(), "tcp", &format!("R{i:02}"), "p")));
        let selected = vec![Filter {
            kind: "rule".into(),
            value: "Missing".into(),
        }];
        let o = offered(&records, &selected);
        assert_eq!(o[0].value, "tcp");
        assert_eq!(o[1].value, "udp");
        assert_eq!(o.iter().filter(|f| f.kind == "rule").count(), 13);
        assert!(o.contains(&selected[0]));
    }
    #[test]
    fn groups_keep_first_appearance_and_sort_cycles_three_states() {
        let mut a = record("a", "tcp", "Z", "JP");
        let mut b = record("b", "tcp", "A", "DIRECT");
        a.data["download"] = json!(50);
        b.data["download"] = json!(100);
        let mut state = State::new();
        state.records = vec![a, b];
        state.prefs.grouping = "exit".into();
        let cols = columns(1000.0, false, &BTreeMap::new());
        assert_eq!(state.visible(&cols)[0].0, "JP");
        state.toggle_sort("download", &cols);
        assert_eq!(state.visible(&cols)[0].0, "DIRECT");
        state.toggle_sort("download", &cols);
        assert_eq!(state.visible(&cols)[0].0, "JP");
        state.toggle_sort("download", &cols);
        assert!(state.sort().is_none());
        state.toggle_sort("rule", &cols);
        assert_eq!(state.sort().as_ref().unwrap().1, false);
    }
    #[test]
    fn recent_retains_trimmed_head_when_not_following_until_resume() {
        let mut state = State::new();
        state.recent = true;
        let rs = |ids: &[&str]| ids.iter().map(|id| record(id, "tcp", "A", "p")).collect();
        state.accept(rs(&["a", "b", "c"]));
        state.following = false;
        state.accept(rs(&["b", "c", "d"]));
        assert_eq!(
            state
                .records
                .iter()
                .map(|r| text(&r.data, "id"))
                .collect::<Vec<_>>(),
            vec!["a", "b", "c", "d"]
        );
        state.resume();
        assert_eq!(state.records.len(), 3);
        let cols = columns(720.0, true, &BTreeMap::new());
        assert_eq!(text(&state.visible(&cols)[0].1[0].data, "id"), "d");
    }
    #[test]
    fn preferences_validate_and_roundtrip() {
        let mut p = Preferences {
            recent: true,
            grouping: "host".into(),
            ..Default::default()
        };
        p.widths
            .insert("live".into(), BTreeMap::from([("process".into(), 160.0)]));
        p.validate().unwrap();
        let loaded: Preferences =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p, loaded);
        p.widths
            .get_mut("live")
            .unwrap()
            .insert("target".into(), f64::NAN);
        assert!(p.validate().is_err());
        // The style switch: the list unless the table was picked.
        assert!(!Preferences::default().table());
        assert!(Preferences { style: "表格".into(), ..Default::default() }.table());
        assert!(Preferences { style: "卡片".into(), ..Default::default() }.validate().is_err());
        assert!(Preferences {
            grouping: "unknown".into(),
            ..Default::default()
        }
        .validate()
        .is_err());
    }
}
