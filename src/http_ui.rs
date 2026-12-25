//! The requests page's HTTP segment (lib/features/connection/http_requests.dart):
//! the requests this app's MITM proxy captured, under the minute each started
//! in, filtered by status and conditions. Upstream reads them from its private
//! core (`mitm.query`); here they come from the core's feed, and a request
//! opens beside the list or in the detail sheet the exchanges page uses.
use crate::connection_filter::parse_fields;
use crate::mitm::MitmExchangeSummary;
use crate::{AppWindow, ConnChip, ConnConditionRow, ConnLabel, ConnRow, ConnStatus};
use chrono::{DateTime, Local, Utc};
use slint::{ModelRc, VecModel};
use std::sync::Arc;

/// isFailed: answered 4xx or 5xx, or not answered at all.
pub fn is_failed(e: &MitmExchangeSummary) -> bool {
    match e.status_class.as_str() {
        "4xx" | "5xx" | "failed" => true,
        "" => e.status >= 400 || (!e.pending && e.status == 0),
        _ => false,
    }
}

pub fn path_of(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_string(),
        },
        Err(_) => url.to_string(),
    }
}

pub fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default()
}

/// httpMillisText.
pub fn millis_text(ms: i64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// mitmActionLabel.
pub fn action_label(kind: &str) -> String {
    match kind {
        "url-rewrite" => "URL 重写",
        "header-rewrite" => "Header 重写",
        "body-rewrite" => "Body 重写",
        "request-body-mock" => "请求体替换",
        "map-local" => "本地映射",
        "script" => "脚本",
        other => other,
    }
    .to_string()
}

/// exchangeMark: what answered it, else the first action, and how many
/// others.
pub fn mark(e: &MitmExchangeSummary) -> Option<String> {
    let (answer, answer_kind) = match e.answer.as_str() {
        "" => (None, None),
        "reject" => (Some("拒绝".to_string()), Some("url-rewrite")),
        "redirect" => (Some("重定向".to_string()), Some("url-rewrite")),
        "map-local" => (Some("本地映射".to_string()), Some("map-local")),
        "script" => (Some("脚本响应".to_string()), Some("script")),
        other => (Some(other.to_string()), None),
    };
    let label = answer.clone().or_else(|| e.action_kinds.first().map(|k| action_label(k)))?;
    let others = match answer_kind {
        _ if answer.is_none() => e.action_kinds.len().saturating_sub(1),
        Some(kind) => e.action_kinds.iter().filter(|k| k.as_str() != kind).count(),
        None => e.action_kinds.len(),
    };
    Some(if others > 0 { format!("{label} +{others}") } else { label })
}

/// httpStatusTone.
pub fn status_tone(status: i64) -> &'static str {
    match status {
        s if s >= 400 => "error",
        200..=299 => "success",
        _ => "",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    All,
    Failed,
    Rewritten,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::All, Status::Failed, Status::Rewritten];
    pub fn holds(self, e: &MitmExchangeSummary) -> bool {
        match self {
            Status::All => true,
            Status::Failed => is_failed(e),
            Status::Rewritten => e.rewritten,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Status::All => "all",
            Status::Failed => "failed",
            Status::Rewritten => "rewritten",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Status::All => "全部",
            Status::Failed => "失败",
            Status::Rewritten => "已改写",
        }
    }
    pub fn empty_label(self) -> &'static str {
        match self {
            Status::All => "暂无HTTP 请求",
            Status::Failed => "暂无失败的 HTTP 请求",
            Status::Rewritten => "暂无改写过的 HTTP 请求",
        }
    }
}

/// HttpField.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Host,
    Path,
    Method,
    Status,
    Kind,
    App,
}

