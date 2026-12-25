//! views/usage (v0.9.6 `58bf395f`, `2cc4f111`): 流量统计 — the period's
//! summary card, its bars and the rankings by app, domain and node, an item's
//! detail and a full list. The worker reads the database; this module keeps
//! what the page has picked and lays the reads out for the window.

use crate::usage::{self, Detail, Dimension, Period, Range, Rank, Sum};
use chrono::{Datelike, NaiveDate};

/// The rankings the page shows (_dimensions).
pub const DIMENSIONS: [Dimension; 3] = [Dimension::App, Dimension::Domain, Dimension::Node];

/// What the page has picked; kept while the program runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub offset: i64,
    pub selected: Option<usize>,
    /// The day the page was read on, so midnight starts a new one.
    pub today: Option<NaiveDate>,
    /// The detail sheet's item.
    pub detail: Option<(Dimension, String)>,
    /// The full list (UsageAllView) and its query.
    pub all: Option<(Dimension, String)>,
}

/// Everything 流量统计 shows, read at once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub recording: bool,
    /// Whether anything is stored; only read while recording is off.
    pub recorded: bool,
    pub period: Option<Period>,
    pub range: Option<Range>,
    pub today: NaiveDate,
    pub selected: Option<usize>,
    pub bars: Vec<Sum>,
    /// One day of the range, or all of it.
    pub from: i64,
    pub to: i64,
    pub tops: Vec<(Dimension, Vec<Rank>, usize)>,
    pub detail: Option<(Dimension, String, Detail)>,
    pub all: Option<(Dimension, String, Vec<Rank>, bool, Sum)>,
    pub error: String,
}

/// Reads the page from the database.
pub fn read(db: &usage::Db, state: &State, period: Period, recording: bool, today: NaiveDate) -> View {
    let range = Range::new(period, state.offset, today);
    // An hour has only its total stored, so the rankings stay on its day.
    let day = match (period, state.selected) {
        (Period::Day, _) | (_, None) => None,
        (_, Some(index)) => Some(usage::day_of(range.date_of_bar(index))),
    };
    let (from, to) = (day.unwrap_or(range.from()), day.unwrap_or(range.to()));
    let mut view = View { recording, period: Some(period), range: Some(range), today, selected: state.selected, from, to, ..Default::default() };
    let result = (|| -> anyhow::Result<()> {
        view.recorded = recording || db.recorded()?;
        view.bars = usage::bars(db, &range)?;
        for dimension in DIMENSIONS {
            let (rows, count) = usage::top(db, dimension, from, to)?;
            view.tops.push((dimension, rows, count));
        }
        if let Some((dimension, name)) = &state.detail {
            view.detail = Some((*dimension, name.clone(), usage::detail(db, *dimension, name, &range, from, to)?));
        }
        if let Some((dimension, query)) = &state.all {
            let (rows, more) = usage::all(db, *dimension, from, to, query)?;
            let total = usage::sum_of(db.days(from, to)?.values());
            view.all = Some((*dimension, query.clone(), rows, more, total));
        }
        Ok(())
    })();
    if let Err(error) = result {
        view.error = format!("{error:#}");
    }
    view
}

/// The page with no database to read: its error instead of loading for good.
pub fn unread(state: &State, period: Period, recording: bool, today: NaiveDate, error: String) -> View {
    let range = Range::new(period, state.offset, today);
    View {
        recording,
        recorded: true,
        period: Some(period),
        range: Some(range),
        today,
        bars: vec![Sum::default(); range.bar_count()],
        from: range.from(),
        to: range.to(),
        tops: DIMENSIONS.iter().map(|d| (*d, Vec::new(), 0)).collect(),
        error,
        ..Default::default()
    }
}

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
const MONTHS_FR: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
const MONTHS_RU: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];

/// intl DateFormat.E: the weekday, short.
pub fn weekday(date: NaiveDate) -> String {
    let i = date.weekday().num_days_from_monday() as usize;
    match crate::i18n::active() {
        "zh" => ["周一", "周二", "周三", "周四", "周五", "周六", "周日"][i],
        "ja" => ["月", "火", "水", "木", "金", "土", "日"][i],
        "ko" => ["월", "화", "수", "목", "금", "토", "일"][i],
        "es" => ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"][i],
        "fr" => ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."][i],
        "ru" => ["пн", "вт", "ср", "чт", "пт", "сб", "вс"][i],
        _ => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][i],
    }
    .to_string()
}

