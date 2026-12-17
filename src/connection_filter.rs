//! What narrows the connections list (lib/models/connection_query.dart,
//! lib/features/connection/connection_filters.dart): one status, values
//! picked on the facets, conditions on fields, and the search text. One
//! field's conditions widen each other, different fields narrow, and an
//! excluding condition drops what it holds whatever else holds.
use crate::connection_log::Tracker;
use std::collections::BTreeMap;

/// ConnectionStatus: the first keeps all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    #[default]
    All,
    Active,
    Failed,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::All, Status::Active, Status::Failed];

    pub fn holds(self, tracker: &Tracker) -> bool {
        match self {
            Status::All => true,
            Status::Active => tracker.is_active(),
            Status::Failed => tracker.failure.is_some(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::All => "全部",
            Status::Active => "活动",
            Status::Failed => "失败",
        }
    }

    /// emptyLabel: the list's own empty state for a status alone.
    pub fn empty_label(self) -> &'static str {
        match self {
            Status::All => "暂无连接",
            Status::Active => "暂无活动连接",
            Status::Failed => "暂无失败的连接",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Status::All => "all",
            Status::Active => "active",
            Status::Failed => "failed",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// ConnectionOrder: what the list ranks by, highest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Time,
    Total,
    Speed,
}

impl Order {
    pub const ALL: [Order; 3] = [Order::Time, Order::Total, Order::Speed];

    pub fn key(self) -> &'static str {
        match self {
            Order::Time => "time",
            Order::Total => "total",
            Order::Speed => "speed",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Order::Time => "时间",
            Order::Total => "总流量",
            Order::Speed => "速度",
        }
    }
}

/// ConnectionField, named in a query as in `host:github.com`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Host,
    App,
    Exit,
    Rule,
    Net,
    Ip,
}

fn meta<'a>(tracker: &'a Tracker, key: &str) -> &'a str {
    tracker.metadata[key].as_str().unwrap_or("")
}

fn port(tracker: &Tracker, key: &str) -> String {
    let value = &tracker.metadata[key];
    value.as_str().map(str::to_owned).unwrap_or_else(|| value.as_u64().map(|p| p.to_string()).unwrap_or_default())
}

/// TrackerInfo.title: the host, else the destination address.
pub fn title(tracker: &Tracker) -> String {
    let host = meta(tracker, "host");
    if host.is_empty() { meta(tracker, "destinationIP") } else { host }.to_string()
}

/// trackerRuleText: `RULE(payload)`, or what routed a connection no rule named.
pub fn rule_text(tracker: &Tracker) -> String {
    if !tracker.rule.is_empty() {
        return if tracker.rule_payload.is_empty() {
            tracker.rule.clone()
        } else {
            format!("{}({})", tracker.rule, tracker.rule_payload)
        };
    }
    let global = meta(tracker, "specialProxy").is_empty() && tracker.chains.last().is_some_and(|c| c == "GLOBAL");
    if global { "全局模式" } else { "未经规则" }.to_string()
}

impl Field {
    pub const ALL: [Field; 6] = [Field::Host, Field::App, Field::Exit, Field::Rule, Field::Net, Field::Ip];

    pub fn name(self) -> &'static str {
        match self {
            Field::Host => "host",
            Field::App => "app",
            Field::Exit => "exit",
            Field::Rule => "rule",
            Field::Net => "net",
            Field::Ip => "ip",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Field::Host => "主机",
            Field::App => "应用",
            Field::Exit => "出口",
            Field::Rule => "规则",
            Field::Net => "协议",
            Field::Ip => "IP",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }

    pub fn values_of(self, tracker: &Tracker) -> Vec<String> {
        match self {
            Field::Host => vec![meta(tracker, "host").into(), title(tracker)],
            Field::App => vec![meta(tracker, "process").into(), meta(tracker, "processPath").into()],
            Field::Exit => tracker.chains.clone(),
            Field::Rule => vec![rule_text(tracker)],
            Field::Net => vec![meta(tracker, "network").into()],
            Field::Ip => vec![meta(tracker, "destinationIP").into(), meta(tracker, "sourceIP").into()],
        }
    }
}

/// RecordCondition: inside a field's text, or (`=`) all of one value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub field: Field,
    pub value: String,
    pub excludes: bool,
    pub equals: bool,
}