impl Field {
    pub const ALL: [Field; 6] = [Field::Host, Field::Path, Field::Method, Field::Status, Field::Kind, Field::App];
    pub fn name(self) -> &'static str {
        match self {
            Field::Host => "host",
            Field::Path => "path",
            Field::Method => "method",
            Field::Status => "status",
            Field::Kind => "kind",
            Field::App => "app",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }
    pub fn label(self) -> &'static str {
        match self {
            Field::Host => "主机",
            Field::Path => "路径",
            Field::Method => "方法",
            Field::Status => "状态码",
            Field::Kind => "类型",
            Field::App => "应用",
        }
    }
    pub fn values_of(self, e: &MitmExchangeSummary) -> Vec<String> {
        match self {
            Field::Host => vec![e.host.clone()],
            Field::Path => vec![e.path.clone()],
            Field::Method => vec![e.method.clone()],
            Field::Status => if e.status > 0 { vec![e.status.to_string()] } else { Vec::new() },
            Field::Kind => vec![e.kind.clone()],
            Field::App => e.app.iter().flat_map(|a| [a.process.clone(), a.process_path.clone()]).collect(),
        }
    }

    /// suggestedValuesOf: an app is offered by its process name.
    pub fn suggested_of(self, e: &MitmExchangeSummary) -> Vec<String> {
        match self {
            Field::App => e.app.iter().map(|a| a.process.clone()).collect(),
            _ => self.values_of(e),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub field: Field,
    pub value: String,
    pub excludes: bool,
    pub equals: bool,
}

impl Condition {
    fn holds(&self, e: &MitmExchangeSummary) -> bool {
        let needle = self.value.to_lowercase();
        let values = self.field.values_of(e);
        if self.equals {
            values.iter().any(|v| v.to_lowercase() == needle)
        } else {
            values.join("\n").to_lowercase().contains(&needle)
        }
    }
    fn operator_label(&self) -> &'static str {
        match (self.excludes, self.equals) {
            (false, false) => "包含",
            (false, true) => "等于",
            (true, false) => "不包含",
            (true, true) => "不等于",
        }
    }
}

/// searchFields.
fn search_text(e: &MitmExchangeSummary) -> String {
    let mut fields = vec![e.method.clone(), e.host.clone(), e.path.clone(), e.error.clone()];
    if e.status > 0 {
        fields.push(e.status.to_string());
    }
    fields.push(e.app.as_ref().map(|a| a.process.clone()).unwrap_or_default());
    fields.join("\n").to_lowercase()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub status: Status,
    pub conditions: Vec<Condition>,
    pub query: String,
}

impl Filters {
    /// ConditionFilterController.props: the status and the conditions.
    pub fn props(&self) -> crate::request_view::RecordFilterProps {
        crate::request_view::RecordFilterProps {
            status: Some(self.status.key().into()),
            order: "time".into(),
            conditions: self
                .conditions
                .iter()
                .map(|c| crate::request_view::ConditionProps {
                    field: c.field.name().into(),
                    value: c.value.clone(),
                    excludes: c.excludes,
                    matching: if c.equals { "equals" } else { "contains" }.into(),
                })
                .collect(),
            facets: Vec::new(),
        }
    }
    /// restore: what it does not know is left out; the search stays.
    pub fn restore(&mut self, props: &crate::request_view::RecordFilterProps) {
        self.status = Status::ALL.into_iter().find(|s| props.status.as_deref() == Some(s.key())).unwrap_or_default();
        self.conditions = props
            .conditions
            .iter()
            .filter_map(|c| Some(Condition { field: Field::from_name(&c.field)?, value: c.value.clone(), excludes: c.excludes, equals: c.matching == "equals" }))
            .collect();
    }
    pub fn narrows_past_status(&self) -> bool {
        !self.conditions.is_empty() || !self.query.trim().is_empty()
    }
    pub fn matcher(&self) -> impl Fn(&MitmExchangeSummary) -> bool + '_ {
        let (typed, text) = parse_fields(&self.query, Field::from_name);
        let all: Vec<Condition> = self
            .conditions
            .iter()
            .cloned()
            .chain(typed.into_iter().map(|(field, value, excludes, equals)| Condition { field, value, excludes, equals }))
            .collect();
        let terms: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
        let status = self.status;
        move |e: &MitmExchangeSummary| {
            status.holds(e)
                && !all.iter().filter(|c| c.excludes).any(|c| c.holds(e))
                && Field::ALL.iter().all(|f| {
                    let row: Vec<&Condition> = all.iter().filter(|c| !c.excludes && c.field == *f).collect();
                    row.is_empty() || row.iter().any(|c| c.holds(e))
                })
                && (terms.is_empty() || {
                    let text = search_text(e);
                    terms.iter().all(|t| text.contains(t.as_str()))
                })
        }
    }
}

