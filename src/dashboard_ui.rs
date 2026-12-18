//! Dashboard table adapter for upstream connections_table.dart and record_table.dart.
//! Sorts use raw counters/timestamps, widths reuse the request table layout adapter.
use crate::{request_view as view, AppWindow, FeedRow, RequestColumn};
use serde::{Deserialize, Serialize};
use slint::ComponentHandle;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub widths: BTreeMap<String, BTreeMap<String, f64>>,
    /// appSetting.serviceOrder, disabledServices and hideIp.
    pub service_order: Vec<String>,
    pub disabled_services: Vec<String>,
    pub hide_ip: bool,
    /// appSetting.dashboardWidgets: the narrow window's cards.
    pub cards: crate::dashboard_list::Cards,
    /// appSetting.dashboardSlots: the wide window's third row.
    pub slots: crate::dashboard_list::Slots,
    /// appSetting.memoryTrend: the memory card draws the last readings as a
    /// line instead of the app / core split.
    pub memory_trend: bool,
    /// appSetting.statusCardStyle is classic (bloom by default, as v0.9.6's
    /// migration sets it) and statusCardExitAddress is off.
    pub status_classic: bool,
    pub status_no_exit: bool,
}
impl Preferences {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.widths.len() <= 4
                && self
                    .widths
                    .iter()
                    .all(
                        |(id, widths)| ["live", "recent", "dns", "logs"].contains(&id.as_str())
                            && widths.len() <= 8
                            && widths
                                .values()
                                .all(|v| v.is_finite() && *v >= 1.0 && *v <= 10000.0)
                    ),
            "无效仪表盘列宽"
        );
        anyhow::ensure!(
            self.service_order.len() <= 64 && self.disabled_services.len() <= 64,
            "无效服务列表"
        );
        Ok(())
    }
}
fn feed_id(feed: usize) -> &'static str {
    ["live", "recent", "dns"][feed]
}
pub fn columns(feed: usize, width: f64, saved: &BTreeMap<String, f64>) -> Vec<view::Column> {
    use view::{fixed, flex};
    let wide = width >= 880.0;
    let mid = width >= 620.0;
    let mut columns = match feed {
        0 => {
            let mut c = vec![
                fixed("source", "来源", if wide { 160.0 } else { 140.0 }, false),
                flex("target", "目标", if wide { 1.3 } else { 1.0 }),
            ];
            if mid {
                c.push(fixed(
                    "protocol",
                    "协议",
                    if wide { 52.0 } else { 46.0 },
                    false,
                ));
            }
            if wide {
                c.push(flex("rule", "规则", 1.0));
            }
            c.extend([
                fixed("exit", "出口", if wide { 120.0 } else { 100.0 }, false),
                fixed("download", "下载", if wide { 80.0 } else { 70.0 }, true),
                fixed("upload", "上传", if wide { 80.0 } else { 70.0 }, true),
            ]);
            if mid {
                c.push(fixed(
                    "duration",
                    "时长",
                    if wide { 72.0 } else { 64.0 },
                    true,
                ));
            }
            // Native Chinese fonts: keep the existing proportional narrow layout.
            if !mid && saved.is_empty() {
                for (col, share) in c.iter_mut().zip([0.27, 0.27, 0.20, 0.13, 0.13]) {
                    col.fixed = Some((width - 16.0) * share);
                }
            }
            c
        }
        1 => vec![
            fixed("time", "时间", 76.0, false),
            fixed("source", "来源", 140.0, false),
            flex("target", "目标", 1.2),
            flex("rule", "规则", 1.0),
            fixed("exit", "出口", 100.0, false),
            fixed("traffic", "流量", 64.0, true),
        ],
        _ => vec![
            fixed("time", "时间", 76.0, false),
            flex("domain", "域名", 1.3),
            fixed("type", "类型", 60.0, false),
            fixed("initiator", "发起者", 52.0, false),
            flex("result", "结果", 1.0),
            fixed("elapsed", "耗时", 72.0, true),
        ],
    };
    if feed != 0 {
        columns[0].descending_first = true;
    }
    if !mid && feed != 0 && saved.is_empty() {
        let shares = if feed == 1 {
            [0.12, 0.22, 0.25, 0.15, 0.15, 0.11]
        } else {
            [0.12, 0.28, 0.08, 0.10, 0.28, 0.14]
        };
        for (col, share) in columns.iter_mut().zip(shares) {
            col.fixed = Some((width - 16.0) * share);
        }
    }
    view::layout(&mut columns, width, saved);
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorting_uses_raw_counters_stable_ties_and_full_feed_before_limit() {
        let mut rows: Vec<_> = (0..105)
            .map(|n| FeedRow {
                id: n.to_string().into(),
                a: "same.exe".into(),
                download_bytes: if n == 104 {
                    "10000000".into()
                } else {
                    "1024".into()
                },
                d: if n == 104 {
                    "9 MB".into()
                } else {
                    "1 KB".into()
                },
                ..Default::default()
            })
            .collect();
        let cols = columns(0, 900.0, &BTreeMap::new());
        let result = sorted(&rows, 0, &cols, &Some(("download".into(), true)), 100);
        assert_eq!(result.len(), 100);
        assert_eq!(result[0].id, "104");
        assert_eq!(result[1].id, "0");
        assert_eq!(sorted(&rows, 0, &cols, &None, 100)[0].id, "0");
        rows[0].timestamp = "2026-11-08T23:59:00Z".into();
        rows[1].timestamp = "2026-11-09T00:01:00Z".into();
        let recent = columns(1, 900.0, &BTreeMap::new());
        assert_eq!(
            sorted(&rows, 1, &recent, &Some(("time".into(), true)), 100)[0].id,
            "1"
        );
        // Hidden protocol must restore source order, matching RecordSorter.
        rows[0].protocol = "UDP".into();
        rows[1].protocol = "TCP".into();
        assert_eq!(
            sorted(
                &rows,
                0,
                &columns(0, 500.0, &BTreeMap::new()),
                &Some(("protocol".into(), false)),
                100
            )[0]
            .id,
            "0"
        );
    }
    #[test]
    fn widths_fit_responsive_columns_and_preferences_are_bounded() {
        for feed in 0..3 {
            for width in [400.0, 619.0, 620.0, 879.0, 880.0, 1200.0] {
                let mut saved = BTreeMap::new();
                let cols = columns(feed, width, &saved);
                assert!(cols.iter().all(|c| c.size > 0.0));
                assert!((cols.iter().map(|c| c.size).sum::<f64>() - (width - 16.0)).abs() < 0.001);
                view::resize(&cols, &mut saved, 0, 60.0);
                let shrunk = columns(feed, 400.0, &saved);
                assert!((shrunk.iter().map(|c| c.size).sum::<f64>() - 384.0).abs() < 0.001);
            }
        }
        let prefs = Preferences {
            widths: BTreeMap::from([("live".into(), BTreeMap::from([("source".into(), 180.0)]))]),
            ..Default::default()
        };
        prefs.validate().unwrap();
        let decoded: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert_eq!(prefs, decoded);
        let mut bad = prefs;
        bad.widths
            .get_mut("live")
            .unwrap()
            .insert("source".into(), f64::NAN);
        assert!(bad.validate().is_err());
    }
}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Number(i128),
    Text(String),
}
fn key(row: &FeedRow, feed: usize, id: &str) -> Key {
    let number = |s: &str| s.parse::<i128>().unwrap_or(0);
    let stamp = chrono::DateTime::parse_from_rfc3339(&row.timestamp)
        .map(|t| t.timestamp_millis() as i128)
        .unwrap_or(0);
    match id {
        "time" => Key::Number(stamp),
        "duration" => Key::Number(-stamp),
        "download" => Key::Number(number(&row.download_bytes)),
        "upload" => Key::Number(number(&row.upload_bytes)),
        "traffic" => Key::Number(number(&row.download_bytes) + number(&row.upload_bytes)),
        "elapsed" => Key::Number(number(&row.elapsed_millis)),
        _ => Key::Text(
            match (feed, id) {
                (0, "source") => &row.a,
                (0, "target") => &row.b,
                (0, "protocol") => &row.protocol,
                (0, "rule") => &row.rule,
                (0, "exit") => &row.c,
                (1, "source") => &row.b,
                (1, "target") => &row.c,
                (1, "rule") => &row.d,
                (1, "exit") => &row.e,
                (2, "domain") => &row.b,
                (2, "type") => &row.c,
                (2, "initiator") => &row.d,
                (2, "result") => &row.e,
                _ => "",
            }
            .to_lowercase(),
        ),
    }
}
fn sorted(
    rows: &[FeedRow],
    feed: usize,
    cols: &[view::Column],
    sort: &Option<(String, bool)>,
    limit: usize,
) -> Vec<FeedRow> {
    let mut order: Vec<_> = (0..rows.len()).collect();
    if let Some((id, desc)) = sort
        .as_ref()
        .filter(|(id, _)| cols.iter().any(|c| c.id == id))
    {
        let keys: Vec<_> = rows.iter().map(|row| key(row, feed, id)).collect();
        order.sort_by(|a, b| {
            let c = keys[*a].cmp(&keys[*b]);
            if *desc {
                c.reverse()
            } else {
                c
            }
        });
    }
    order
        .into_iter()
        .take(limit)
        .map(|i| rows[i].clone())
        .collect()
}
pub struct Controller {
    pub prefs: Preferences,
    rows: [Vec<FeedRow>; 3],
    widths: [f64; 3],
    sorts: [Option<(String, bool)>; 3],
    drag: Option<(usize, Vec<view::Column>, BTreeMap<String, f64>)>,
    save: Rc<dyn Fn(Preferences)>,
}
pub fn install(
    w: &AppWindow,
    prefs: Preferences,
    save: impl Fn(Preferences) + 'static,
) -> Rc<RefCell<Controller>> {
    let controller = Rc::new(RefCell::new(Controller {
        prefs,
        rows: Default::default(),
        widths: [500.0; 3],
        sorts: Default::default(),
        drag: None,
        save: Rc::new(save),
    }));
    let c = controller.clone();
    let weak = w.as_weak();
    w.on_dashboard_event(move |feed, kind, id, n| {
        if let Some(w) = weak.upgrade() {
            if let Ok(mut c) = c.try_borrow_mut() {
                c.event(&w, feed as usize, &kind, &id, n as f64);
            }
        }
    });
    controller
}
impl Controller {
    pub fn preferences(&mut self, w: &AppWindow, prefs: Preferences) {
        if self.drag.is_none() {
            self.prefs = prefs;
            self.render(w);
        }
    }
    pub fn accept(
        &mut self,
        w: &AppWindow,
        live: Vec<FeedRow>,
        recent: Vec<FeedRow>,
        dns: Option<Vec<FeedRow>>,
    ) {
        let tcp = live
            .iter()
            .filter(|row| row.protocol.eq_ignore_ascii_case("tcp"))
            .count();
        w.set_dashboard_tcp(tcp as i32);
        w.set_dashboard_udp(live.len().saturating_sub(tcp) as i32);
        self.rows[0] = live;
        self.rows[1] = recent;
        if let Some(dns) = dns {
            self.rows[2] = dns;
        }
        self.render(w);
    }
    fn cols(&self, feed: usize) -> Vec<view::Column> {
        columns(
            feed,
            self.widths[feed],
            self.prefs
                .widths
                .get(feed_id(feed))
                .unwrap_or(&BTreeMap::new()),
        )
    }
    pub fn event(&mut self, w: &AppWindow, feed: usize, kind: &str, id: &str, n: f64) {
        if feed > 2 || (w.get_page() == 16 && kind != "metrics") {
            return;
        }
        match kind {
            "metrics" | "feed" => {
                if !n.is_finite() || n < 32.0 {
                    return;
                }
                self.widths[feed] = n;
                if kind == "feed" {
                    self.sorts[feed] = None;
                    self.drag = None;
                }
            }
            "sort" => {
                if let Some(col) = self.cols(feed).iter().find(|c| c.id == id) {
                    let first = col.descending_first;
                    self.sorts[feed] = match &self.sorts[feed] {
                        Some((old, d)) if old == id && *d != first => None,
                        Some((old, _)) if old == id => Some((id.into(), !first)),
                        _ => Some((id.into(), first)),
                    };
                }
            }
            "resize-start" => {
                self.drag = Some((
                    feed,
                    self.cols(feed),
                    self.prefs
                        .widths
                        .get(feed_id(feed))
                        .cloned()
                        .unwrap_or_default(),
                ));
                return;
            }
            "resize-live" => {
                if let Some((f, cols, saved)) = &self.drag {
                    if *f == feed {
                        let mut saved = saved.clone();
                        if let Some(i) = cols.iter().position(|c| c.id == id) {
                            view::resize(cols, &mut saved, i, n);
                            self.prefs.widths.insert(feed_id(feed).into(), saved);
                        }
                    }
                }
            }
            "resize-end" => {
                self.drag = None;
                (self.save)(self.prefs.clone());
            }
            "reset-widths" => {
                self.drag = None;
                self.prefs.widths.remove(feed_id(feed));
                (self.save)(self.prefs.clone());
            }
            _ => return,
        }
        self.render(w);
    }
    fn render(&self, w: &AppWindow) {
        for feed in 0..3 {
            let standalone_dns = feed == 2 && w.get_page() == 16;
            let cols = if standalone_dns {
                columns(feed, self.widths[feed], &BTreeMap::new())
            } else {
                self.cols(feed)
            };
            let sort = if standalone_dns {
                None
            } else {
                self.sorts[feed].clone()
            };
            let columns = cols
                .iter()
                .map(|c| RequestColumn {
                    id: c.id.into(),
                    label: c.label.into(),
                    left: c.x as f32,
                    size: c.size as f32,
                    numeric: c.numeric,
                    mark: sort
                        .as_ref()
                        .filter(|(id, _)| id == c.id)
                        .map(|(_, d)| if *d { " ↓" } else { " ↑" })
                        .unwrap_or("")
                        .into(),
                })
                .collect::<Vec<_>>();
            let rows = sorted(
                &self.rows[feed],
                feed,
                &cols,
                &sort,
                if feed == 2 && w.get_page() == 16 {
                    1000
                } else {
                    100
                },
            );
            match feed {
                0 => {
                    w.set_dashboard_live_columns(crate::ui_models::sync(
                        &w.get_dashboard_live_columns(),
                        columns,
                    ));
                    w.set_dashboard_live(crate::ui_models::sync(&w.get_dashboard_live(), rows));
                }
                1 => {
                    w.set_dashboard_recent_columns(crate::ui_models::sync(
                        &w.get_dashboard_recent_columns(),
                        columns,
                    ));
                    w.set_dashboard_recent(crate::ui_models::sync(&w.get_dashboard_recent(), rows));
                }
                _ => {
                    w.set_dashboard_dns_columns(crate::ui_models::sync(
                        &w.get_dashboard_dns_columns(),
                        columns,
                    ));
                    w.set_dashboard_dns(crate::ui_models::sync(&w.get_dashboard_dns(), rows));
                }
            }
        }
    }
}