impl Condition {
    pub fn holds(&self, tracker: &Tracker) -> bool {
        let needle = self.value.to_lowercase();
        let values = self.field.values_of(tracker);
        if self.equals {
            values.iter().any(|v| v.to_lowercase() == needle)
        } else {
            values.join("\n").to_lowercase().contains(&needle)
        }
    }

    /// The query text that reads back as this condition.
    pub fn text(&self) -> String {
        let quoted = if self.value.contains(char::is_whitespace) { format!("\"{}\"", self.value) } else { self.value.clone() };
        format!("{}{}:{}{quoted}", if self.excludes { "-" } else { "" }, self.field.name(), if self.equals { "=" } else { "" })
    }

    /// The operator label beside a condition chip.
    pub fn operator_label(&self) -> &'static str {
        match (self.excludes, self.equals) {
            (false, false) => "包含",
            (false, true) => "等于",
            (true, false) => "不包含",
            (true, true) => "不等于",
        }
    }
}

/// ConnectionQuery.parse: the conditions read out of a search, and the rest.
/// A value in quotes may hold spaces and runs to the end unclosed.
pub fn parse_query(query: &str) -> (Vec<Condition>, String) {
    let (found, rest) = parse_fields(query, Field::from_name);
    (found.into_iter().map(|(field, value, excludes, equals)| Condition { field, value, excludes, equals }).collect(), rest)
}

/// The query syntax over any fields: `name:value`, `-` to exclude, `=` for a
/// whole value, quotes for spaces. Each found is (field, value, excludes, equals).
pub fn parse_fields<F>(query: &str, lookup: impl Fn(&str) -> Option<F>) -> (Vec<(F, String, bool, bool)>, String) {
    let mut conditions = Vec::new();
    let mut rest = Vec::new();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i;
        let excludes = chars[j] == '-';
        if excludes {
            j += 1;
        }
        let name_start = j;
        while j < chars.len() && chars[j].is_ascii_alphabetic() {
            j += 1;
        }
        let name: String = chars[name_start..j].iter().collect();
        let field = lookup(&name).filter(|_| j < chars.len() && chars[j] == ':');
        if let Some(field) = field {
            j += 1;
            let equals = j < chars.len() && chars[j] == '=';
            if equals {
                j += 1;
            }
            let value: Option<String> = if j < chars.len() && chars[j] == '"' {
                let from = j + 1;
                let mut k = from;
                while k < chars.len() && chars[k] != '"' {
                    k += 1;
                }
                let value = chars[from..k].iter().collect();
                j = (k + 1).min(chars.len());
                Some(value)
            } else if j < chars.len() && !chars[j].is_whitespace() && chars[j] != '"' && chars[j] != '=' {
                let from = j;
                while j < chars.len() && !chars[j].is_whitespace() {
                    j += 1;
                }
                Some(chars[from..j].iter().collect())
            } else {
                None
            };
            if let Some(value) = value {
                let value = value.trim().to_string();
                if !value.is_empty() {
                    conditions.push((field, value, excludes, equals));
                }
                i = j;
                continue;
            }
        }
        // Not a condition: the word stays in the search text.
        let mut k = start;
        while k < chars.len() && !chars[k].is_whitespace() {
            k += 1;
        }
        rest.push(chars[start..k].iter().collect::<String>());
        i = k;
    }
    (conditions, rest.join(" "))
}

/// FieldDraft.suggestionsOf: the values the items hold most, those holding
/// `text` if any, up to `limit`, with how many hold each.
pub fn suggestions<I: IntoIterator<Item = Vec<String>>>(values: I, text: &str, limit: usize) -> Vec<(String, usize)> {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for item in values {
        for value in item {
            if !value.is_empty() {
                *counts.entry(value).or_default() += 1;
            }
        }
    }
    let mut sorted: Vec<(String, usize)> = counts.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let needle = text.trim().to_lowercase();
    sorted.into_iter().filter(|(v, _)| v.to_lowercase().contains(&needle)).take(limit).collect()
}

/// The draft a condition dialog reads: its field, how it matches and the value.
pub fn draft_parts(a: &str) -> (&str, bool, bool) {
    let (field, operator) = a.split_once(':').unwrap_or((a, "contains"));
    (field, operator.starts_with("not-"), operator.ends_with("equals"))
}

/// RecordFacetKind for connections: the chips that open their values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Facet {
    App,
    Exit,
    Rule,
    Net,
}