/// intl DateFormat ccccc: the narrow weekday.
pub fn weekday_narrow(date: NaiveDate) -> String {
    let i = date.weekday().num_days_from_monday() as usize;
    match crate::i18n::active() {
        "zh" => ["一", "二", "三", "四", "五", "六", "日"][i],
        "ja" => ["月", "火", "水", "木", "金", "土", "日"][i],
        "ko" => ["월", "화", "수", "목", "금", "토", "일"][i],
        "es" => ["L", "M", "X", "J", "V", "S", "D"][i],
        "fr" => ["L", "M", "M", "J", "V", "S", "D"][i],
        "ru" => ["П", "В", "С", "Ч", "П", "С", "В"][i],
        _ => ["M", "T", "W", "T", "F", "S", "S"][i],
    }
    .to_string()
}

/// usageRecentProvider: the week to today, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub today: NaiveDate,
    pub days: Vec<Sum>,
    pub error: bool,
}

/// UsageTodayCard: today's total and the week's bars.
pub fn apply_recent(window: &crate::AppWindow, recent: Option<&Recent>) {
    use slint::{ComponentHandle, ModelRc, VecModel};
    thread_local! {
        static SHOWN: std::cell::RefCell<Option<(Option<Recent>, &'static str)>> = const { std::cell::RefCell::new(None) };
    }
    let key = (recent.cloned(), crate::i18n::active());
    if SHOWN.with(|s| s.borrow().as_ref() == Some(&key)) {
        return;
    }
    SHOWN.with(|s| *s.borrow_mut() = Some(key));
    let g = window.global::<crate::Usage>();
    let Some(recent) = recent.filter(|r| !r.error && !r.days.is_empty()) else {
        g.set_today_ready(false);
        g.set_today_error(recent.is_some_and(|r| r.error));
        return;
    };
    let today = recent.days.last().copied().unwrap_or_default();
    let (value, unit) = traffic_parts(today.total());
    g.set_today_value(value.into());
    g.set_today_unit(unit.into());
    g.set_today_bars(ModelRc::new(VecModel::from(bar_items(&recent.days))));
    let count = recent.days.len() as i64;
    let labels: Vec<slint::SharedString> = (0..count)
        .map(|i| {
            if i == count - 1 {
                crate::i18n::t("今").into_owned().into()
            } else {
                weekday_narrow(recent.today - chrono::Duration::days(count - 1 - i)).into()
            }
        })
        .collect();
    g.set_today_labels(ModelRc::new(VecModel::from(labels)));
    g.set_today_error(false);
    g.set_today_ready(true);
}

/// intl DateFormat.MMMd: month and day.
pub fn month_day(date: NaiveDate) -> String {
    let (m, d) = (date.month() as usize, date.day());
    match crate::i18n::active() {
        "zh" | "ja" => format!("{m}月{d}日"),
        "ko" => format!("{m}월 {d}일"),
        "es" => format!("{d} {}", MONTHS_ES[m - 1]),
        "fr" => format!("{d} {}", MONTHS_FR[m - 1]),
        "ru" => format!("{d} {}", MONTHS_RU[m - 1]),
        _ => format!("{} {d}", MONTHS_EN[m - 1]),
    }
}

/// intl DateFormat.yMMM: month and year.
fn year_month(date: NaiveDate) -> String {
    let (y, m) = (date.year(), date.month() as usize);
    match crate::i18n::active() {
        "zh" | "ja" => format!("{y}年{m}月"),
        "ko" => format!("{y}년 {m}월"),
        "es" => format!("{} {y}", MONTHS_ES[m - 1]),
        "fr" => format!("{} {y}", MONTHS_FR[m - 1]),
        "ru" => format!("{} {y} г.", MONTHS_RU[m - 1]),
        _ => format!("{} {y}", MONTHS_EN[m - 1]),
    }
}

/// _usageRangeName: today, yesterday, this or last week or month.
fn range_name(range: &Range) -> Option<String> {
    let text = match (range.period, range.offset) {
        (Period::Day, 0) => "今天",
        (Period::Day, 1) => "昨天",
        (Period::Week, 0) => "本周",
        (Period::Week, 1) => "上周",
        (Period::Month, 0) => "本月",
        (Period::Month, 1) => "上月",
        _ => return None,
    };
    Some(crate::i18n::t(text).into_owned())
}

/// usageRangeDates.
pub fn range_dates(range: &Range) -> String {
    match range.period {
        Period::Day => format!("{} {}", month_day(range.first), weekday(range.first)),
        Period::Week => format!("{} – {}", month_day(range.first), month_day(range.last)),
        Period::Month => year_month(range.first),
    }
}

/// usageRangeTitle.
pub fn range_title(range: &Range) -> String {
    range_name(range).unwrap_or_else(|| range_dates(range))
}

/// _usageRangeAge: how far back a range without a name is.
fn range_age(range: &Range) -> String {
    let text = match range.period {
        Period::Day => "{} 天前",
        Period::Week => "{} 周前",
        Period::Month => "{} 个月前",
    };
    crate::i18n::tf(text, &[&range.offset])
}

/// usageBarName: an hour of the day, or a day of the week or month.
pub fn bar_name(range: &Range, index: usize) -> String {
    let date = range.date_of_bar(index);
    if range.period == Period::Day {
        format!("{} {index}:00 – {}:00", month_day(date), index + 1)
    } else {
        format!("{} {}", month_day(date), weekday(date))
    }
}

/// _Header: the title, and what lies under it.
pub fn header(range: &Range, selected: Option<usize>) -> (String, String) {
    let title = range_title(range);
    match selected {
        Some(index) => (bar_name(range, index), title),
        None => {
            let subtitle = if range_name(range).is_none() { range_age(range) } else { range_dates(range) };
            (title, subtitle)
        }
    }
}

/// _AxisLabel: every few hours or days, or each weekday.
pub fn axis_label(range: &Range, index: usize, wide: bool, today: NaiveDate) -> String {
    match range.period {
        Period::Day => if index % if wide { 3 } else { 6 } == 0 { index.to_string() } else { String::new() },
        Period::Week => {
            let date = range.date_of_bar(index);
            if date == today { crate::i18n::t("今天").into_owned() } else { weekday(date) }
        }
        Period::Month => if index % if wide { 5 } else { 7 } == 0 { (index + 1).to_string() } else { String::new() },
    }
}

/// The scope the rankings name: the hour's whole day, the picked day, or the range.
pub fn scope(view: &View) -> (String, Option<String>) {
    let Some(range) = view.range.as_ref() else { return (String::new(), None) };
    let hour = range.period == Period::Day && view.selected.is_some();
    let note = hour.then(|| crate::i18n::tf("{}全天", &[&range_title(range)]));
    let scope = note.clone().unwrap_or_else(|| match view.selected {
        None => range_title(range),
        Some(index) => bar_name(range, index),
    });
    (scope, note)
}

/// dashboardTraffic, split into the figure and its unit.
pub fn traffic_parts(bytes: i64) -> (String, String) {
    let text = crate::api::bytes(bytes.max(0) as u64);
    match text.split_once(' ') {
        Some((value, unit)) => (value.to_string(), unit.to_string()),
        None => (text, String::new()),
    }
}

pub fn traffic(bytes: i64) -> String {
    crate::api::bytes(bytes.max(0) as u64)
}

/// The name a row shows, translated.
pub fn shown(dimension: Dimension, name: &str) -> String {
    let text = usage::shown_name(dimension, name);
    if name.is_empty() || (dimension == Dimension::Node && name == "DIRECT") {
        crate::i18n::t(&text).into_owned()
    } else {
        text
    }
}

/// The "全部…" row's label.
pub fn all_label(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::App => "全部应用",
        Dimension::Domain | Dimension::Host => "全部域名",
        Dimension::Node => "全部节点",
    }
}

