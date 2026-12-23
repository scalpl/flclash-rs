//! The requests page's DNS segment (lib/features/connection/dns_queries.dart,
//! dns_query_detail.dart): the queries under the minute each was made in,
//! filtered by status and conditions, and a query's detail with its answers
//! and the connections it gave an address to.
use crate::connection_filter::parse_fields;
use crate::connection_log::Tracker;
use crate::{AppWindow, ConnChip, ConnConditionRow, ConnInfoRow, ConnLabel, ConnRow, ConnStatus};
use chrono::{DateTime, Local, Utc};
use slint::{ModelRc, VecModel};
use std::sync::Arc;

/// DnsQuery as the core's `dns` event sends it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DnsQuery {
    pub id: u64,
    pub domain: String,
    pub kind: String,
    pub initiator: String,
    pub upstream: String,
    pub answers: Vec<String>,
    pub error: String,
    pub rcode: String,
    pub cached: bool,
    pub delay: i64,
    pub time: Option<DateTime<Utc>>,
}

impl DnsQuery {
    pub fn has_failure_rcode(&self) -> bool {
        !self.rcode.is_empty() && self.rcode != "NOERROR"
    }
    pub fn is_failed(&self) -> bool {
        !self.error.is_empty() || self.has_failure_rcode()
    }
    /// summary: the error, a failing rcode, or the answers.
    pub fn summary(&self) -> String {
        if !self.error.is_empty() {
            self.error.clone()
        } else if self.has_failure_rcode() {
            self.rcode.clone()
        } else {
            self.answers.join(", ")
        }
    }
}

/// DnsQueryInitiatorL10n.
pub fn initiator_label(initiator: &str) -> &'static str {
    match initiator {
        "app" => "应用",
        "rule" => "规则",
        "direct" => "直连",
        "proxy" => "代理",
        "" => "",
        _ => "其他",
    }
}

/// dnsFailureTitle: the rule that blocked it, a timeout, or the rcode.
pub fn failure_title(q: &DnsQuery) -> &'static str {
    if q.upstream.starts_with("rcode://") {
        return "被规则拦截";
    }
    if q.error.contains("i/o timeout") || q.error.contains("deadline exceeded") {
        return "查询超时";
    }
    match q.rcode.as_str() {
        "NXDOMAIN" => "域名不存在",
        "SERVFAIL" => "上游出错",
        "REFUSED" => "上游拒绝了查询",
        _ => "DNS 解析失败",
    }
}

/// DnsStatus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    All,
    Failed,
    Cached,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::All, Status::Failed, Status::Cached];
    pub fn holds(self, q: &DnsQuery) -> bool {
        match self {
            Status::All => true,
            Status::Failed => q.is_failed(),
            Status::Cached => q.cached,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Status::All => "all",
            Status::Failed => "failed",
            Status::Cached => "cached",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Status::All => "全部",
            Status::Failed => "失败",
            Status::Cached => "缓存",
        }
    }
    pub fn empty_label(self) -> &'static str {
        match self {
            Status::All => "暂无DNS查询",
            Status::Failed => "暂无失败的DNS查询",
            Status::Cached => "暂无命中缓存的DNS查询",
        }
    }
}

/// DnsField.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Domain,
    Type,
    Initiator,
    Upstream,
}