impl Facet {
    pub const ALL: [Facet; 4] = [Facet::App, Facet::Exit, Facet::Rule, Facet::Net];

    pub fn key(self) -> &'static str {
        match self {
            Facet::App => "app",
            Facet::Exit => "exit",
            Facet::Rule => "rule",
            Facet::Net => "net",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == key)
    }

    /// RecordFacetKind's name, as the filters are kept.
    pub fn kind(self) -> &'static str {
        match self {
            Facet::App => "app",
            Facet::Exit => "proxy",
            Facet::Rule => "rule",
            Facet::Net => "network",
        }
    }

    pub fn from_kind(kind: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.kind() == kind)
    }

    pub fn label(self) -> &'static str {
        self.field().label()
    }

    /// The field a picked value widens, as an equals condition on it would.
    pub fn field(self) -> Field {
        match self {
            Facet::App => Field::App,
            Facet::Exit => Field::Exit,
            Facet::Rule => Field::Rule,
            Facet::Net => Field::Net,
        }
    }

    /// trackerInfoFacets.
    pub fn values_of(self, tracker: &Tracker) -> Vec<String> {
        match self {
            Facet::App => vec![meta(tracker, "process").into()],
            Facet::Exit => tracker.chains.clone(),
            Facet::Rule => vec![if tracker.rule.is_empty() { rule_text(tracker) } else { tracker.rule.clone() }],
            Facet::Net => vec![meta(tracker, "network").into()],
        }
    }

    pub fn value_label(self, value: &str) -> String {
        if self == Facet::Net { value.to_uppercase() } else { value.to_string() }
    }
}

/// TrackerInfo.searchFields.
fn search_text(tracker: &Tracker) -> String {
    let mut fields: Vec<String> = [
        "network",
        "host",
        "destinationIP",
        "sourceIP",
        "process",
        "processPath",
        "remoteDestination",
        "destinationIPASN",
        "specialProxy",
        "specialRules",
    ]
    .iter()
    .map(|k| meta(tracker, k).to_string())
    .collect();
    fields.push(port(tracker, "destinationPort"));
    fields.push(port(tracker, "sourcePort"));
    fields.extend(tracker.metadata["destinationGeoIP"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)));
    fields.push(tracker.rule.clone());
    fields.push(tracker.rule_payload.clone());
    if tracker.rule.is_empty() {
        fields.push(rule_text(tracker));
    }
    fields.extend(tracker.chains.iter().cloned());
    fields.join("\n").to_lowercase()
}

/// ConditionFilterController for connections.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub status: Status,
    /// The order asked for; [Filters::shown_order] is the one that holds.
    pub order: Order,
    pub conditions: Vec<Condition>,
    /// Values picked on the facets.
    pub picked: Vec<(Facet, String)>,
    pub query: String,
}