#[derive(Default)]
pub struct Controller {
    pub filters: Filters,
    exchanges: Arc<Vec<MitmExchangeSummary>>,
    following: bool,
    /// The pointer rests on the list: new rows wait, as on upstream's desktop.
    hovered: bool,
    /// httpCaptureHasNoHost: nothing is listed for the capture to record.
    pub no_host: bool,
    shown: Vec<ConnRow>,
    /// The filters as last remembered, which a change is told against.
    remembered: Option<crate::request_view::RecordFilterProps>,
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn start_of(e: &MitmExchangeSummary) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&e.start).ok().map(|t| t.with_timezone(&Utc))
}

/// HttpRequestRow.
fn row_of(e: &MitmExchangeSummary) -> ConnRow {
    let mut chips = vec![ConnLabel { text: millis_text(e.duration).into(), error: false }];
    if let Some(mark) = mark(e) {
        chips.push(ConnLabel { text: mark.into(), error: false });
    }
    let (status, tone) = if e.status > 0 {
        (e.status.to_string(), status_tone(e.status))
    } else if e.pending {
        ("进行中".into(), "")
    } else {
        ("失败".into(), "error")
    };
    ConnRow {
        id: e.id.to_string().into(),
        minute: "".into(),
        title: if e.path.is_empty() { &e.url } else { &e.path }.as_str().into(),
        letter: e.method.as_str().into(),
        text: e.host.as_str().into(),
        chips: model(chips),
        primary: status.into(),
        secondary: crate::api::bytes(e.response_size.max(0) as u64).into(),
        // The status leads in the strong style, coloured by its tone; one in
        // progress in the secondary colour.
        active: e.status > 0,
        tone: tone.into(),
        has_host: true,
        has_app: false,
        time: start_of(e).map(crate::connections_ui::full_time).unwrap_or_default().into(),
        ..Default::default()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self { following: true, ..Default::default() }
    }

    /// HostFilter.selected.
    pub fn host_picked(&self, host: &str) -> bool {
        self.picked_host(host).is_some()
    }
    fn picked_host(&self, host: &str) -> Option<usize> {
        self.filters.conditions.iter().position(|c| c.field == Field::Host && !c.excludes && c.equals && c.value.to_lowercase() == host)
    }

    /// rememberFilters: the filters a list opens on.
    pub fn restore(&mut self, props: &crate::request_view::RecordFilterProps) {
        self.filters.restore(props);
        self.remembered = Some(self.filters.props());
        self.following = true;
        self.shown.clear();
    }

    /// What changed since the filters were last remembered, as
    /// (previous, next).
    pub fn take_change(&mut self) -> Option<(crate::request_view::RecordFilterProps, crate::request_view::RecordFilterProps)> {
        let next = self.filters.props();
        let previous = self.remembered.replace(next.clone())?;
        (previous != next).then_some((previous, next))
    }

    /// The URL of a captured request, which the detail sheet opens by.
    pub fn url(&self, id: &str) -> Option<String> {
        let id: i64 = id.parse().ok()?;
        self.exchanges.iter().find(|e| e.id == id).map(|e| e.url.clone())
    }

    pub fn accept(&mut self, w: &AppWindow, exchanges: Option<Arc<Vec<MitmExchangeSummary>>>) {
        if let Some(exchanges) = exchanges {
            self.exchanges = exchanges;
        }
        self.render(w);
    }

    fn rows(&self) -> Vec<ConnRow> {
        let matches = self.filters.matcher();
        let shown: Vec<&MitmExchangeSummary> = self.exchanges.iter().rev().filter(|e| matches(e)).collect();
        let minute = |e: &MitmExchangeSummary| start_of(e).map(|t| t.with_timezone(&Local).format("%H:%M").to_string()).unwrap_or_default();
        let mut rows = Vec::new();
        let mut i = 0;
        while i < shown.len() {
            let m = minute(shown[i]);
            let mut j = i;
            while j < shown.len() && minute(shown[j]) == m {
                j += 1;
            }
            rows.push(ConnRow { minute: format!("{m}  {}", j - i).into(), time: start_of(shown[i]).map(crate::connections_ui::full_time).unwrap_or_default().into(), ..Default::default() });
            rows.extend(shown[i..j].iter().map(|e| row_of(e)));
            i = j;
        }
        rows
    }

    pub fn render(&mut self, w: &AppWindow) {
        let mut counts = [0usize; 3];
        for e in self.exchanges.iter() {
            for (i, s) in Status::ALL.into_iter().enumerate() {
                if s.holds(e) {
                    counts[i] += 1;
                }
            }
        }
        w.set_http_statuses(model(
            Status::ALL.iter().zip(counts).map(|(s, n)| ConnStatus { key: s.key().into(), label: s.label().into(), count: n.to_string().into() }).collect(),
        ));
        let at = Status::ALL.iter().position(|s| *s == self.filters.status).unwrap_or(0);
        w.set_http_status(self.filters.status.key().into());
        w.set_http_status_label(self.filters.status.label().into());
        w.set_http_status_count(counts[at].to_string().into());
        if (self.following && !self.hovered) || self.shown.is_empty() {
            self.shown = self.rows();
        }
        w.set_http_rows(crate::connections_ui::sync_rows(&w.get_http_rows(), self.shown.clone()));
        w.set_http_following(self.following);
        w.set_http_conditions(model(self.condition_rows()));
        w.set_http_empty(if self.filters.narrows_past_status() { "没有匹配的结果" } else { self.filters.status.empty_label() }.into());
        w.set_http_hint(if self.no_host && !self.filters.narrows_past_status() { "在“主机名”中添加主机后才会记录。" } else { "" }.into());
    }

    fn condition_rows(&self) -> Vec<ConnConditionRow> {
        let mut rows = Vec::new();
        for field in Field::ALL {
            let chip = |(i, c): (usize, &Condition)| ConnChip { key: format!("cond:{i}").into(), operator: c.operator_label().into(), value: c.value.as_str().into() };
            let widening: Vec<ConnChip> = self.filters.conditions.iter().enumerate().filter(|(_, c)| c.field == field && !c.excludes).map(chip).collect();
            if !widening.is_empty() {
                rows.push(ConnConditionRow { title: field.label().into(), chips: model(widening) });
            }
            for c in self.filters.conditions.iter().enumerate().filter(|(_, c)| c.field == field && c.excludes) {
                rows.push(ConnConditionRow { title: field.label().into(), chips: model(vec![chip(c)]) });
            }
        }
        rows
    }

    pub fn event(&mut self, w: &AppWindow, kind: &str, a: &str, b: &str) {
        match kind {
            "status" => {
                self.filters.status = Status::ALL.into_iter().find(|s| s.key() == a).unwrap_or_default();
                self.following = true;
            }
            "search" => {
                self.filters.query = a.into();
                self.following = true;
            }
            "follow" => {
                if std::mem::replace(&mut self.following, true) {
                    return;
                }
            }
            "hover" => {
                self.hovered = a == "1";
                if self.hovered || !self.following {
                    return;
                }
            }
            "unfollow" => {
                self.following = false;
                w.set_http_following(false);
                return;
            }
            "condition-add" => {
                let (field, operator) = a.split_once(':').unwrap_or((a, "contains"));
                if let Some(field) = Field::from_name(field) {
                    let condition = Condition { field, value: b.trim().into(), excludes: operator.starts_with("not-"), equals: operator.ends_with("equals") };
                    if !self.filters.conditions.contains(&condition) {
                        self.filters.conditions.push(condition);
                    }
                }
            }
            "condition-remove" => {
                if let Some(i) = a.strip_prefix("cond:").and_then(|i| i.parse::<usize>().ok()) {
                    if i < self.filters.conditions.len() {
                        self.filters.conditions.remove(i);
                    }
                }
            }
            "conditions-clear" => self.filters.conditions.clear(),
            // HostFilter.toggle over the host.
            "overview-host" => {
                match self.picked_host(a) {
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
            "draft" => {
                let (name, excludes, equals) = crate::connection_filter::draft_parts(a);
                let Some(field) = Field::from_name(name) else { return };
                let suggested = crate::connection_filter::suggestions(self.exchanges.iter().map(|e| field.suggested_of(e)), b, 4);
                let mut draft = self.filters.clone();
                if !b.trim().is_empty() {
                    draft.conditions.push(Condition { field, value: b.trim().into(), excludes, equals });
                }
                let matches = draft.matcher();
                let shown = self.exchanges.iter().filter(|e| matches(e)).count();
                w.set_http_suggestions(model(suggested.into_iter().map(|(v, n)| ConnStatus { key: v.as_str().into(), label: v.into(), count: n.to_string().into() }).collect()));
                w.set_http_values_in(format!("当前请求里的{}", field.label()).into());
                w.set_http_shows(format!("将筛出 {shown} 个请求").into());
                return;
            }
            _ => return,
        }
        if matches!(kind, "status" | "search" | "condition-add" | "condition-remove" | "conditions-clear" | "overview-host" | "follow") {
            self.shown.clear();
        }
        self.render(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: i64, method: &str, url: &str, status: i64, pending: bool, kinds: &[&str]) -> MitmExchangeSummary {
        MitmExchangeSummary {
            id,
            start: "2027-01-15T08:00:00Z".into(),
            pending,
            duration: 1234,
            method: method.into(),
            url: url.into(),
            status,
            host: host_of(url),
            path: path_of(url),
            kind: if url.ends_with(".js") { "script" } else { "json" }.into(),
            rewritten: !kinds.is_empty(),
            action_kinds: kinds.iter().map(|k| k.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn statuses_conditions_and_marks_follow_http_requests() {
        let list = vec![
            e(1, "GET", "https://api.example.com/v1/items?page=2", 200, false, &[]),
            e(2, "POST", "https://api.example.com/v1/login", 401, false, &["header-rewrite", "script"]),
            e(3, "GET", "https://cdn.example.org/a.js", 0, true, &[]),
            e(4, "GET", "https://ads.example.org/x", 0, false, &["url-rewrite"]),
        ];
        let shown = |f: &Filters| list.iter().filter(|x| f.matcher()(x)).map(|x| x.id).collect::<Vec<_>>();
        let mut f = Filters { status: Status::Failed, ..Default::default() };
        assert_eq!(shown(&f), [2, 4]);
        f.status = Status::Rewritten;
        assert_eq!(shown(&f), [2, 4]);
        f.status = Status::All;
        f.query = "host:api.example.com -method:=post".into();
        assert_eq!(shown(&f), [1]);
        f.query = "status:401".into();
        assert_eq!(shown(&f), [2]);
        // HttpField.app: the process name or path; search reads the name.
        let mut list = list;
        list[2].app = Some(crate::mitm::MitmApp { process: "chrome.exe".into(), process_path: r"C:\Program Files\Google\chrome.exe".into() });
        let shown = |f: &Filters| list.iter().filter(|x| f.matcher()(x)).map(|x| x.id).collect::<Vec<_>>();
        f.query = "app:chrome".into();
        assert_eq!(shown(&f), [3]);
        f.query = r"app:google\".into();
        assert_eq!(shown(&f), [3]);
        f.query = "-app:chrome".into();
        assert_eq!(shown(&f), [1, 2, 4]);
        f.query = "chrome.exe".into();
        assert_eq!(shown(&f), [3]);
        assert_eq!(Field::App.suggested_of(&list[2]), ["chrome.exe"]);
        // HttpField.kind: Concord's names for what the response holds.
        f.query = "kind:=script".into();
        assert_eq!(shown(&f), [3]);
        f.query = "-kind:json".into();
        assert_eq!(shown(&f), [3]);
        // The core's own class decides: an answer cut short has failed too.
        let mut cut = list[0].clone();
        assert!(!is_failed(&cut));
        cut.status_class = "failed".into();
        assert!(is_failed(&cut));
        // HostFilter: the overview's host, among the conditions.
        let mut c = Controller::new();
        c.filters.conditions.push(Condition { field: Field::Host, value: "CDN.example.org".into(), excludes: false, equals: true });
        assert!(c.host_picked("cdn.example.org") && !c.host_picked("api.example.com"));
        assert_eq!(path_of(&list[0].url), "/v1/items?page=2");
        assert_eq!(mark(&list[1]).unwrap(), "Header 重写 +1");
        let mut answered = list[3].clone();
        answered.answer = "reject".into();
        assert_eq!(mark(&answered).unwrap(), "拒绝");
        answered.action_kinds.push("header-rewrite".into());
        assert_eq!(mark(&answered).unwrap(), "拒绝 +1");
        assert_eq!((status_tone(204), status_tone(404), status_tone(301)), ("success", "error", ""));
        assert_eq!(millis_text(1234), "1.2 s");
        assert_eq!(millis_text(87), "87 ms");
    }
}