/// The detail sheet's title.
pub fn detail_title(dimension: Dimension) -> &'static str {
    match dimension {
        Dimension::App => "应用详情",
        Dimension::Domain | Dimension::Host => "域名详情",
        Dimension::Node => "节点详情",
    }
}

fn sum_view(sum: &Sum) -> crate::UsageSumView {
    let (total, unit) = traffic_parts(sum.total());
    crate::UsageSumView {
        total: total.into(),
        unit: unit.into(),
        down: traffic(sum.down()).into(),
        up: traffic(sum.up()).into(),
        percent: sum.proxy_percent() as i32,
        empty: sum.total() == 0,
        proxy: traffic(sum.proxy()).into(),
        direct: traffic(sum.direct()).into(),
    }
}

fn bar_items(bars: &[Sum]) -> Vec<crate::UsageBarItem> {
    let peak = bars.iter().map(Sum::total).max().unwrap_or(0).max(1) as f32;
    bars.iter()
        .map(|bar| crate::UsageBarItem {
            total: bar.total() as f32 / peak,
            proxy: if bar.total() == 0 { 0.0 } else { bar.proxy() as f32 / bar.total() as f32 },
        })
        .collect()
}

fn rank_items(dimension: Dimension, rows: &[Rank]) -> Vec<crate::UsageRankItem> {
    let largest = usage::largest(rows).max(1) as f32;
    rows.iter()
        .map(|row| {
            let shown = shown(dimension, &row.name);
            crate::UsageRankItem {
                name: row.name.as_str().into(),
                // The names folded together have no one item to open.
                folded: row.name.is_empty() && dimension != Dimension::App,
                mark: if dimension == Dimension::App {
                    shown.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into()
                } else {
                    Default::default()
                },
                shown: shown.into(),
                traffic: traffic(row.total()).into(),
                fraction: row.total() as f32 / largest,
            }
        })
        .collect()
}