impl Filters {
    /// ConnectionFilterController.orders: failed rows carry no traffic, so
    /// they keep to time.
    pub fn orders(&self) -> &'static [Order] {
        match self.status {
            Status::All => &[Order::Time, Order::Total],
            Status::Active => &Order::ALL,
            Status::Failed => &[],
        }
    }

    /// shownOrder.
    pub fn shown_order(&self) -> Order {
        match (self.status, self.order) {
            (Status::Failed, _) => Order::Time,
            (Status::All, Order::Speed) => Order::Total,
            (_, order) => order,
        }
    }

    /// ConditionFilterController.props, with the order.
    pub fn props(&self) -> crate::request_view::RecordFilterProps {
        use crate::request_view::{ConditionProps, FacetProps, RecordFilterProps};
        RecordFilterProps {
            status: Some(self.status.key().into()),
            order: self.order.key().into(),
            conditions: self
                .conditions
                .iter()
                .map(|c| ConditionProps {
                    field: c.field.name().into(),
                    value: c.value.clone(),
                    excludes: c.excludes,
                    matching: if c.equals { "equals" } else { "contains" }.into(),
                })
                .collect(),
            facets: self.picked.iter().map(|(f, v)| FacetProps { kind: f.kind().into(), value: v.clone() }).collect(),
        }
    }

    /// restore: what it does not know is left out; the search stays.
    pub fn restore(&mut self, props: &crate::request_view::RecordFilterProps) {
        self.status = props.status.as_deref().and_then(Status::from_key).unwrap_or_default();
        self.order = Order::from_key(props.order()).unwrap_or_default();
        self.conditions = props
            .conditions
            .iter()
            .filter_map(|c| {
                Some(Condition { field: Field::from_name(&c.field)?, value: c.value.clone(), excludes: c.excludes, equals: c.matching == "equals" })
            })
            .collect();
        self.picked = props.facets.iter().filter_map(|f| Some((Facet::from_kind(&f.kind)?, f.value.clone()))).collect();
    }

    /// isFiltering past the status: a search, a facet or a condition.
    pub fn narrows_past_status(&self) -> bool {
        !self.conditions.is_empty() || !self.picked.is_empty() || !self.query.trim().is_empty()
    }

    pub fn add_condition(&mut self, condition: Condition) {
        if !self.conditions.contains(&condition) {
            self.conditions.push(condition);
        }
    }

    pub fn toggle_pick(&mut self, facet: Facet, value: &str) {
        match self.picked.iter().position(|(f, v)| *f == facet && v == value) {
            Some(i) => {
                self.picked.remove(i);
            }
            None => self.picked.push((facet, value.to_string())),
        }
    }

    /// only: narrows a facet to one value, dropping the conditions that widened it.
    pub fn only(&mut self, facet: Facet, value: &str) {
        let field = facet.field();
        self.conditions.retain(|c| c.excludes || c.field != field);
        self.picked.retain(|(f, _)| *f != facet);
        self.picked.push((facet, value.to_string()));
    }

    pub fn clear_conditions(&mut self) {
        self.conditions.clear();
        self.picked.clear();
    }

    /// Whether a connection shows past the status, the facets, the conditions
    /// (the set ones and those typed in the search) and the search words.
    pub fn matcher(&self) -> impl Fn(&Tracker) -> bool + '_ {
        let (typed, text) = parse_query(&self.query);
        let terms: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
        let mut excluding: Vec<Condition> = Vec::new();
        let mut rows: BTreeMap<Field, Vec<Box<dyn Fn(&Tracker) -> bool + '_>>> = BTreeMap::new();
        for condition in self.conditions.iter().cloned().chain(typed) {
            if condition.excludes {
                excluding.push(condition);
            } else {
                rows.entry(condition.field).or_default().push(Box::new(move |t| condition.holds(t)));
            }
        }
        for (facet, value) in &self.picked {
            let facet = *facet;
            rows.entry(facet.field()).or_default().push(Box::new(move |t| facet.values_of(t).iter().any(|v| v == value)));
        }
        let status = self.status;
        move |tracker: &Tracker| {
            status.holds(tracker)
                && !excluding.iter().any(|c| c.holds(tracker))
                && rows.values().all(|any| any.iter().any(|holds| holds(tracker)))
                && (terms.is_empty() || {
                    let text = search_text(tracker);
                    terms.iter().all(|term| text.contains(term.as_str()))
                })
        }
    }

    /// The facet values the connections in the current status hold, with
    /// how many hold each, most first.
    pub fn facet_values<'a>(&self, facet: Facet, trackers: impl Iterator<Item = &'a Tracker>) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for tracker in trackers.filter(|t| self.status.holds(t)) {
            let mut seen = Vec::new();
            for value in facet.values_of(tracker) {
                if !value.is_empty() && !seen.contains(&value) {
                    *counts.entry(value.clone()).or_default() += 1;
                    seen.push(value);
                }
            }
        }
        let mut values: Vec<(String, usize)> = counts.into_iter().collect();
        values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        values
    }
}

/// offer: how many connections each status holds.
pub fn status_counts<'a>(trackers: impl Iterator<Item = &'a Tracker>) -> [usize; 3] {
    let mut counts = [0; 3];
    for tracker in trackers {
        for (i, status) in Status::ALL.into_iter().enumerate() {
            if status.holds(tracker) {
                counts[i] += 1;
            }
        }
    }
    counts
}

/// trackerRepeatKeyOf: under Failed, repeated dials to one target merge.
pub fn repeat_key(tracker: &Tracker) -> (String, String, String, String, String) {
    (
        tracker.failure.as_ref().map(|f| format!("{:?}", f.kind)).unwrap_or_default(),
        meta(tracker, "network").into(),
        title(tracker),
        port(tracker, "destinationPort"),
        meta(tracker, "process").into(),
    )
}

#[cfg(test)]
#[path = "connection_filter_tests.rs"]
mod tests;
