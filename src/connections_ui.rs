//! UI adapter for the requests page's connections segment
//! (lib/views/connection/requests.dart). The log lives in the worker; this
//! keeps the page's filters, selection and following, and turns a snapshot
//! of the log into rows under the minute each connection opened in.
use crate::connection_filter::{self as filter, Condition, Field, Filters, Order, Status};
use crate::request_view::RecordFilterProps;
use crate::connection_log::{FailureKind, Tracker};
use crate::{AppWindow, ConnChip, ConnConditionRow, ConnRow, ConnSegment, ConnStatus};
use chrono::{DateTime, Local, Utc};
use slint::{ModelRc, VecModel};
use std::{collections::HashMap, sync::Arc};

pub enum Effect {
    Copy(String),
    Close(String),
}

#[derive(Default)]
pub struct Controller {
    pub filters: Filters,
    trackers: Arc<Vec<Tracker>>,
    context: Arc<crate::connection_log::Context>,
    icons: AppIcons,
    selected: Option<String>,
    /// While the list stands away from the newest, it keeps what it shows.
    following: bool,
    /// The pointer rests on the list: new rows wait, as on upstream's desktop.
    hovered: bool,
    shown: Vec<ConnRow>,
    /// The filters as last remembered, which a change is told against.
    remembered: Option<RecordFilterProps>,
    /// TrackerSamples.rankSpeeds: each connection's speed, smoothed so a
    /// burst does not throw a row ranked by speed up and back.
    rank_speeds: HashMap<String, f64>,
    /// Where each row sat in the last ranking by speed, top first.
    speed_places: HashMap<String, usize>,
}

/// tracker_speed_sampler.dart _rankSmoothing.
const RANK_SMOOTHING: f64 = 0.5;

/// connection_rows_rank.dart _bucketOf: speeds within a doubling rank alike.
fn bucket_of(speed: f64) -> i32 {
    if speed < 1.0 { 0 } else { speed.log2().floor() as i32 + 1 }
}

fn total_of(t: &Tracker) -> u64 {
    t.upload.saturating_add(t.download)
}

fn speed_of(t: &Tracker) -> u64 {
    t.upload_speed.unwrap_or(0).saturating_add(t.download_speed.unwrap_or(0))
}

/// The list's rows in the model it already shows. A new model would make the
/// ListView measure every row by the first one again, a minute's head at half
/// a row's height, and so jump far down at each snapshot or wheel step.
pub fn sync_rows(current: &ModelRc<ConnRow>, mut rows: Vec<ConnRow>) -> ModelRc<ConnRow> {
    use slint::Model;
    let Some(model) = current.as_any().downcast_ref::<VecModel<ConnRow>>() else {
        return ModelRc::new(VecModel::from(rows));
    };
    // A minute's head keeps its place while its count grows.
    let same = |a: &ConnRow, b: &ConnRow| a.id == b.id && a.minute.split("  ").next() == b.minute.split("  ").next();
    let old: Vec<ConnRow> = model.iter().collect();
    let head = old.iter().zip(&rows).take_while(|(a, b)| same(a, b)).count();
    let tail = old[head..].iter().rev().zip(rows[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let (gone, new) = (old.len() - head - tail, rows.len() - head - tail);
    let mut put = |at: usize, was: &ConnRow, row: &mut ConnRow| {
        if was.chips.iter().eq(row.chips.iter()) {
            row.chips = was.chips.clone();
        }
        if was != row {
            model.set_row_data(at, row.clone());
        }
    };
    for i in 0..head + gone.min(new) {
        put(i, &old[i], &mut rows[i]);
    }
    for i in 0..tail {
        let (from, to) = (old.len() - 1 - i, rows.len() - 1 - i);
        put(from, &old[from], &mut rows[to]);
    }
    for i in (new..gone).rev() {
        model.remove(head + i);
    }
    for i in gone..new {
        model.insert(head + i, rows[head + i].clone());
    }
    current.clone()
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// ConnectionFailureKindL10n.
pub fn failure_label(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::Timeout => "超时",
        FailureKind::Refused => "连接被拒绝",
        FailureKind::Unreachable => "不可达",
        FailureKind::Dns => "DNS 解析失败",
        FailureKind::Handshake => "握手失败",
        FailureKind::Other => "其他错误",
    }
}

fn meta<'a>(t: &'a Tracker, key: &str) -> &'a str {
    t.metadata[key].as_str().unwrap_or("")
}

pub fn port(t: &Tracker, key: &str) -> String {
    let v = &t.metadata[key];
    v.as_str().map(str::to_owned).unwrap_or_else(|| v.as_u64().map(|p| p.to_string()).unwrap_or_default())
}