fn model<T: Clone + 'static>(items: Vec<T>) -> slint::ModelRc<T> {
    slint::ModelRc::new(slint::VecModel::from(items))
}

/// Fills the Usage global from what the worker read.
pub fn apply(window: &crate::AppWindow, view: Option<&View>, concord: bool) {
    use slint::ComponentHandle;
    thread_local! {
        static SHOWN: std::cell::RefCell<Option<(Option<View>, bool, &'static str)>> = const { std::cell::RefCell::new(None) };
    }
    // Rebuilt only when the read changes, so the lists keep their place.
    let key = (view.cloned(), concord, crate::i18n::active());
    if SHOWN.with(|s| s.borrow().as_ref() == Some(&key)) {
        return;
    }
    SHOWN.with(|s| *s.borrow_mut() = Some(key));
    let g = window.global::<crate::Usage>();
    g.set_concord(concord);
    let Some(view) = view else {
        g.set_ready(false);
        return;
    };
    let (Some(range), Some(period)) = (view.range.as_ref(), view.period) else {
        g.set_ready(false);
        return;
    };
    g.set_ready(true);
    g.set_recording(view.recording);
    g.set_recorded(view.recorded);
    g.set_error(view.error.as_str().into());
    g.set_period(period.id().into());
    g.set_week(period == Period::Week);
    let (title, subtitle) = header(range, view.selected);
    g.set_title(title.into());
    g.set_subtitle(subtitle.into());
    g.set_can_newer(range.offset > 0);
    let sum = match view.selected {
        Some(index) if index < view.bars.len() => view.bars[index],
        _ => usage::sum_of(view.bars.iter()),
    };
    g.set_sum(sum_view(&sum));
    g.set_peak(traffic(view.bars.iter().map(Sum::total).max().unwrap_or(0)).into());
    g.set_bars(model(bar_items(&view.bars)));
    // usage_bars.dart: the bars and the ring spring to what was read.
    crate::usage_bars::set_bars(window, crate::usage_bars::Which::Main, range, &view.bars);
    crate::usage_bars::set_ring(window, crate::usage_bars::Which::Main, "main", &sum);
    let axis = |wide: bool| model((0..view.bars.len()).map(|i| axis_label(range, i, wide, view.today).into()).collect::<Vec<slint::SharedString>>());
    g.set_axis_narrow(axis(false));
    g.set_axis_wide(axis(true));
    g.set_selected(view.selected.map_or(-1, |i| i as i32));
    let (scope, note) = scope(view);
    g.set_note(note.unwrap_or_default().into());
    g.set_rankings(model(
        view.tops
            .iter()
            .map(|(dimension, rows, count)| crate::UsageRanking {
                id: dimension.id().into(),
                title: crate::i18n::t(dimension.title()).as_ref().into(),
                rows: model(rank_items(*dimension, rows)),
                all_label: crate::i18n::t(all_label(*dimension)).as_ref().into(),
                count: count.to_string().into(),
                more: *count > rows.len(),
            })
            .collect(),
    ));
    match &view.detail {
        Some((dimension, name, detail)) => {
            let shown = shown(*dimension, name);
            g.set_detail_ready(true);
            g.set_detail_title(crate::i18n::t(detail_title(*dimension)).as_ref().into());
            g.set_detail_mark(if *dimension == Dimension::App {
                shown.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into()
            } else {
                Default::default()
            });
            g.set_detail_raw(if *dimension == Dimension::App && shown != *name { name.as_str().into() } else { Default::default() });
            g.set_detail_name(shown.into());
            g.set_detail_share(crate::i18n::tf("占 {}%", &[&detail.share]).into());
            g.set_detail_scope(scope.as_str().into());
            g.set_detail_sum(sum_view(&detail.sum));
            g.set_detail_bars(model(bar_items(&detail.bars)));
            // Another item's detail is a new page, whose bars start at rest.
            let owner = format!("{}\n{}", dimension.id(), name);
            if g.get_detail_owner().as_str() != owner {
                crate::usage_bars::forget(window, crate::usage_bars::Which::Detail);
                g.set_detail_owner(owner.as_str().into());
            }
            crate::usage_bars::set_bars(window, crate::usage_bars::Which::Detail, range, &detail.bars);
            crate::usage_bars::set_ring(window, crate::usage_bars::Which::Detail, &owner, &detail.sum);
            // _Card._selected: the day the figures are of.
            let selected = (view.from == view.to)
                .then(|| (0..detail.bars.len()).find(|i| usage::day_of(range.date_of_bar(*i)) == view.from))
                .flatten();
            g.set_detail_selected(selected.map_or(-1, |i| i as i32));
            g.set_detail_parts(model(
                detail
                    .parts
                    .iter()
                    .map(|(other, rows)| crate::UsageRanking {
                        id: other.id().into(),
                        title: crate::i18n::t(other.title()).as_ref().into(),
                        rows: model(rank_items(*other, rows)),
                        all_label: Default::default(),
                        count: Default::default(),
                        more: false,
                    })
                    .collect(),
            ));
        }
        None => {
            g.set_detail_ready(false);
            if !g.get_detail_owner().is_empty() {
                crate::usage_bars::forget(window, crate::usage_bars::Which::Detail);
                g.set_detail_owner(Default::default());
            }
        }
    }
    match &view.all {
        Some((dimension, query, rows, more, total)) => {
            g.set_all_ready(true);
            g.set_all_id(dimension.id().into());
            g.set_all_title(crate::i18n::t(dimension.title()).as_ref().into());
            g.set_all_scope(scope.into());
            g.set_all_total(traffic(total.total()).into());
            g.set_all_rows(model(rank_items(*dimension, rows)));
            g.set_all_more(*more);
            g.set_all_query(query.as_str().into());
        }
        None => {
            g.set_all_ready(false);
            g.set_all_rows(model(Vec::new()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_name_the_near_periods_and_date_the_rest() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let day = Range::new(Period::Day, 0, today);
        assert_eq!(header(&day, None), ("今天".to_string(), "12月18日 周五".to_string()));
        assert_eq!(header(&day, Some(9)).0, "12月18日 9:00 – 10:00");
        let old = Range::new(Period::Day, 3, today);
        assert_eq!(header(&old, None), ("12月15日 周二".to_string(), "3 天前".to_string()));
        let week = Range::new(Period::Week, 0, today);
        assert_eq!(range_dates(&week), "12月14日 – 12月20日");
        assert_eq!(axis_label(&week, 4, false, today), "今天");
        assert_eq!(axis_label(&week, 0, false, today), "周一");
        let month = Range::new(Period::Month, 2, today);
        assert_eq!(range_title(&month), "2026年10月");
        assert_eq!(axis_label(&month, 7, false, today), "8");
        assert_eq!(axis_label(&month, 6, false, today), "");
        assert_eq!(traffic_parts(1536), ("1.5".to_string(), "KB".to_string()));
    }
}