impl Field {
    pub const ALL: [Field; 4] = [Field::Domain, Field::Type, Field::Initiator, Field::Upstream];
    pub fn name(self) -> &'static str {
        match self {
            Field::Domain => "domain",
            Field::Type => "type",
            Field::Initiator => "initiator",
            Field::Upstream => "upstream",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }
    pub fn label(self) -> &'static str {
        match self {
            Field::Domain => "域名",
            Field::Type => "记录类型",
            Field::Initiator => "发起方",
            Field::Upstream => "上游",
        }
    }
    pub fn values_of(self, q: &DnsQuery) -> Vec<String> {
        match self {
            Field::Domain => vec![q.domain.clone()],
            Field::Type => vec![q.kind.clone()],
            Field::Initiator => vec![initiator_label(&q.initiator).to_string()],
            Field::Upstream => vec![q.upstream.clone()],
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
    fn holds(&self, q: &DnsQuery) -> bool {
        let needle = self.value.to_lowercase();
        let values = self.field.values_of(q);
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

/// DnsQuery.searchFields.
fn search_text(q: &DnsQuery) -> String {
    let mut fields = vec![q.domain.clone(), q.kind.clone(), initiator_label(&q.initiator).to_string(), q.rcode.clone(), q.upstream.clone(), q.error.clone()];
    if q.cached {
        fields.push("缓存".into());
    }
    fields.extend(q.answers.iter().cloned());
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
    pub fn matcher(&self) -> impl Fn(&DnsQuery) -> bool + '_ {
        let (typed, text) = parse_fields(&self.query, Field::from_name);
        let typed: Vec<Condition> = typed.into_iter().map(|(field, value, excludes, equals)| Condition { field, value, excludes, equals }).collect();
        let all: Vec<Condition> = self.conditions.iter().cloned().chain(typed).collect();
        let terms: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
        let status = self.status;
        move |q: &DnsQuery| {
            status.holds(q)
                && !all.iter().filter(|c| c.excludes).any(|c| c.holds(q))
                && Field::ALL.iter().all(|f| {
                    let row: Vec<&Condition> = all.iter().filter(|c| !c.excludes && c.field == *f).collect();
                    row.is_empty() || row.iter().any(|c| c.holds(q))
                })
                && (terms.is_empty() || {
                    let text = search_text(q);
                    terms.iter().all(|t| text.contains(t.as_str()))
                })
        }
    }
}

pub enum Effect {
    Copy(String),
    /// A related connection, opened in the connections segment.
    OpenConnection(String),
}

/// common/constant.dart:pausedMaxDnsQueriesLength.
pub const PAUSED_LIMIT: usize = crate::history::DNS_LIMIT * 2;

#[derive(Default)]
pub struct Controller {
    pub filters: Filters,
    /// The queries shown: the latest while following, else those plus the
    /// oldest the history has since dropped (DnsQueryFeed.offer).
    queries: Arc<Vec<DnsQuery>>,
    latest: Arc<Vec<DnsQuery>>,
    trackers: Arc<Vec<Tracker>>,
    icons: crate::connections_ui::AppIcons,
    selected: Option<u64>,
    following: bool,
    /// The pointer rests on the list: new rows wait, as on upstream's desktop.
    hovered: bool,
    shown: Vec<ConnRow>,
    /// The filters as last remembered, which a change is told against.
    remembered: Option<crate::request_view::RecordFilterProps>,
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn label(text: impl Into<String>, error: bool) -> ConnLabel {
    ConnLabel { text: text.into().into(), error }
}

fn local(t: Option<DateTime<Utc>>, format: &str) -> String {
    t.map(|t| t.with_timezone(&Local).format(format).to_string()).unwrap_or_default()
}

/// DnsQueryRow.
fn row_of(q: &DnsQuery) -> ConnRow {
    let failed = q.is_failed();
    let mut chips = Vec::new();
    if failed {
        chips.push(label(failure_title(q), true));
    }
    let initiator = initiator_label(&q.initiator);
    if !initiator.is_empty() {
        chips.push(label(initiator, false));
    }
    if q.cached {
        chips.push(label("缓存", false));
    }
    ConnRow {
        id: q.id.to_string().into(),
        minute: "".into(),
        title: q.domain.as_str().into(),
        letter: q.kind.as_str().into(),
        text: if failed { String::new() } else { q.summary() }.into(),
        chips: model(chips),
        primary: format!("{} ms", q.delay).into(),
        secondary: "".into(),
        active: false,
        has_host: true,
        has_app: !q.answers.is_empty(),
        tone: "".into(),
        time: local(q.time, "%Y-%m-%d %H:%M:%S").into(),
        ..Default::default()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self { following: true, ..Default::default() }
    }

    /// HostFilter.selected over the domain.
    pub fn host_picked(&self, host: &str) -> bool {
        self.filters.conditions.iter().any(|c| c.field == Field::Domain && !c.excludes && c.equals && c.value.to_lowercase() == host)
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

    fn query(&self, id: &str) -> Option<&DnsQuery> {
        let id: u64 = id.parse().ok()?;
        self.queries.iter().rev().find(|q| q.id == id)
    }

    pub fn accept(&mut self, w: &AppWindow, queries: Option<Arc<Vec<DnsQuery>>>, trackers: Option<Arc<Vec<Tracker>>>, context: Option<Arc<crate::connection_log::Context>>) {
        if let Some(context) = context {
            self.icons.accept(context);
        }
        if let Some(queries) = queries {
            self.offer(queries);
        }
        if let Some(trackers) = trackers {
            self.trackers = trackers;
        }
        self.render(w);
    }

    /// DnsQueryFeed.offer with common/fixed.dart:retainTrimmedHead, by id.
    fn offer(&mut self, latest: Arc<Vec<DnsQuery>>) {
        self.queries = match (self.following, latest.first()) {
            (false, Some(first)) if !self.queries.is_empty() => {
                let head = self.queries.iter().position(|q| q.id == first.id).unwrap_or(self.queries.len());
                if head == 0 {
                    latest.clone()
                } else {
                    Arc::new(self.queries[..head].iter().chain(latest.iter()).take(PAUSED_LIMIT).cloned().collect())
                }
            }
            _ => latest.clone(),
        };
        self.latest = latest;
    }

    fn rows(&self) -> Vec<ConnRow> {
        let matches = self.filters.matcher();
        let shown: Vec<&DnsQuery> = self.queries.iter().rev().filter(|q| matches(q)).collect();
        let mut rows = Vec::with_capacity(shown.len() + shown.len() / 8 + 1);
        let mut i = 0;
        while i < shown.len() {
            let minute = local(shown[i].time, "%H:%M");
            let mut j = i;
            while j < shown.len() && local(shown[j].time, "%H:%M") == minute {
                j += 1;
            }
            rows.push(ConnRow { minute: format!("{minute}  {}", j - i).into(), time: local(shown[i].time, "%Y-%m-%d %H:%M:%S").into(), ..Default::default() });
            rows.extend(shown[i..j].iter().map(|q| row_of(q)));
            i = j;
        }
        rows
    }

    pub fn render(&mut self, w: &AppWindow) {
        let mut counts = [0usize; 3];
        for q in self.queries.iter() {
            for (i, s) in Status::ALL.into_iter().enumerate() {
                if s.holds(q) {
                    counts[i] += 1;
                }
            }
        }
        w.set_dns_statuses(model(
            Status::ALL.iter().zip(counts).map(|(s, n)| ConnStatus { key: s.key().into(), label: s.label().into(), count: n.to_string().into() }).collect(),
        ));
        let at = Status::ALL.iter().position(|s| *s == self.filters.status).unwrap_or(0);
        w.set_dns_status(self.filters.status.key().into());
        w.set_dns_status_label(self.filters.status.label().into());
        w.set_dns_status_count(counts[at].to_string().into());
        if (self.following && !self.hovered) || self.shown.is_empty() {
            self.shown = self.rows();
        }
        w.set_dns_rows(model(self.shown.clone()));
        w.set_dns_following(self.following);
        w.set_dns_conditions(model(self.condition_rows()));
        w.set_dns_empty(if self.filters.narrows_past_status() { "没有匹配的结果" } else { self.filters.status.empty_label() }.into());
        if self.selected.is_some_and(|id| !self.queries.iter().any(|q| q.id == id)) {
            self.selected = None;
        }
        let selected = self.selected.and_then(|id| self.queries.iter().rev().find(|q| q.id == id)).cloned();
        w.set_dns_selected(self.selected.map(|id| id.to_string()).unwrap_or_default().into());
        self.render_detail(w, selected.as_ref());
    }

    /// DnsQueryDetailView.
    fn render_detail(&self, w: &AppWindow, q: Option<&DnsQuery>) {
        let Some(q) = q else {
            w.set_dns_head(Default::default());
            return;
        };
        let initiator = initiator_label(&q.initiator);
        let mut head = Vec::new();
        if !initiator.is_empty() {
            head.push(label(format!("{initiator}发起"), false));
        }
        head.push(label(local(q.time, "%H:%M:%S"), false));
        head.push(label(format!("{} ms", q.delay), false));
        w.set_dns_head(ConnRow { title: q.domain.as_str().into(), letter: q.kind.as_str().into(), chips: model(head), ..Default::default() });
        let failed = q.is_failed();
        w.set_dns_detail_error_title(if failed { failure_title(q) } else { "" }.into());
        w.set_dns_detail_error(if failed { if q.error.is_empty() { q.rcode.clone() } else { q.error.clone() } } else { String::new() }.into());
        w.set_dns_detail_answers(model(q.answers.iter().map(|a| a.as_str().into()).collect()));
        // log.resolvedBy: the connections it gave an address to, newest first.
        let now = Utc::now();
        let related: Vec<ConnRow> = self
            .trackers
            .iter()
            .rev()
            .filter(|t| t.dns_queries.contains(&q.id))
            .map(|t| {
                let field = |key: &str| t.metadata[key].as_str().unwrap_or("");
                let process = field("process");
                let lifetime = crate::connections_ui::lifetime_text(t, now);
                // RelatedConnectionRow: a failure stands alone, else the
                // address, the node and how long it has run.
                let (text, chips) = match &t.failure {
                    Some(f) => (String::new(), vec![label(crate::connections_ui::failure_label(f.kind), true)]),
                    None => {
                        let state = crate::i18n::t(if t.is_active() { "活动" } else { "已关闭" });
                        let node = t.chains.first().filter(|n| !n.is_empty()).map(|n| label(n, false));
                        (
                            crate::connections_ui::endpoint(field("destinationIP"), &crate::connections_ui::port(t, "destinationPort")),
                            node.into_iter().chain([label(&format!("{state} {lifetime}"), false)]).collect(),
                        )
                    }
                };
                let row = ConnRow {
                    id: t.id.as_str().into(),
                    letter: crate::connections_ui::well_letter(t).into(),
                    title: if process.is_empty() { field("host") } else { process }.into(),
                    text: text.into(),
                    chips: model(chips),
                    ..Default::default()
                };
                self.icons.put(t, row)
            })
            .collect();
        w.set_dns_detail_related(model(related));
        let mut fields = vec![("记录类型", q.kind.clone())];
        if !initiator.is_empty() {
            fields.push(("发起方", initiator.to_string()));
        }
        if !q.upstream.is_empty() {
            fields.push(("上游", q.upstream.clone()));
        }
        fields.push(("缓存", if q.cached { "是" } else { "否" }.into()));
        if !q.rcode.is_empty() {
            fields.push(("响应码", q.rcode.clone()));
        }
        w.set_dns_detail_fields(model(fields.into_iter().map(|(t, v)| ConnInfoRow { copy: matches!(t, "上游" | "响应码"), error: t == "响应码" && q.has_failure_rcode(), title: t.into(), value: v.into() }).collect()));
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

    pub fn event(&mut self, w: &AppWindow, kind: &str, a: &str, b: &str, sink: &dyn Fn(Effect)) {
        let was_following = self.following;
        self.event_inner(w, kind, a, b, sink);
        // Following again drops what was held past the history.
        if self.following && !was_following {
            self.queries = self.latest.clone();
            self.shown.clear();
            self.render(w);
        }
    }

    fn event_inner(&mut self, w: &AppWindow, kind: &str, a: &str, b: &str, sink: &dyn Fn(Effect)) {
        match kind {
            "status" => {
                self.filters.status = Status::ALL.into_iter().find(|s| s.key() == a).unwrap_or_default();
                self.following = true;
            }
            "search" => {
                self.filters.query = a.into();
                self.following = true;
            }
            "select" => {
                let id = a.parse::<u64>().ok();
                self.selected = if id.is_none() || self.selected == id { None } else { id };
            }
            "follow" => self.following = true,
            "hover" => {
                self.hovered = a == "1";
                if self.hovered {
                    return;
                }
            }
            "unfollow" => self.following = false,
            "condition-add" => {
                let (field, operator) = a.split_once(':').unwrap_or((a, "contains"));
                // The dialog's fields are the connections'; DNS takes its own.
                let field = match field {
                    "host" => Some(Field::Domain),
                    other => Field::from_name(other),
                };
                if let Some(field) = field {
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
            // HostFilter.toggle over the domain.
            "overview-host" => {
                match self.filters.conditions.iter().position(|c| c.field == Field::Domain && !c.excludes && c.equals && c.value.to_lowercase() == a) {
                    Some(i) => {
                        self.filters.conditions.remove(i);
                    }
                    None => {
                        self.filters.conditions.retain(|c| c.excludes || c.field != Field::Domain);
                        self.filters.conditions.push(Condition { field: Field::Domain, value: a.into(), excludes: false, equals: true });
                    }
                }
                self.following = true;
            }
            "draft" => {
                let (name, excludes, equals) = crate::connection_filter::draft_parts(a);
                let Some(field) = Field::from_name(name) else { return };
                let suggested = crate::connection_filter::suggestions(self.queries.iter().map(|q| field.values_of(q)), b, 4);
                let mut draft = self.filters.clone();
                if !b.trim().is_empty() {
                    draft.conditions.push(Condition { field, value: b.trim().into(), excludes, equals });
                }
                let matches = draft.matcher();
                let shown = self.queries.iter().filter(|q| matches(q)).count();
                w.set_dns_suggestions(model(suggested.into_iter().map(|(v, n)| ConnStatus { key: v.as_str().into(), label: v.into(), count: n.to_string().into() }).collect()));
                w.set_dns_values_in(format!("当前查询里的{}", field.label()).into());
                w.set_dns_shows(format!("将筛出 {shown} 次查询").into());
                return;
            }
            "copy" => {
                if let Some(q) = self.query(a) {
                    sink(Effect::Copy(q.domain.clone()));
                }
            }
            "copy-answers" => {
                if let Some(q) = self.query(a) {
                    sink(Effect::Copy(q.answers.join("\n")));
                }
            }
            "copy-answer" => sink(Effect::Copy(a.into())),
            // onlyCondition: the domain alone, keeping what excludes.
            "only-domain" => {
                if let Some(domain) = self.query(a).map(|q| q.domain.clone()) {
                    self.filters.conditions.retain(|c| c.excludes || c.field != Field::Domain);
                    self.filters.conditions.push(Condition { field: Field::Domain, value: domain, excludes: false, equals: true });
                }
            }
            "open-connection" => sink(Effect::OpenConnection(a.into())),
            // RequestsEntry.dns: a dashboard entry opens on no filters, which
            // is not remembered.
            "entry" => self.restore(&Default::default()),
            _ => return,
        }
        if matches!(kind, "status" | "search" | "condition-add" | "condition-remove" | "conditions-clear" | "overview-host" | "only-domain" | "follow") {
            self.shown.clear();
        }
        self.render(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_list_keeps_the_queries_the_history_dropped() {
        let feed = |ids: std::ops::Range<u64>| Arc::new(ids.map(|i| q(i, "a.test", "A", "", "", "", false)).collect::<Vec<_>>());
        let ids = |c: &Controller| (c.queries.first().unwrap().id, c.queries.last().unwrap().id, c.queries.len());
        let mut c = Controller::new();
        c.offer(feed(0..3000));
        c.following = false;
        c.offer(feed(1000..4000));
        assert_eq!(ids(&c), (0, 3999, 4000));
        // Past pausedMaxDnsQueriesLength the newest are cut, as upstream's take(limit).
        c.offer(feed(4000..7000));
        assert_eq!(ids(&c), (0, 5999, PAUSED_LIMIT));
        // A cleared history clears the list too.
        c.offer(feed(0..0));
        assert!(c.queries.is_empty());
        c.offer(feed(0..3000));
        c.following = true;
        c.offer(feed(1000..4000));
        assert_eq!(ids(&c), (1000, 3999, 3000));
    }

    fn q(id: u64, domain: &str, kind: &str, initiator: &str, rcode: &str, error: &str, cached: bool) -> DnsQuery {
        DnsQuery {
            id,
            domain: domain.into(),
            kind: kind.into(),
            initiator: initiator.into(),
            upstream: "https://dns.example/dns-query".into(),
            answers: if error.is_empty() && rcode.is_empty() { vec!["198.18.0.1".into()] } else { Vec::new() },
            error: error.into(),
            rcode: rcode.into(),
            cached,
            delay: 12,
            time: None,
        }
    }

    #[test]
    fn statuses_conditions_and_failure_titles_follow_dns_queries() {
        let queries = vec![
            q(1, "a.example.com", "A", "app", "", "", false),
            q(2, "b.example.com", "AAAA", "rule", "NXDOMAIN", "", false),
            q(3, "c.example.org", "A", "direct", "", "", true),
            q(4, "d.example.org", "A", "proxy", "", "dial udp: i/o timeout", false),
        ];
        let shown = |f: &Filters| queries.iter().filter(|x| f.matcher()(x)).map(|x| x.id).collect::<Vec<_>>();
        let mut filters = Filters { status: Status::Failed, ..Default::default() };
        assert_eq!(shown(&filters), [2, 4]);
        filters.status = Status::Cached;
        assert_eq!(shown(&filters), [3]);
        filters.status = Status::All;
        filters.query = "domain:example.org -initiator:直连".into();
        assert_eq!(shown(&filters), [4]);
        filters.query = "type:=A 198.18".into();
        assert_eq!(shown(&filters), [1, 3]);
        assert_eq!(failure_title(&queries[1]), "域名不存在");
        assert_eq!(failure_title(&queries[3]), "查询超时");
        let mut blocked = q(5, "ad.example", "A", "app", "NXDOMAIN", "", false);
        blocked.upstream = "rcode://name_error".into();
        assert_eq!(failure_title(&blocked), "被规则拦截");
        assert_eq!(queries[1].summary(), "NXDOMAIN");
        assert_eq!(initiator_label("something"), "其他");
    }
}