/// trackerEndpointText.
pub fn endpoint(ip: &str, port: &str) -> String {
    if ip.is_empty() {
        String::new()
    } else if port.is_empty() {
        ip.into()
    } else if ip.contains(':') {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    }
}

/// trackerCopyText: the host, or the address without one.
pub fn copy_text(t: &Tracker) -> String {
    let host = meta(t, "host");
    if host.is_empty() { endpoint(meta(t, "destinationIP"), &port(t, "destinationPort")) } else { host.into() }
}

/// trackerDurationText.
pub fn duration_text(seconds: i64) -> String {
    if seconds < 60 {
        return format!("{} s", seconds.max(0));
    }
    let minutes = seconds as f64 / 60.0;
    if minutes < 60.0 {
        return if minutes < 10.0 { format!("{minutes:.1} min") } else { format!("{} min", minutes.round()) };
    }
    format!("{:.1} h", minutes / 60.0)
}

/// trackerLifetimeText: how long a closed one lasted, or the open one's clock.
pub fn lifetime_text(t: &Tracker, now: DateTime<Utc>) -> String {
    if let Some(closed) = t.closed_at {
        return duration_text((closed - t.start).num_seconds());
    }
    let elapsed = (now - t.start).num_seconds().max(0);
    if elapsed < 3600 {
        format!("{}:{:02}", elapsed / 60, elapsed % 60)
    } else {
        format!("{}:{:02}:{:02}", elapsed / 3600, elapsed / 60 % 60, elapsed % 60)
    }
}

/// trackerSummaryText: what 复制摘要 puts on the clipboard, in the language
/// shown.
pub fn summary_text(t: &Tracker, now: DateTime<Utc>) -> String {
    let lifetime = lifetime_text(t, now);
    let mut headline = vec![meta(t, "process").trim().to_string(), t.chains.first().cloned().unwrap_or_default()];
    if t.failure.is_some() {
        headline.extend([crate::i18n::t("失败").into_owned(), lifetime]);
    } else if t.is_active() {
        headline.push(format!("{} {lifetime}", crate::i18n::t("活动")));
    } else {
        headline.push(crate::i18n::t("已关闭").into_owned());
    }
    headline.retain(|part| !part.is_empty());
    let mut lines = vec![filter::title(t), headline.join(" · ")];
    let failure = t.failure.as_ref();
    for (label, value) in [
        ("来源", endpoint(meta(t, "sourceIP"), &port(t, "sourcePort"))),
        ("目标地址", endpoint(meta(t, "destinationIP"), &port(t, "destinationPort"))),
        ("进程路径", meta(t, "processPath").to_string()),
        ("规则", crate::i18n::t(&filter::rule_text(t)).into_owned()),
        ("链路", t.chains.iter().rev().cloned().collect::<Vec<_>>().join(" → ")),
        (failure.map_or("", |f| failure_label(f.kind)), failure.map(|f| f.message.clone()).unwrap_or_default()),
    ] {
        if !value.is_empty() {
            lines.push(format!("{}: {value}", crate::i18n::t(label)));
        }
    }
    lines.join("\n")
}

/// TrackerInfoItem's label line: a failure leads alone, else the node it
/// left by and its lifetime; then the repeats and MITM.
fn chips(t: &Tracker, repeats: usize, now: DateTime<Utc>) -> ModelRc<crate::ConnLabel> {
    let label = |text: String, error: bool| crate::ConnLabel { text: text.into(), error };
    let mut out = Vec::new();
    match &t.failure {
        Some(f) => out.push(label(failure_label(f.kind).into(), true)),
        None => {
            if let Some(node) = t.chains.first().filter(|n| !n.is_empty()) {
                out.push(label(node.clone(), false));
            }
            out.push(label(lifetime_text(t, now), false));
        }
    }
    if repeats > 1 {
        out.push(label(format!("×{repeats}"), false));
    }
    if t.metadata["mitm"].as_bool().unwrap_or(false) {
        out.push(label("MITM".into(), false));
    }
    model(out)
}

