//! UI adapter for upstream record models; controller/network I/O stays in worker.rs.
use crate::{
    request_view::{self as view, Preferences, State},
    requests::Record,
    AppWindow, FlagIcons, RequestChip, RequestColumn, RequestDisplay, RequestRoute,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
#[derive(Debug)]
pub enum Effect {
    Navigate(i32),
    Save(Preferences),
    Copy(String),
    Close(String),
    CloseAll,
}
pub struct Controller {
    pub state: State,
    page: i32,
    columns: Vec<view::Column>,
    cache: HashMap<String, RequestDisplay>,
    sink: Rc<dyn Fn(Effect)>,
    measurements: HashMap<(String, bool), f64>,
    pending_detail: Option<String>,
    resize_start: Option<(Vec<view::Column>, std::collections::BTreeMap<String, f64>)>,
}
pub fn install(
    window: &AppWindow,
    prefs: Preferences,
    sink: impl Fn(Effect) + 'static,
) -> Rc<RefCell<Controller>> {
    let mut state = State::new();
    state.prefs = prefs;
    let controller = Rc::new(RefCell::new(Controller {
        state,
        page: 3,
        columns: Vec::new(),
        cache: HashMap::new(),
        sink: Rc::new(sink),
        measurements: HashMap::new(),
        pending_detail: None,
        resize_start: None,
    }));
    let weak = window.as_weak();
    let c = controller.clone();
    window.on_request_event(move |kind, a, b, n| {
        if let Some(w) = weak.upgrade() {
            if let Ok(mut c) = c.try_borrow_mut() {
                c.event(&w, kind.as_str(), a.as_str(), b.as_str(), n as f64);
            }
        }
    });
    controller
}
fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}
impl Controller {
    pub fn navigate(&mut self, w: &AppWindow, page: i32) -> i32 {
        if page == 3 || page == 15 {
            self.page = page;
            self.state.recent = page == 15;
            self.state.query.clear();
            self.state.filters.clear();
            self.state.records.clear();
            self.state.latest.clear();
            self.state.following = true;
            w.set_request_query("".into());
            w.set_request_search_open(false);
            w.set_request_scroll_y(0.0);
            self.render(w);
        }
        page
    }
    pub fn preferences(&mut self, w: &AppWindow, prefs: Preferences) {
        w.set_request_table_style(prefs.table());
        self.state.prefs = prefs;
        if w.get_page() == 3 || w.get_page() == 15 {
            self.render(w);
        }
    }
    pub fn accept(&mut self, w: &AppWindow, page: i32, records: Vec<Record>) {
        if page != w.get_page() || !(page == 3 || page == 15) {
            return;
        }
        self.page = page;
        self.state.recent = page == 15;
        self.state.accept(records);
        self.render(w);
        if let Some(id) = self.pending_detail.take() {
            self.event(w, "detail", &id, "", 0.0);
        }
    }
    fn save(&self) {
        (self.sink)(Effect::Save(self.state.prefs.clone()));
    }
    /// RequestsViewPropsExt.filtersOf.
    pub fn filters_of(&self, segment: &str) -> view::RecordFilterProps {
        self.state.prefs.filters.get(segment).cloned().unwrap_or_default()
    }
    /// rememberFilters: what moved in a segment's filters is kept.
    pub fn remember(&mut self, segment: &str, previous: &view::RecordFilterProps, next: &view::RecordFilterProps) {
        let kept = self.filters_of(segment).changed(previous, next);
        if self.state.prefs.filters.get(segment) != Some(&kept) {
            self.state.prefs.filters.insert(segment.into(), kept);
            self.save();
        }
    }
    /// _pickSegment: the segment the page opens on next.
    pub fn remember_segment(&mut self, segment: &str) {
        if self.state.prefs.segment != segment {
            self.state.prefs.segment = segment.into();
            self.save();
        }
    }
    fn record(&self, id: &str) -> Option<Record> {
        self.state
            .records
            .iter()
            .find(|r| view::text(&r.data, "id") == id)
            .cloned()
    }
    fn event(&mut self, w: &AppWindow, kind: &str, a: &str, b: &str, n: f64) {
        match kind {
            "metrics" => {}
            "search" => {
                self.state.query = a.into();
                w.set_request_scroll_y(0.0);
            }
            "feed" | "open-feed" => {
                self.page = if a == "recent" { 15 } else { 3 };
                self.pending_detail = if b.is_empty() { None } else { Some(b.into()) };
                self.state.recent = self.page == 15;
                if kind == "feed" {
                    self.state.prefs.recent = self.page == 15;
                    self.save();
                }
                self.state.records.clear();
                self.state.latest.clear();
                self.state.filters.clear();
                self.state.query.clear();
                self.state.following = true;
                w.set_request_scroll_y(0.0);
                w.set_request_query("".into());
                w.set_request_search_open(false);
                w.set_page(self.page);
                (self.sink)(Effect::Navigate(self.page));
            }
            "filter" => {
                self.state.toggle(a, b);
                w.set_request_scroll_y(0.0);
            }
            "add-filter" => {
                let f = view::Filter {
                    kind: a.into(),
                    value: b.into(),
                };
                if !self.state.filters.contains(&f) {
                    self.state.filters.push(f);
                }
                w.set_request_scroll_y(0.0);
            }
            "cell-filter" => {
                if let Some(r) = self.record(a) {
                    let (kind, value) = if b == "exit" {
                        (
                            "proxy",
                            view::chains(&r.data).first().cloned().unwrap_or_default(),
                        )
                    } else {
                        ("rule", view::text(&r.data, "rule").into())
                    };
                    if !value.is_empty() {
                        let filter = view::Filter {
                            kind: kind.into(),
                            value,
                        };
                        if !self.state.filters.contains(&filter) {
                            self.state.filters.push(filter);
                        }
                    }
                }
            }
            // The page's style switch: back on the list, the recent feed
            // folds into the one connections list.
            "style" => {
                self.state.prefs.style = if a == "表格" { "表格".into() } else { "列表".into() };
                w.set_request_table_style(self.state.prefs.table());
                self.save();
                if !self.state.prefs.table() && self.page == 15 {
                    self.page = 3;
                    self.state.recent = false;
                    w.set_page(3);
                    (self.sink)(Effect::Navigate(3));
                }
                w.set_request_scroll_y(0.0);
            }
            "group" => {
                self.state.prefs.grouping = a.into();
                self.state.collapsed.clear();
                self.save();
                w.set_request_scroll_y(0.0);
            }
            "sort" => {
                self.state.toggle_sort(a, &self.columns);
            }
            "resize-start" => {
                self.resize_start = Some((
                    self.columns.clone(),
                    self.state
                        .prefs
                        .widths
                        .get(self.feed())
                        .cloned()
                        .unwrap_or_default(),
                ));
                return;
            }
            "resize-live" => {
                if let Some((cols, saved)) = &self.resize_start {
                    let mut saved = saved.clone();
                    if let Some(index) = cols.iter().position(|c| c.id == a) {
                        view::resize(cols, &mut saved, index, n);
                        let feed = self.feed().to_owned();
                        self.state.prefs.widths.insert(feed, saved);
                    }
                }
            }
            "resize-end" => {
                self.resize_start = None;
                self.save();
            }
            "resize" => {
                let feed = self.feed().to_owned();
                if let Some(index) = self.columns.iter().position(|c| c.id == a) {
                    view::resize(
                        &self.columns,
                        self.state.prefs.widths.entry(feed).or_default(),
                        index,
                        n,
                    );
                    self.save();
                }
            }
            "reset-widths" => {
                let feed = self.feed().to_owned();
                self.state.prefs.widths.remove(&feed);
                self.save();
            }
            "collapse" => {
                if !self.state.collapsed.remove(a) {
                    self.state.collapsed.insert(a.into());
                }
            }
            "scroll" => {
                if self.page == 15 {
                    self.state.following = n >= -1.0;
                    w.set_request_following(self.state.following);
                }
                return;
            }
            "resume" => {
                self.state.resume();
                w.set_request_scroll_y(0.0);
            }
            "detail" => {
                if let Some(r) = self.record(a) {
                    w.set_request_overview(overview(&r).into());
                    w.invoke_show_request_detail();
                }
                return;
            }
            "copy-host" | "copy-destination" => {
                if let Some(r) = self.record(a) {
                    let m = &r.data["metadata"];
                    let value = if kind == "copy-host" {
                        view::text(m, "host").to_owned()
                    } else {
                        view::endpoint(view::text(m, "destinationIP"), &m["destinationPort"])
                    };
                    if !value.is_empty() {
                        (self.sink)(Effect::Copy(value));
                    }
                }
                return;
            }
            "close" => {
                if self.page == 3 {
                    (self.sink)(Effect::Close(a.into()));
                }
                return;
            }
            "close-all" => {
                if self.page == 3 {
                    (self.sink)(Effect::CloseAll);
                }
                return;
            }
            _ => return,
        }
        self.render(w);
    }
    fn feed(&self) -> &str {
        if self.page == 15 {
            "recent"
        } else {
            "live"
        }
    }
    pub fn render(&mut self, w: &AppWindow) {
        if w.get_page() != 3 && w.get_page() != 15 {
            return;
        }
        let width =
            (w.window().size().width as f64 / w.window().scale_factor() as f64 - 252.0).max(1.0);
        w.set_request_table(width >= 720.0);
        let recent = self.page == 15;
        let saved = self
            .state
            .prefs
            .widths
            .get(self.feed())
            .cloned()
            .unwrap_or_default();
        self.columns = view::columns(width, recent, &saved);
        let cols = self
            .columns
            .iter()
            .map(|c| RequestColumn {
                id: c.id.into(),
                label: c.label.into(),
                left: c.x as f32,
                size: c.size as f32,
                numeric: c.numeric,
                mark: self
                    .state
                    .sort()
                    .as_ref()
                    .filter(|(id, _)| id == c.id)
                    .map(|(_, d)| if *d { " ↓" } else { " ↑" })
                    .unwrap_or("")
                    .into(),
            })
            .collect();
        w.set_request_columns(crate::ui_models::sync(&w.get_request_columns(), cols));
        let mut offered = view::offered(&self.state.records, &self.state.filters);
        offered.extend(
            self.state
                .filters
                .iter()
                .filter(|f| f.kind == "app" || f.kind == "proxy")
                .cloned(),
        );
        w.set_request_chips(crate::ui_models::sync(
            &w.get_request_chips(),
            offered
                .into_iter()
                .map(|f| RequestChip {
                    label: if f.kind == "network" {
                        f.value.to_uppercase()
                    } else {
                        f.value.clone()
                    }
                    .into(),
                    selected: self.state.filters.contains(&f),
                    kind: f.kind.into(),
                    value: f.value.into(),
                })
                .collect(),
        ));
        let old = w.get_request_display();
        let scroll = w.get_request_scroll_y();
        let mut old_y = 0.0;
        let mut anchor = None;
        for row in old.iter() {
            if old_y + row.extent > -scroll {
                anchor = Some((row.id.to_string(), -scroll - old_y));
                break;
            }
            old_y += row.extent;
        }
        let mut rows = Vec::new();
        let mut next_cache = HashMap::new();
        let mut index = 0;
        for (key, records) in self.state.visible(&self.columns) {
            let grouped = !self.state.prefs.grouping.is_empty();
            let collapsed = self.state.collapsed.contains(&key);
            if grouped {
                rows.push(RequestDisplay {
                    group: true,
                    group_key: key.clone().into(),
                    group_label: if key.is_empty() {
                        "未知".into()
                    } else {
                        key.clone().into()
                    },
                    count: records.len() as i32,
                    collapsed,
                    extent: 40.0,
                    id: format!("group:{key}").into(),
                    ..Default::default()
                });
            }
            if collapsed {
                continue;
            }
            for r in records {
                let id = view::text(&r.data, "id").to_owned();
                let prior = self.cache.get(&id);
                let cells: Vec<slint::SharedString> = self
                    .columns
                    .iter()
                    .map(|c| view::cell(&r, c.id).into())
                    .collect();
                let cells = prior
                    .map(|p| crate::ui_models::sync(&p.cells, cells.clone()))
                    .unwrap_or_else(|| model(cells));
                let (route, rh) = route(w, &r, width - 32.0, &mut self.measurements);
                let route = prior
                    .map(|p| crate::ui_models::sync(&p.route, route.clone()))
                    .unwrap_or_else(|| model(route));
                let m = &r.data["metadata"];
                let row = RequestDisplay {
                    exit_size: view::chains(&r.data)
                        .first()
                        .map(|s| (label_width(w, s, true, &mut self.measurements) + 14.0) as f32)
                        .unwrap_or(0.0),
                    has_host: !view::text(m, "host").is_empty(),
                    has_destination: !view::text(m, "destinationIP").is_empty(),
                    id: id.clone().into(),
                    cells,
                    age: view::age(&r.data, recent).into(),
                    protocol: view::text(m, "network").to_uppercase().into(),
                    target: view::target(&r.data).into(),
                    destination: if view::text(m, "host").is_empty() {
                        ""
                    } else {
                        view::text(m, "destinationIP")
                    }
                    .into(),
                    source: format!(
                        "{}  ·  {}",
                        view::progress(&r.data),
                        view::endpoint(view::text(m, "sourceIP"), &m["sourcePort"])
                    )
                    .into(),
                    rule: view::rule(&r.data).into(),
                    up: format!("{}/s", crate::api::bytes(r.up)).into(),
                    down: format!("{}/s", crate::api::bytes(r.down)).into(),
                    mitm: m["mitm"].as_bool() == Some(true),
                    route,
                    route_height: rh,
                    extent: if width >= 720.0 { 36.0 } else { rh + 88.0 },
                    striped: index % 2 == 1,
                    ..Default::default()
                };
                next_cache.insert(id, row.clone());
                rows.push(row);
                index += 1;
            }
        }
        let mut position = 0.0;
        for row in &mut rows {
            row.position = position;
            position += row.extent;
        }
        let mut y = 0.0;
        let mut desired = None;
        if recent && !self.state.following {
            if let Some((id, offset)) = anchor {
                for row in &rows {
                    if row.id.as_str() == id {
                        desired = Some(-(y + offset));
                        break;
                    }
                    y += row.extent;
                }
            }
        }
        self.cache = next_cache;
        w.set_request_display(crate::ui_models::sync(&old, rows));
        w.set_request_grouping(self.state.prefs.grouping.clone().into());
        w.set_request_following(self.state.following);
        if let Some(y) = desired {
            w.set_request_scroll_y(y);
        }
    }
}
fn label_width(
    w: &AppWindow,
    label: &str,
    bold: bool,
    measurements: &mut HashMap<(String, bool), f64>,
) -> f64 {
    let flags = w.global::<FlagIcons>();
    let plain = flags.invoke_label(label.into());
    let has_icon = flags.invoke_present(label.into());
    *measurements
        .entry((plain.to_string(), bold))
        .or_insert_with(|| w.invoke_measure_request_label(plain, bold) as f64)
        + if has_icon { 25.0 } else { 0.0 }
}
fn route(
    w: &AppWindow,
    r: &Record,
    width: f64,
    measurements: &mut HashMap<(String, bool), f64>,
) -> (Vec<RequestRoute>, f32) {
    if measurements.len() > 4096 {
        measurements.clear();
    }
    let mut x = 0.0;
    let mut y = 0.0;
    let mut out = Vec::new();
    let mut items = vec![(
        "rule",
        view::text(&r.data, "rule").to_owned(),
        view::rule(&r.data),
    )];
    items.extend(
        view::chains(&r.data)
            .into_iter()
            .rev()
            .map(|s| ("proxy", s.clone(), s)),
    );
    for (kind, value, label) in items {
        if label.is_empty() {
            continue;
        }
        let bold = kind != "rule";
        let measured = label_width(w, &label, bold, measurements);
        let size = (measured + if bold { 14.0 } else { 0.0 })
            .min((width - if bold { 16.0 } else { 0.0 }).max(1.0));
        if x + size > width && x > 0.0 {
            x = if bold { 16.0 } else { 0.0 };
            y += 24.0;
        }
        out.push(RequestRoute {
            kind: kind.into(),
            value: value.into(),
            label: label.into(),
            left: x as f32,
            top: y as f32,
            size: size as f32,
        });
        x += size + 24.0;
    }
    let height = if out.is_empty() { 0.0 } else { y + 26.0 };
    (out, height as f32)
}
fn overview(r: &Record) -> String {
    let c = &r.data;
    let m = &c["metadata"];
    let mut rows = vec![
        ("创建时间", view::age(c, true)),
        ("网络", view::text(m, "network").to_uppercase()),
        ("进程", view::process(c)),
        ("进程路径", view::text(m, "processPath").into()),
        ("规则", view::rule(c)),
        ("上传", crate::api::bytes(c["upload"].as_u64().unwrap_or(0))),
        (
            "下载",
            crate::api::bytes(c["download"].as_u64().unwrap_or(0)),
        ),
        ("主机", view::text(m, "host").into()),
        (
            "来源",
            view::endpoint(view::text(m, "sourceIP"), &m["sourcePort"]),
        ),
        (
            "目标地址",
            view::endpoint(view::text(m, "destinationIP"), &m["destinationPort"]),
        ),
    ];
    for (key, label) in [
        ("destinationGeoIP", "目标地区"),
        ("destinationIPASN", "目标 ASN"),
        ("remoteDestination", "远程目标"),
        ("specialProxy", "指定代理"),
        ("specialRules", "指定规则"),
        ("dnsMode", "DNS 模式"),
    ] {
        let v = &m[key];
        if !v.is_null() {
            rows.push((
                label,
                if let Some(s) = v.as_str() {
                    s.into()
                } else if let Some(items) = v.as_array() {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    v.to_string()
                },
            ));
        }
    }
    rows.push((
        "代理链",
        view::chains(c)
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" → "),
    ));
    rows.into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}：{v}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}