/// DateTime.showFull: the scrollbar hint's local time.
pub(crate) fn full_time(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// TrackerAppWell: the first letter of the process, else of the host.
pub(crate) fn well_letter(t: &Tracker) -> String {
    let title = filter::title(t);
    let process = meta(t, "process");
    let name = if process.is_empty() { &title } else { process };
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

/// RelatedConnectionRow: a failure stands alone, else the address, the node
/// and how long it has run.
pub(crate) fn related_row(t: &Tracker, now: DateTime<Utc>) -> ConnRow {
    let label = |text: &str, error: bool| crate::ConnLabel { text: text.into(), error };
    let process = meta(t, "process");
    let (text, chips) = match &t.failure {
        Some(f) => (String::new(), vec![label(failure_label(f.kind), true)]),
        None => {
            let state = crate::i18n::t(if t.is_active() { "活动" } else { "已关闭" });
            let node = t.chains.first().filter(|n| !n.is_empty()).map(|n| label(n, false));
            (
                endpoint(meta(t, "destinationIP"), &port(t, "destinationPort")),
                node.into_iter().chain([label(&format!("{state} {}", lifetime_text(t, now)), false)]).collect(),
            )
        }
    };
    ConnRow {
        id: t.id.as_str().into(),
        letter: well_letter(t).into(),
        title: if process.is_empty() { meta(t, "host") } else { process }.into(),
        text: text.into(),
        chips: model(chips),
        ..Default::default()
    }
}

/// The icon files read so far, by path.
#[derive(Default)]
pub(crate) struct AppIcons {
    files: Arc<crate::connection_log::Context>,
    images: HashMap<String, slint::Image>,
}

impl AppIcons {
    pub fn accept(&mut self, context: Arc<crate::connection_log::Context>) {
        for file in context.icons.values() {
            if !self.images.contains_key(file) {
                if let Ok(image) = slint::Image::load_from_path(std::path::Path::new(file)) {
                    self.images.insert(file.clone(), image);
                }
            }
        }
        self.files = context;
    }

    fn of(&self, t: &Tracker) -> Option<slint::Image> {
        let path = t.metadata["processPath"].as_str()?;
        self.images.get(self.files.icons.get(path)?).cloned()
    }

    pub fn put(&self, t: &Tracker, mut row: ConnRow) -> ConnRow {
        if let Some(image) = self.of(t) {
            row.icon = image;
            row.has_icon = true;
        }
        row
    }
}

/// TrackerInfoHeader: the app, then trackerHeadlineLabels.
fn head_of(t: &Tracker, now: DateTime<Utc>) -> ConnRow {
    let label = |text: String, error: bool| crate::ConnLabel { text: text.into(), error };
    let lifetime = lifetime_text(t, now);
    let mut chips = Vec::new();
    if let Some(node) = t.chains.first().filter(|n| !n.is_empty()) {
        chips.push(label(node.clone(), false));
    }
    if t.failure.is_some() {
        chips.extend([label("失败".into(), true), label(lifetime, false)]);
    } else if t.is_active() {
        chips.push(label(format!("{} {lifetime}", crate::i18n::t("活动")), false));
    } else {
        chips.push(label("已关闭".into(), false));
    }
    ConnRow {
        id: t.id.as_str().into(),
        title: filter::title(t).into(),
        letter: well_letter(t).into(),
        text: meta(t, "process").trim().into(),
        chips: model(chips),
        active: t.is_active(),
        ..Default::default()
    }
}

fn row_of(t: &Tracker, repeats: usize, now: DateTime<Utc>) -> ConnRow {
    let host = meta(t, "host");
    let process = meta(t, "process").trim();
    let total = crate::api::bytes(t.upload.saturating_add(t.download));
    let active = t.is_active();
    let speed = t.upload_speed.unwrap_or(0).saturating_add(t.download_speed.unwrap_or(0));
    ConnRow {
        id: t.id.as_str().into(),
        minute: "".into(),
        title: if host.is_empty() { endpoint(meta(t, "destinationIP"), &port(t, "destinationPort")) } else { host.into() }.into(),
        letter: well_letter(t).into(),
        text: "".into(),
        chips: chips(t, repeats, now),
        primary: if active { format!("{}/s", crate::api::bytes(speed)) } else { total.clone() }.into(),
        secondary: if active { total } else { String::new() }.into(),
        active,
        has_host: !host.is_empty(),
        has_app: !process.is_empty(),
        tone: "".into(),
        time: full_time(t.start).into(),
        ..Default::default()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self { following: true, ..Default::default() }
    }

    /// HostFilter.selected: the list is narrowed to this host.
    pub fn host_picked(&self, host: &str) -> bool {
        self.filters.conditions.iter().any(|c| c.field == Field::Host && !c.excludes && c.equals && c.value.to_lowercase() == host)
    }

    pub fn tracker(&self, id: &str) -> Option<&Tracker> {
        self.trackers.iter().find(|t| t.id == id)
    }

    /// RequestsEntryExt.filters: a dashboard entry opens on its status
    /// alone, which is not remembered.
    pub fn open_on(&mut self, status: Status) {
        let props = RecordFilterProps { status: Some(status.key().into()), ..Default::default() };
        self.restore(&props);
    }

    /// rememberFilters: the filters a list opens on.
    pub fn restore(&mut self, props: &RecordFilterProps) {
        self.filters.restore(props);
        self.remembered = Some(self.filters.props());
        self.following = true;
        self.shown.clear();
    }

    /// What changed since the filters were last remembered, as
    /// (previous, next).
    pub fn take_change(&mut self) -> Option<(RecordFilterProps, RecordFilterProps)> {
        let next = self.filters.props();
        let previous = self.remembered.replace(next.clone())?;
        (previous != next).then_some((previous, next))
    }

    /// ConnectionRows._compare, highest first: by total, or by speed within
    /// a doubling keeping the last places, then by total; then newest.
    fn rank<'a>(&mut self, mut shown: Vec<&'a Tracker>, order: Order) -> Vec<&'a Tracker> {
        let places = std::mem::take(&mut self.speed_places);
        let bucket = |t: &Tracker| bucket_of(self.rank_speeds.get(&t.id).copied().unwrap_or(0.0));
        shown.sort_by(|a, b| {
            let by_total = total_of(b).cmp(&total_of(a));
            match order {
                Order::Time => std::cmp::Ordering::Equal,
                Order::Total => by_total,
                Order::Speed => {
                    let (ba, bb) = (bucket(a), bucket(b));
                    bb.cmp(&ba)
                        .then_with(|| {
                            if ba > 0 {
                                let at = |t: &Tracker| places.get(&t.id).copied().unwrap_or(usize::MAX);
                                at(a).cmp(&at(b))
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                        .then(by_total)
                }
            }
            .then_with(|| b.start.cmp(&a.start))
        });
        if order == Order::Speed {
            self.speed_places = shown.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
        }
        shown
    }

    /// The rows the filters show: newest first, under the minute each opened
    /// in, with Failed merging repeated dials into the newest.
    fn rows(&mut self, now: DateTime<Utc>) -> Vec<ConnRow> {
        let trackers = self.trackers.clone();
        let shown: Vec<&Tracker> = {
            let matches = self.filters.matcher();
            trackers.iter().rev().filter(|t| matches(t)).collect()
        };
        let order = self.filters.shown_order();
        if order != Order::Time {
            // A ranking stands alone, without the minutes; the scrollbar
            // reads what it ranks by.
            return self
                .rank(shown, order)
                .into_iter()
                .map(|t| {
                    let mut row = row_of(t, 1, now);
                    row.time = match order {
                        Order::Speed => format!("{}/s", crate::api::bytes(speed_of(t))),
                        _ => crate::api::bytes(total_of(t)),
                    }
                    .into();
                    self.icons.put(t, row)
                })
                .collect();
        }
        let mut picked: Vec<(&Tracker, usize)> = Vec::new();
        if self.filters.status == Status::Failed {
            let mut at: HashMap<_, usize> = HashMap::new();
            for t in shown {
                let key = filter::repeat_key(t);
                match at.get(&key) {
                    Some(&i) => picked[i].1 += 1,
                    None => {
                        at.insert(key, picked.len());
                        picked.push((t, 1));
                    }
                }
            }
        } else {
            picked = shown.into_iter().map(|t| (t, 1)).collect();
        }
        let mut rows = Vec::with_capacity(picked.len() + picked.len() / 8 + 1);
        let mut i = 0;
        while i < picked.len() {
            let minute = picked[i].0.start.with_timezone(&Local).format("%H:%M").to_string();
            let mut j = i;
            while j < picked.len() && picked[j].0.start.with_timezone(&Local).format("%H:%M").to_string() == minute {
                j += 1;
            }
            rows.push(ConnRow { minute: format!("{minute}  {}", j - i).into(), time: full_time(picked[i].0.start).into(), ..Default::default() });
            rows.extend(picked[i..j].iter().map(|(t, n)| self.icons.put(t, row_of(t, *n, now))));
            i = j;
        }
        rows
    }

    pub fn accept(&mut self, w: &AppWindow, trackers: Option<Arc<Vec<Tracker>>>, context: Option<Arc<crate::connection_log::Context>>) {
        if let Some(trackers) = trackers {
            // _sample: each snapshot moves a connection's ranked speed half
            // way to its speed now.
            let rank_speeds = trackers
                .iter()
                .filter(|t| t.is_active())
                .map(|t| {
                    let last = self.rank_speeds.get(&t.id).copied().unwrap_or(0.0);
                    let rank = last + (speed_of(t) as f64 - last) * RANK_SMOOTHING;
                    (t.id.clone(), if rank < 1.0 { 0.0 } else { rank })
                })
                .collect();
            self.rank_speeds = rank_speeds;
            self.trackers = trackers;
        }
        if let Some(context) = context {
            self.icons.accept(context.clone());
            self.context = context;
            self.shown.clear();
        }
        self.render(w);
    }

    pub fn render(&mut self, w: &AppWindow) {
        let now = Utc::now();
        let counts = filter::status_counts(self.trackers.iter());
        w.set_conn_statuses(model(
            Status::ALL
                .iter()
                .zip(counts)
                .map(|(s, n)| ConnStatus { key: s.key().into(), label: s.label().into(), count: group_digits(n).into() })
                .collect(),
        ));
        w.set_conn_status(self.filters.status.key().into());
        // connectionOrderButton: none where the status keeps to time.
        w.set_conn_orders(model(
            self.filters.orders().iter().map(|o| ConnStatus { key: o.key().into(), label: o.label().into(), count: "".into() }).collect(),
        ));
        w.set_conn_order(self.filters.shown_order().key().into());
        w.set_conn_order_label(self.filters.shown_order().label().into());
        let at = Status::ALL.iter().position(|s| *s == self.filters.status).unwrap_or(0);
        w.set_conn_status_label(self.filters.status.label().into());
        w.set_conn_status_count(group_digits(counts[at]).into());
        if (self.following && !self.hovered) || self.shown.is_empty() {
            self.shown = self.rows(now);
        }
        w.set_conn_rows(sync_rows(&w.get_conn_rows(), self.shown.clone()));
        w.set_conn_following(self.following);
        w.set_conn_conditions(model(self.condition_rows()));
        w.set_conn_searching(self.filters.narrows_past_status());
        w.set_conn_empty(
            if self.trackers.is_empty() && !w.get_connected() {
                "连接内核后显示数据"
            } else if self.filters.narrows_past_status() {
                "没有匹配的结果"
            } else {
                self.filters.status.empty_label()
            }
            .into(),
        );
        if self.selected.as_ref().is_some_and(|id| self.tracker(id).is_none()) {
            self.selected = None;
        }
        let selected = self.selected.as_ref().and_then(|id| self.tracker(id));
        w.set_conn_selected(self.selected.clone().unwrap_or_default().into());
        w.set_conn_head(selected.map(|t| self.icons.put(t, head_of(t, now))).unwrap_or_default());
        w.set_conn_detail_host(selected.is_some_and(|t| !meta(t, "host").is_empty()));
        w.set_conn_detail_destination(selected.is_some_and(|t| !meta(t, "destinationIP").is_empty()));
        // TrackerInfoDetailView.
        use crate::connection_detail as d;
        let context = self.context.clone();
        w.set_conn_timeline(d::rail_rows(selected.map(|t| d::timeline(t, &context, now)).unwrap_or_default()));
        w.set_conn_path(d::rail_rows(selected.map(|t| d::path(t, &context)).unwrap_or_default()));
        let requests = selected.and_then(|t| d::requests(t, &context));
        w.set_conn_http(requests.is_some());
        let requests = requests.unwrap_or_default();
        w.set_conn_http_label(requests.label.into());
        w.set_conn_exchanges(d::exchange_rows(requests.rows));
        w.set_conn_http_empty(requests.empty.into());
        w.set_conn_http_hint(requests.hint.into());
        w.set_conn_http_footer(requests.footer.into());
        let change = selected.and_then(|t| crate::mitm::host_change::of(&t.metadata, context.hostname.as_deref()));
        w.set_conn_host_change(change.map(|c| c.title).unwrap_or("").into());
        w.set_conn_refused(selected.is_some_and(|t| t.metadata["mitmRefused"].as_bool() == Some(true)));
        w.set_conn_addresses(d::info_rows(selected.map(d::addresses).unwrap_or_default()));
        let failure = selected.and_then(|t| t.failure.as_ref());
        w.set_conn_failure_title(failure.map(|f| failure_label(f.kind)).unwrap_or("").into());
        w.set_conn_failure(failure.map(|f| f.message.clone()).unwrap_or_default().into());
        let bytes = crate::api::bytes;
        w.set_conn_down(selected.map(|t| bytes(t.download)).unwrap_or_default().into());
        w.set_conn_up(selected.map(|t| bytes(t.upload)).unwrap_or_default().into());
        let speed = |s: Option<u64>| selected.filter(|t| t.is_active()).map(|_| format!("{}/s", bytes(s.unwrap_or(0)))).unwrap_or_default();
        w.set_conn_down_speed(speed(selected.and_then(|t| t.download_speed)).into());
        w.set_conn_up_speed(speed(selected.and_then(|t| t.upload_speed)).into());
        w.set_conn_segments(model(vec![
            ConnSegment { key: "connections".into(), label: "连接".into() },
            ConnSegment { key: "dns".into(), label: "DNS".into() },
        ]));
    }

    /// ConditionBlock: a row a field, the excluding ones each alone.
    fn condition_rows(&self) -> Vec<ConnConditionRow> {
        let mut rows = Vec::new();
        for field in Field::ALL {
            let mut widening: Vec<ConnChip> = self
                .filters
                .picked
                .iter()
                .enumerate()
                .filter(|(_, (f, _))| f.field() == field)
                .map(|(i, (f, v))| ConnChip { key: format!("pick:{i}").into(), operator: "等于".into(), value: f.value_label(v).into() })
                .collect();
            widening.extend(self.filters.conditions.iter().enumerate().filter(|(_, c)| c.field == field && !c.excludes).map(|(i, c)| ConnChip {
                key: format!("cond:{i}").into(),
                operator: c.operator_label().into(),
                value: c.value.as_str().into(),
            }));
            if !widening.is_empty() {
                rows.push(ConnConditionRow { title: field.label().into(), chips: model(widening) });
            }
            for (i, c) in self.filters.conditions.iter().enumerate().filter(|(_, c)| c.field == field && c.excludes) {
                rows.push(ConnConditionRow {
                    title: field.label().into(),
                    chips: model(vec![ConnChip { key: format!("cond:{i}").into(), operator: c.operator_label().into(), value: c.value.as_str().into() }]),
                });
            }
        }
        rows
    }

    pub fn event(&mut self, w: &AppWindow, kind: &str, a: &str, b: &str, sink: &dyn Fn(Effect)) {
        match kind {
            "status" => {
                if let Some(status) = Status::from_key(a) {
                    self.filters.status = status;
                    self.following = true;
                }
            }
            "order" => {
                if let Some(order) = Order::from_key(a) {
                    self.filters.order = order;
                    self.following = true;
                }
            }
            "entry" => {
                if let Some(status) = Status::from_key(a) {
                    self.open_on(status);
                }
            }
            "search" => {
                self.filters.query = a.into();
                self.following = true;
            }
            "select" => {
                // Beside the list, choosing the selected row again empties the pane.
                self.selected = if a.is_empty() || self.selected.as_deref() == Some(a) { None } else { Some(a.into()) };
            }
            "follow" => {
                if std::mem::replace(&mut self.following, true) {
                    return;
                }
            }
            "hover" => {
                self.hovered = a == "1";
                // Only a list that follows has rows waiting for the pointer to leave.
                if self.hovered || !self.following {
                    return;
                }
            }
            "unfollow" => {
                self.following = false;
                w.set_conn_following(false);
                return;
            }
            "condition-add" => {
                let (field, operator) = a.split_once(':').unwrap_or((a, "contains"));
                if let Some(field) = Field::from_name(field) {
                    self.filters.add_condition(Condition {
                        field,
                        value: b.trim().into(),
                        excludes: operator.starts_with("not-"),
                        equals: operator.ends_with("equals"),
                    });
                    self.following = true;
                }
            }
            "condition-remove" => {
                if let Some(i) = a.strip_prefix("cond:").and_then(|i| i.parse::<usize>().ok()) {
                    if i < self.filters.conditions.len() {
                        self.filters.conditions.remove(i);
                    }
                } else if let Some(i) = a.strip_prefix("pick:").and_then(|i| i.parse::<usize>().ok()) {
                    if i < self.filters.picked.len() {
                        self.filters.picked.remove(i);
                    }
                }
            }
            "conditions-clear" => self.filters.clear_conditions(),
            // HostFilter.toggle: the overview's host narrows the list to it,
            // dropping the other host conditions, and widens it again.
            "overview-host" => {
                match self.filters.conditions.iter().position(|c| c.field == Field::Host && !c.excludes && c.equals && c.value.to_lowercase() == a) {
                    Some(i) => {
                        self.filters.conditions.remove(i);
                    }
                    None => {
                        self.filters.conditions.retain(|c| c.excludes || c.field != Field::Host);
                        self.filters.conditions.push(Condition { field: Field::Host, value: a.into(), excludes: false, equals: true });
                    }
                }
                self.following = true;
            }
            // ConnectionConditionForm: the values the field holds, and what the
            // draft would show.
            "draft" => {
                let (name, excludes, equals) = filter::draft_parts(a);
                let Some(field) = Field::from_name(name) else { return };
                let suggested = filter::suggestions(
                    self.trackers.iter().map(|t| match field {
                        Field::Host => vec![if meta(t, "host").is_empty() { filter::title(t) } else { meta(t, "host").to_string() }],
                        Field::App => vec![meta(t, "process").to_string()],
                        Field::Ip => vec![meta(t, "destinationIP").to_string()],
                        _ => field.values_of(t),
                    }),
                    b,
                    4,
                );
                let mut draft = self.filters.clone();
                if !b.trim().is_empty() {
                    draft.add_condition(Condition { field, value: b.trim().into(), excludes, equals });
                }
                let matches = draft.matcher();
                let shown = self.trackers.iter().filter(|t| matches(t)).count();
                w.set_conn_suggestions(ModelRc::new(VecModel::from(
                    suggested.into_iter().map(|(v, n)| ConnStatus { key: v.as_str().into(), label: v.into(), count: group_digits(n).into() }).collect::<Vec<_>>(),
                )));
                w.set_conn_values_in(format!("当前连接里的{}", field.label()).into());
                w.set_conn_shows(format!("将筛出 {} 条连接", group_digits(shown)).into());
                return;
            }
            "copy" => {
                if let Some(t) = self.tracker(a) {
                    sink(Effect::Copy(copy_text(t)));
                }
            }
            "copy-destination" => {
                if let Some(t) = self.tracker(a) {
                    sink(Effect::Copy(endpoint(meta(t, "destinationIP"), &port(t, "destinationPort"))));
                }
            }
            // applyMitmHostChange asks first.
            "mitm-host" => {
                let selected = self.selected.as_ref().and_then(|id| self.tracker(id));
                if let Some(change) = selected.and_then(|t| crate::mitm::host_change::of(&t.metadata, self.context.hostname.as_deref())) {
                    w.set_mitm_host_change_title(change.title.into());
                    w.set_mitm_host_change_tip(change.tip.into());
                    w.set_mitm_host_change_lines(change.hostname.join("\n").into());
                    w.invoke_open_mitm_host_change();
                }
                return;
            }
            "copy-text" => sink(Effect::Copy(a.into())),
            "copy-summary" => {
                if let Some(t) = self.tracker(a) {
                    sink(Effect::Copy(summary_text(t, Utc::now())));
                }
            }
            "close" => sink(Effect::Close(a.into())),
            "only-app" => {
                if let Some(process) = self.tracker(a).map(|t| meta(t, "process").to_string()) {
                    self.filters.only(filter::Facet::App, &process);
                }
            }
            "hide-host" => {
                if let Some(t) = self.tracker(a) {
                    let host = meta(t, "host");
                    let value = if host.is_empty() { filter::title(t) } else { host.into() };
                    self.filters.add_condition(Condition { field: Field::Host, value, excludes: true, equals: false });
                }
            }
            _ => return,
        }
        if matches!(kind, "status" | "order" | "search" | "condition-add" | "condition-remove" | "conditions-clear" | "overview-host" | "only-app" | "hide-host" | "follow") {
            self.shown.clear();
        }
        self.render(w);
    }
}

/// NumberFormat.decimalPattern: grouped digits.
fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_shown_are_updated_in_place() {
        use slint::Model;
        let row = |id: &str, primary: &str| ConnRow { id: id.into(), primary: primary.into(), chips: model(vec![crate::ConnLabel { text: "DIRECT".into(), error: false }]), ..Default::default() };
        let head = |minute: &str| ConnRow { minute: minute.into(), ..Default::default() };
        let shown = |m: &ModelRc<ConnRow>| m.iter().map(|r| format!("{}{}{}", r.minute, r.id, r.primary)).collect::<Vec<_>>();
        let first = sync_rows(&ModelRc::default(), vec![head("10:01  1"), row("b", "1"), head("10:00  1"), row("a", "1")]);
        let chips = first.row_data(3).unwrap().chips;
        // Newer ones under the same minute, and one row changed.
        let next = sync_rows(&first, vec![head("10:01  3"), row("d", "1"), row("c", "1"), row("b", "2"), head("10:00  1"), row("a", "1")]);
        assert_eq!(next, first);
        assert_eq!(shown(&next), ["10:01  3", "d1", "c1", "b2", "10:00  1", "a1"]);
        assert_eq!(next.row_data(5).unwrap().chips, chips, "an unchanged row is left alone");
        // Another order, fewer rows, none and back.
        for rows in [vec![row("a", "1"), row("c", "1"), row("d", "1")], vec![row("c", "1")], vec![], vec![head("10:02  1"), row("e", "1")]] {
            let expected: Vec<String> = rows.iter().map(|r| format!("{}{}{}", r.minute, r.id, r.primary)).collect();
            assert_eq!(shown(&sync_rows(&first, rows)), expected);
        }
    }

    #[test]
    fn texts_follow_tracker_texts() {
        assert_eq!(duration_text(-3), "0 s");
        assert_eq!(duration_text(59), "59 s");
        assert_eq!(duration_text(90), "1.5 min");
        assert_eq!(duration_text(30 * 60), "30 min");
        assert_eq!(duration_text(5400), "1.5 h");
        assert_eq!(endpoint("2001:db8::1", "443"), "[2001:db8::1]:443");
        assert_eq!(endpoint("1.2.3.4", ""), "1.2.3.4");
        assert_eq!(group_digits(1234567), "1,234,567");
        assert_eq!(group_digits(12), "12");
    }

    fn ranked(id: &str, start: &str, total: u64, speed: u64) -> Tracker {
        let mut t = Tracker::from_json(&serde_json::json!({
            "id": id, "start": start, "download": total,
            "metadata": {"host": format!("{id}.example"), "process": "app.exe"},
            "chains": ["DIRECT"],
        }))
        .unwrap();
        t.download_speed = Some(speed);
        t
    }

    fn ids(rows: &[ConnRow]) -> Vec<String> {
        rows.iter().map(|r| if r.minute.is_empty() { r.id.to_string() } else { format!("[{}]", r.minute) }).collect()
    }

    /// connection_rows_test.dart: a ranking stands without the minutes,
    /// highest first and the newest of a tie first; its hint reads the value.
    #[test]
    fn a_ranking_orders_by_total_then_time() {
        let mut c = Controller::new();
        c.trackers = Arc::new(vec![
            ranked("a", "2026-12-01T00:00:00Z", 500, 0),
            ranked("b", "2026-12-01T00:01:00Z", 2048, 0),
            ranked("c", "2026-12-01T00:02:00Z", 500, 0),
        ]);
        let now = Utc::now();
        assert_eq!(ids(&c.rows(now)).len(), 6, "time keeps a header a minute");
        c.filters.order = Order::Total;
        let rows = c.rows(now);
        assert_eq!(ids(&rows), ["b", "c", "a"]);
        assert_eq!(rows[0].time, crate::api::bytes(2048));
        c.filters.status = Status::Failed;
        assert_eq!(c.filters.shown_order(), Order::Time);
    }

    /// _bucketOf and _speedPlaces: speeds within a doubling keep their last
    /// places, so a row does not jump up and back on each sample.
    #[test]
    fn a_ranking_by_speed_keeps_places_within_a_doubling() {
        let mut c = Controller::new();
        c.filters = Filters { status: Status::Active, order: Order::Speed, ..Default::default() };
        let at = "2026-12-01T00:00:00Z";
        let feed = |c: &mut Controller, speeds: [u64; 3]| {
            let trackers: Vec<Tracker> = ["a", "b", "c"].iter().zip(speeds).map(|(id, s)| ranked(id, at, 0, s)).collect();
            c.rank_speeds.clear();
            for t in &trackers {
                c.rank_speeds.insert(t.id.clone(), speed_of(t) as f64);
            }
            c.trackers = Arc::new(trackers);
            ids(&c.rows(Utc::now()))
        };
        assert_eq!(feed(&mut c, [1100, 1200, 100]), ["b", "a", "c"]);
        // a passes b inside the same doubling: they keep their places.
        assert_eq!(feed(&mut c, [1300, 1200, 100]), ["b", "a", "c"]);
        // A doubling apart, it moves.
        assert_eq!(feed(&mut c, [3000, 1200, 100]), ["a", "b", "c"]);
        assert_eq!(c.rows(Utc::now())[0].time, format!("{}/s", crate::api::bytes(3000)));
    }

    #[test]
    fn a_summary_names_what_the_connection_has() {
        let mut data = serde_json::json!({
            "id": "a", "start": "2026-12-01T00:00:00Z", "closedAt": "2026-12-01T00:00:05Z",
            "metadata": {"host": "example.com", "process": "app.exe", "destinationIP": "203.0.113.7", "destinationPort": "443"},
            "chains": ["香港 01", "Proxy"], "rule": "DOMAIN", "rulePayload": "example.com",
        });
        let now = Utc::now();
        assert_eq!(
            summary_text(&Tracker::from_json(&data).unwrap(), now).lines().skip(1).collect::<Vec<_>>(),
            ["app.exe · 香港 01 · 已关闭", "目标地址: 203.0.113.7:443", "规则: DOMAIN(example.com)", "链路: Proxy → 香港 01"],
            "what it lacks is left out"
        );
        data["failure"] = serde_json::json!({"kind": "timeout", "message": "i/o timeout"});
        let text = summary_text(&Tracker::from_json(&data).unwrap(), now);
        assert!(text.contains("app.exe · 香港 01 · 失败 · 5 s"), "{text}");
        assert!(text.ends_with("超时: i/o timeout"), "{text}");
    }
}
