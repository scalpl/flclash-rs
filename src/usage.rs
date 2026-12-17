//! database/usage.dart and providers/usage.dart (v0.9.6 `58bf395f`): the
//! traffic Concord hands over in batches (`usage.take`), stored by day and
//! hour in a SQLite file of its own (`usage.sqlite`), so a backup of the app
//! carries no browsing history. Ranked by app, domain, host and node.

use anyhow::{Context, Result};
use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// usageHostsPerDay: a day keeps the names of its largest hosts only.
pub const HOSTS_PER_DAY: i64 = 1000;
/// _topCount: each ranking on the page.
pub const TOP_COUNT: usize = 5;
/// usageAllLimit: the most a full list shows.
pub const ALL_LIMIT: usize = 2000;
/// Concord's `CORE_NAME`, the app of the connections the core opens itself.
const CONCORD_CORE_NAME: &str = "concord";
const OPEN_DAY_MARK: &str = "openDay";
const BATCH_MARK: &str = "batch";

/// UsageSample: what one app moved to one host through one node in one slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// Milliseconds since the epoch, UTC.
    pub slot: i64,
    pub app: String,
    pub domain: String,
    pub host: String,
    pub node: String,
    pub direct: bool,
    pub up: i64,
    pub down: i64,
}

/// UsageBatch from `usage.take`: an id of 0 has nothing.
pub fn batch_of(value: &Value) -> (u64, Vec<Sample>) {
    let id = value["id"].as_u64().unwrap_or(0);
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_string();
    let samples = value["entries"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .map(|e| Sample {
                    slot: e["slot"].as_i64().unwrap_or(0),
                    app: text(e, "app"),
                    domain: text(e, "domain"),
                    host: text(e, "host"),
                    node: text(e, "node"),
                    direct: e["direct"].as_bool().unwrap_or(false),
                    up: e["up"].as_i64().unwrap_or(0),
                    down: e["down"].as_i64().unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();
    (id, samples)
}

/// UsageSum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub proxy_up: i64,
    pub proxy_down: i64,
    pub direct_up: i64,
    pub direct_down: i64,
}

impl Sum {
    pub fn up(&self) -> i64 {
        self.proxy_up + self.direct_up
    }
    pub fn down(&self) -> i64 {
        self.proxy_down + self.direct_down
    }
    pub fn proxy(&self) -> i64 {
        self.proxy_up + self.proxy_down
    }
    pub fn direct(&self) -> i64 {
        self.direct_up + self.direct_down
    }
    pub fn total(&self) -> i64 {
        self.proxy() + self.direct()
    }
    /// Rounded half up in integers, so a float error never decides a half.
    pub fn proxy_percent(&self) -> i64 {
        let total = self.total();
        if total == 0 { 0 } else { (self.proxy() * 200 + total) / (total * 2) }
    }
    fn of(direct: bool, up: i64, down: i64) -> Sum {
        if direct {
            Sum { direct_up: up, direct_down: down, ..Default::default() }
        } else {
            Sum { proxy_up: up, proxy_down: down, ..Default::default() }
        }
    }
}

impl std::ops::Add for Sum {
    type Output = Sum;
    fn add(self, o: Sum) -> Sum {
        Sum {
            proxy_up: self.proxy_up + o.proxy_up,
            proxy_down: self.proxy_down + o.proxy_down,
            direct_up: self.direct_up + o.direct_up,
            direct_down: self.direct_down + o.direct_down,
        }
    }
}

pub fn sum_of<'a>(sums: impl IntoIterator<Item = &'a Sum>) -> Sum {
    sums.into_iter().fold(Sum::default(), |total, sum| total + *sum)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dimension {
    App,
    Domain,
    Host,
    Node,
}

impl Dimension {
    pub fn id(self) -> &'static str {
        match self {
            Dimension::App => "app",
            Dimension::Domain => "domain",
            Dimension::Host => "host",
            Dimension::Node => "node",
        }
    }
    pub fn parse(id: &str) -> Option<Dimension> {
        [Dimension::App, Dimension::Domain, Dimension::Host, Dimension::Node].into_iter().find(|d| d.id() == id)
    }
    /// usageDimensionTitle.
    pub fn title(self) -> &'static str {
        match self {
            Dimension::App => "应用",
            Dimension::Domain => "域名",
            Dimension::Host => "主机名",
            Dimension::Node => "节点",
        }
    }
    /// usageDetailDimensions: what an item's detail ranks within it.
    pub fn detail_parts(self) -> &'static [Dimension] {
        match self {
            Dimension::App => &[Dimension::Domain, Dimension::Node],
            Dimension::Domain => &[Dimension::App, Dimension::Host, Dimension::Node],
            Dimension::Host | Dimension::Node => &[Dimension::App, Dimension::Domain],
        }
    }
}

/// UsageRank.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rank {
    pub name: String,
    pub up: i64,
    pub down: i64,
}

impl Rank {
    pub fn total(&self) -> i64 {
        self.up + self.down
    }
}

/// usageLargest: never below 1, so a bar's share never divides by zero.
pub fn largest(rows: &[Rank]) -> i64 {
    rows.iter().map(Rank::total).fold(1, i64::max)
}

/// usageShownName: an unknown app, the folded rest, and DIRECT by name.
pub fn shown_name(dimension: Dimension, name: &str) -> String {
    if name.is_empty() {
        return if dimension == Dimension::App { "未知" } else { "其他" }.to_string();
    }
    if dimension == Dimension::Node && name == "DIRECT" {
        return "直连".to_string();
    }
    name.to_string()
}

/// usageDay: a calendar day as `yyyymmdd`.
pub fn day_of(date: NaiveDate) -> i64 {
    date.year() as i64 * 10000 + date.month() as i64 * 100 + date.day() as i64
}

#[allow(dead_code)]
pub fn date_of(day: i64) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt((day / 10000) as i32, (day / 100 % 100) as u32, (day % 100) as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub fn id(self) -> &'static str {
        match self {
            Period::Day => "day",
            Period::Week => "week",
            Period::Month => "month",
        }
    }
    pub fn parse(id: &str) -> Period {
        match id {
            "week" => Period::Week,
            "month" => Period::Month,
            _ => Period::Day,
        }
    }
}

/// UsageRange: a day, a Monday-first week or a month, [offset] back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub period: Period,
    pub offset: i64,
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl Range {
    pub fn new(period: Period, offset: i64, today: NaiveDate) -> Range {
        let shift = |days: i64| today + chrono::Duration::days(days);
        let (first, last) = match period {
            Period::Day => (shift(-offset), shift(-offset)),
            Period::Week => {
                let monday = shift(-(today.weekday().num_days_from_monday() as i64) - 7 * offset);
                (monday, monday + chrono::Duration::days(6))
            }
            Period::Month => {
                let months = today.year() as i64 * 12 + today.month0() as i64 - offset;
                let first = NaiveDate::from_ymd_opt((months.div_euclid(12)) as i32, (months.rem_euclid(12) + 1) as u32, 1).unwrap_or(today);
                let next = NaiveDate::from_ymd_opt(((months + 1).div_euclid(12)) as i32, ((months + 1).rem_euclid(12) + 1) as u32, 1).unwrap_or(today);
                (first, next.pred_opt().unwrap_or(first))
            }
        };
        Range { period, offset, first, last }
    }
    pub fn from(&self) -> i64 {
        day_of(self.first)
    }
    pub fn to(&self) -> i64 {
        day_of(self.last)
    }
    pub fn bar_count(&self) -> usize {
        match self.period {
            Period::Day => 24,
            Period::Week => 7,
            Period::Month => self.last.day() as usize,
        }
    }
    pub fn date_of_bar(&self, index: usize) -> NaiveDate {
        if self.period == Period::Day { self.first } else { self.first + chrono::Duration::days(index as i64) }
    }
}

/// UsageDatabase.
pub struct Db {
    conn: Connection,
    own_app: String,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path).with_context(|| format!("打开流量统计数据库失败：{}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS usage_hours (day INTEGER NOT NULL, hour INTEGER NOT NULL, direct INTEGER NOT NULL, up INTEGER NOT NULL, down INTEGER NOT NULL, PRIMARY KEY (day, hour, direct));
             CREATE TABLE IF NOT EXISTS usage_records (day INTEGER NOT NULL, app TEXT NOT NULL, domain TEXT NOT NULL, host TEXT NOT NULL, node TEXT NOT NULL, direct INTEGER NOT NULL, up INTEGER NOT NULL, down INTEGER NOT NULL, PRIMARY KEY (day, app, domain, host, node, direct));
             CREATE TABLE IF NOT EXISTS usage_marks (name TEXT NOT NULL PRIMARY KEY, value INTEGER NOT NULL);",
        )?;
        let own_app = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "flclash-rs.exe".into());
        Ok(Db { conn, own_app })
    }

    #[cfg(test)]
    fn memory(own_app: &str) -> Db {
        let mut db = Db::open(Path::new(":memory:")).unwrap();
        db.own_app = own_app.into();
        db
    }

    /// The core's own connections count as this program's.
    fn name_sql(&self, dimension: Dimension) -> String {
        match dimension {
            Dimension::App => format!(
                "(CASE app WHEN '{CONCORD_CORE_NAME}' THEN '{}' ELSE app END)",
                self.own_app.replace('\'', "''")
            ),
            Dimension::Domain => "domain".into(),
            Dimension::Host => "host".into(),
            Dimension::Node => "node".into(),
        }
    }

    /// ingestAll: batches oldest first, in one transaction. Those stored but
    /// not acknowledged come again with the newest of them still among them,
    /// so everything up to the one marked as stored last is skipped.
    pub fn ingest_all(&mut self, batches: &[(u64, Vec<Sample>)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        let stored = mark(&tx, BATCH_MARK)?;
        let seen = batches.iter().position(|(id, _)| Some(*id as i64) == stored);
        let added: Vec<&(u64, Vec<Sample>)> =
            batches.iter().skip(seen.map_or(0, |i| i + 1)).filter(|(_, samples)| !samples.is_empty()).collect();
        let Some(last) = added.last() else {
            return Ok(());
        };
        let mut earliest: Option<i64> = None;
        let mut latest = 0;
        {
            let mut hours = tx.prepare(
                "INSERT INTO usage_hours (day, hour, direct, up, down) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (day, hour, direct) DO UPDATE SET up = up + excluded.up, down = down + excluded.down",
            )?;
            let mut records = tx.prepare(
                "INSERT INTO usage_records (day, app, domain, host, node, direct, up, down) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (day, app, domain, host, node, direct) DO UPDATE SET up = up + excluded.up, down = down + excluded.down",
            )?;
            for (_, samples) in &added {
                for sample in samples {
                    let Some(time) = Local.timestamp_millis_opt(sample.slot).single() else { continue };
                    let day = day_of(time.date_naive());
                    hours.execute(params![day, time.hour(), sample.direct, sample.up, sample.down])?;
                    let node = if sample.direct { "DIRECT" } else { sample.node.as_str() };
                    records.execute(params![day, sample.app, sample.domain, sample.host, node, sample.direct, sample.up, sample.down])?;
                    earliest = Some(earliest.map_or(day, |e: i64| e.min(day)));
                    latest = latest.max(day);
                }
            }
        }
        set_mark(&tx, BATCH_MARK, last.0 as i64)?;
        if let Some(earliest) = earliest {
            close_days_before(&tx, latest, earliest)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// recorded: anything at all is stored.
    pub fn recorded(&self) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM usage_hours LIMIT 1", [], |_| Ok(())).optional()?.is_some())
    }

    /// hours: each hour of [day].
    pub fn hours(&self, day: i64) -> Result<BTreeMap<i64, Sum>> {
        self.sums("SELECT hour, direct, SUM(up), SUM(down) FROM usage_hours WHERE day = ?1 GROUP BY hour, direct", &[&day])
    }

    /// days: each day of [from] to [to].
    pub fn days(&self, from: i64, to: i64) -> Result<BTreeMap<i64, Sum>> {
        self.sums("SELECT day, direct, SUM(up), SUM(down) FROM usage_hours WHERE day BETWEEN ?1 AND ?2 GROUP BY day, direct", &[&from, &to])
    }

    /// daysOf: each day of one item.
    pub fn days_of(&self, dimension: Dimension, name: &str, from: i64, to: i64) -> Result<BTreeMap<i64, Sum>> {
        let sql = format!(
            "SELECT day, direct, SUM(up), SUM(down) FROM usage_records WHERE day BETWEEN ?1 AND ?2 AND {} = ?3 GROUP BY day, direct",
            self.name_sql(dimension)
        );
        self.sums(&sql, &[&from, &to, &name])
    }

    fn sums(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<BTreeMap<i64, Sum>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(args, |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))?;
        let mut sums = BTreeMap::new();
        for row in rows {
            let (key, direct, up, down) = row?;
            let entry = sums.entry(key).or_insert_with(Sum::default);
            *entry = *entry + Sum::of(direct, up, down);
        }
        Ok(sums)
    }

    /// nameCount: how many names a ranking would have.
    pub fn name_count(&self, dimension: Dimension, from: i64, to: i64) -> Result<usize> {
        let sql = format!("SELECT COUNT(DISTINCT {}) FROM usage_records WHERE day BETWEEN ?1 AND ?2", self.name_sql(dimension));
        Ok(self.conn.query_row(&sql, params![from, to], |r| r.get::<_, i64>(0))? as usize)
    }

    /// ranking: largest first; the unknown name, if any, comes last. A name
    /// kept holds every one of [terms], ASCII case aside.
    pub fn ranking(
        &self,
        dimension: Dimension,
        from: i64,
        to: i64,
        within: Option<(Dimension, &str)>,
        terms: &[String],
        limit: Option<usize>,
    ) -> Result<Vec<Rank>> {
        let name = self.name_sql(dimension);
        let mut sql = format!("SELECT {name}, SUM(up), SUM(down) FROM usage_records WHERE day BETWEEN ?1 AND ?2");
        let mut args: Vec<rusqlite::types::Value> = vec![from.into(), to.into()];
        if let Some((other, value)) = within {
            args.push(value.to_string().into());
            sql += &format!(" AND {} = ?{}", self.name_sql(other), args.len());
        }
        for term in terms {
            let literal: String = term.chars().flat_map(|c| if matches!(c, '\\' | '%' | '_') { vec!['\\', c] } else { vec![c] }).collect();
            args.push(format!("%{literal}%").into());
            sql += &format!(" AND {name} LIKE ?{} ESCAPE '\\'", args.len());
        }
        sql += &format!(" GROUP BY {name} ORDER BY ({name} = '') ASC, SUM(up) + SUM(down) DESC, {name} ASC");
        if let Some(limit) = limit {
            sql += &format!(" LIMIT {limit}");
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args.iter()), |r| Ok(Rank { name: r.get(0)?, up: r.get(1)?, down: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// foldSmallHosts: drops the names of all but the [keep] largest hosts of
    /// [day]; their bytes stay with their domain, app and node.
    pub fn fold_small_hosts(&self, day: i64, keep: i64) -> Result<()> {
        fold_small_hosts(&self.conn, day, keep)
    }
}

fn mark(conn: &Connection, name: &str) -> Result<Option<i64>> {
    Ok(conn.query_row("SELECT value FROM usage_marks WHERE name = ?1", [name], |r| r.get(0)).optional()?)
}

fn set_mark(conn: &Connection, name: &str, value: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO usage_marks (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = excluded.value",
        params![name, value],
    )?;
    Ok(())
}

/// _closeDaysBefore: a host is judged only once its day is over, so one that
/// grows late in the day is not folded early.
fn close_days_before(conn: &Connection, latest: i64, earliest: i64) -> Result<()> {
    let open = mark(conn, OPEN_DAY_MARK)?.unwrap_or(earliest);
    if latest < open {
        return Ok(());
    }
    if latest > open {
        let days: Vec<i64> = conn
            .prepare("SELECT DISTINCT day FROM usage_records WHERE day >= ?1 AND day < ?2")?
            .query_map(params![open, latest], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for day in days {
            fold_small_hosts(conn, day, HOSTS_PER_DAY)?;
        }
    }
    set_mark(conn, OPEN_DAY_MARK, latest)
}

fn fold_small_hosts(conn: &Connection, day: i64, keep: i64) -> Result<()> {
    let small = "SELECT host FROM usage_records WHERE day = ?1 AND host <> '' GROUP BY host ORDER BY SUM(up + down) DESC, host LIMIT -1 OFFSET ?2";
    conn.execute(
        &format!(
            "INSERT INTO usage_records (day, app, domain, host, node, direct, up, down)
             SELECT day, app, domain, '', node, direct, SUM(up), SUM(down) FROM usage_records WHERE day = ?1 AND host IN ({small})
             GROUP BY day, app, domain, node, direct
             ON CONFLICT (day, app, domain, host, node, direct) DO UPDATE SET up = up + excluded.up, down = down + excluded.down"
        ),
        params![day, keep],
    )?;
    conn.execute(&format!("DELETE FROM usage_records WHERE day = ?1 AND host IN ({small})"), params![day, keep])?;
    Ok(())
}

/// usageBars: one sum for each bar of [range].
pub fn bars(db: &Db, range: &Range) -> Result<Vec<Sum>> {
    if range.period == Period::Day {
        let hours = db.hours(range.from())?;
        return Ok((0..range.bar_count() as i64).map(|h| hours.get(&h).copied().unwrap_or_default()).collect());
    }
    let days = db.days(range.from(), range.to())?;
    Ok((0..range.bar_count()).map(|i| days.get(&day_of(range.date_of_bar(i))).copied().unwrap_or_default()).collect())
}

/// usageTop: the largest few, and how many names there are.
pub fn top(db: &Db, dimension: Dimension, from: i64, to: i64) -> Result<(Vec<Rank>, usize)> {
    let rows = db.ranking(dimension, from, to, None, &[], Some(TOP_COUNT))?;
    let count = if rows.len() < TOP_COUNT { rows.len() } else { db.name_count(dimension, from, to)? };
    Ok((rows, count))
}

/// UsageDetail.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub sum: Sum,
    pub share: i64,
    pub bars: Vec<Sum>,
    pub parts: Vec<(Dimension, Vec<Rank>)>,
}

/// usageDetail: the numbers and rankings are of [from] to [to], one day of
/// [range] or all of it; the bars are always the whole range, which a day's
/// has none of.
pub fn detail(db: &Db, dimension: Dimension, name: &str, range: &Range, from: i64, to: i64) -> Result<Detail> {
    let days = db.days_of(dimension, name, range.from(), range.to())?;
    let all = db.days(from, to)?;
    let sum = sum_of(days.iter().filter(|(day, _)| **day >= from && **day <= to).map(|(_, s)| s));
    let total = sum_of(all.values()).total();
    let share = if sum.total() == 0 || total == 0 { 0 } else { ((sum.total() * 200 + total) / (total * 2)).max(1) };
    let bars = if range.period == Period::Day {
        Vec::new()
    } else {
        (0..range.bar_count()).map(|i| days.get(&day_of(range.date_of_bar(i))).copied().unwrap_or_default()).collect()
    };
    let mut parts = Vec::new();
    for other in dimension.detail_parts() {
        let rows = db.ranking(*other, from, to, Some((dimension, name)), &[], Some(TOP_COUNT))?;
        if rows.iter().any(|r| *other != Dimension::Host || !r.name.is_empty()) {
            parts.push((*other, rows));
        }
    }
    Ok(Detail { sum, share, bars, parts })
}

/// usageAll: domains are searched in the database; apps and nodes are few,
/// and are searched by how they are shown.
pub fn all(db: &Db, dimension: Dimension, from: i64, to: i64, query: &str) -> Result<(Vec<Rank>, bool)> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut rows = if dimension == Dimension::Domain {
        db.ranking(dimension, from, to, None, &terms, Some(ALL_LIMIT + 1))?
    } else {
        let rows = db.ranking(dimension, from, to, None, &[], None)?;
        rows.into_iter()
            .filter(|row| {
                let shown = crate::i18n::t(&shown_name(dimension, &row.name)).to_lowercase();
                let name = row.name.to_lowercase();
                terms.iter().all(|t| name.contains(t.as_str()) || shown.contains(t.as_str()))
            })
            .collect()
    };
    let more = rows.len() > ALL_LIMIT;
    rows.truncate(ALL_LIMIT);
    Ok((rows, more))
}

/// usageRecent: the last seven days, today last.
pub fn recent(db: &Db, today: NaiveDate) -> Result<Vec<Sum>> {
    let first = today - chrono::Duration::days(6);
    let days = db.days(day_of(first), day_of(today))?;
    Ok((0..7).map(|i| days.get(&day_of(first + chrono::Duration::days(i))).copied().unwrap_or_default()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
        Local.with_ymd_and_hms(y, m, d, h, 30, 0).single().unwrap().timestamp_millis()
    }

    fn sample(slot: i64, app: &str, domain: &str, host: &str, node: &str, direct: bool, up: i64, down: i64) -> Sample {
        Sample { slot, app: app.into(), domain: domain.into(), host: host.into(), node: node.into(), direct, up, down }
    }

    #[test]
    fn ingest_sums_by_hour_and_skips_a_batch_seen_before() {
        let mut db = Db::memory("flclash-rs.exe");
        assert!(!db.recorded().unwrap());
        let one = vec![
            sample(at(2026, 12, 1, 9), "chrome.exe", "example.com", "a.example.com", "HK", false, 10, 100),
            sample(at(2026, 12, 1, 9), "chrome.exe", "example.com", "a.example.com", "HK", true, 1, 2),
        ];
        db.ingest_all(&[(1, one.clone())]).unwrap();
        // A batch stored but not acknowledged comes again with the next.
        db.ingest_all(&[(1, one), (2, vec![sample(at(2026, 12, 1, 10), "concord", "", "", "JP", false, 5, 5)])]).unwrap();
        assert!(db.recorded().unwrap());
        let hours = db.hours(20261201).unwrap();
        assert_eq!(hours[&9], Sum { proxy_up: 10, proxy_down: 100, direct_up: 1, direct_down: 2 });
        assert_eq!(hours[&10].total(), 10);
        let apps = db.ranking(Dimension::App, 20261201, 20261201, None, &[], None).unwrap();
        assert_eq!(apps.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["chrome.exe", "flclash-rs.exe"]);
        // A direct record's node is DIRECT, whatever the core named.
        let nodes = db.ranking(Dimension::Node, 20261201, 20261201, None, &[], None).unwrap();
        assert_eq!(nodes.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["HK", "JP", "DIRECT"]);
        assert_eq!(db.name_count(Dimension::Node, 20261201, 20261201).unwrap(), 3);
    }

    #[test]
    fn ranking_puts_the_unknown_last_and_matches_every_term() {
        let mut db = Db::memory("me.exe");
        let slot = at(2026, 12, 2, 8);
        db.ingest_all(&[(7, vec![
            sample(slot, "", "big.example", "", "HK", false, 900, 900),
            sample(slot, "a", "Shop.Example.com", "", "HK", false, 10, 10),
            sample(slot, "a", "news.test", "", "HK", false, 20, 20),
            sample(slot, "a", "100%_off.test", "", "HK", false, 1, 1),
        ])]).unwrap();
        let apps = db.ranking(Dimension::App, 20261202, 20261202, None, &[], None).unwrap();
        assert_eq!(apps.last().unwrap().name, "");
        let found = db.ranking(Dimension::Domain, 20261202, 20261202, None, &["shop".into(), "example".into()], None).unwrap();
        assert_eq!(found.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Shop.Example.com"]);
        let literal = db.ranking(Dimension::Domain, 20261202, 20261202, None, &["%_".into()], None).unwrap();
        assert_eq!(literal.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["100%_off.test"]);
        let within = db.ranking(Dimension::Domain, 20261202, 20261202, Some((Dimension::App, "a")), &[], None).unwrap();
        assert_eq!(within.len(), 3);
        assert_eq!(shown_name(Dimension::App, ""), "未知");
        assert_eq!(shown_name(Dimension::Domain, ""), "其他");
        assert_eq!(shown_name(Dimension::Node, "DIRECT"), "直连");
    }

    #[test]
    fn a_closed_day_keeps_only_its_largest_hosts_by_name() {
        let mut db = Db::memory("me.exe");
        let day = at(2026, 12, 3, 12);
        db.ingest_all(&[(1, vec![
            sample(day, "a", "x.test", "big.x.test", "HK", false, 100, 0),
            sample(day, "a", "x.test", "small.x.test", "HK", false, 1, 0),
            sample(day, "a", "x.test", "tiny.x.test", "HK", false, 1, 0),
        ])]).unwrap();
        db.fold_small_hosts(20261203, 1).unwrap();
        let hosts = db.ranking(Dimension::Host, 20261203, 20261203, None, &[], None).unwrap();
        assert_eq!(hosts, vec![Rank { name: "big.x.test".into(), up: 100, down: 0 }, Rank { name: "".into(), up: 2, down: 0 }]);
        // The domain keeps every byte.
        let domains = db.ranking(Dimension::Domain, 20261203, 20261203, None, &[], None).unwrap();
        assert_eq!(domains[0].total(), 102);
    }

    #[test]
    fn ranges_follow_the_calendar() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(); // a Friday
        let day = Range::new(Period::Day, 1, today);
        assert_eq!((day.from(), day.to(), day.bar_count()), (20261217, 20261217, 24));
        let week = Range::new(Period::Week, 0, today);
        assert_eq!((week.from(), week.to(), week.bar_count()), (20261214, 20261220, 7));
        let month = Range::new(Period::Month, 10, today);
        assert_eq!((month.from(), month.to(), month.bar_count()), (20260201, 20260228, 28));
        let back = Range::new(Period::Month, 12, today);
        assert_eq!(back.from(), 20251201);
        assert_eq!(Sum { proxy_up: 1, direct_up: 1, ..Default::default() }.proxy_percent(), 50);
        assert_eq!(Sum { proxy_up: 1, direct_up: 2, ..Default::default() }.proxy_percent(), 33);
    }

    #[test]
    fn detail_ranks_within_the_item_and_shares_the_period() {
        let mut db = Db::memory("me.exe");
        let d1 = at(2026, 12, 14, 9);
        let d2 = at(2026, 12, 15, 9);
        db.ingest_all(&[(1, vec![
            sample(d1, "a", "x.test", "h.x.test", "HK", false, 30, 0),
            sample(d2, "a", "y.test", "", "JP", false, 10, 0),
            sample(d2, "b", "y.test", "", "JP", false, 60, 0),
        ])]).unwrap();
        let week = Range::new(Period::Week, 0, NaiveDate::from_ymd_opt(2026, 12, 18).unwrap());
        let detail = detail(&db, Dimension::App, "a", &week, week.from(), week.to()).unwrap();
        assert_eq!(detail.sum.total(), 40);
        assert_eq!(detail.share, 40);
        assert_eq!(detail.bars.len(), 7);
        assert_eq!(detail.bars[0].total(), 30);
        assert_eq!(detail.parts.iter().map(|(d, _)| *d).collect::<Vec<_>>(), [Dimension::Domain, Dimension::Node]);
        let (rows, more) = all(&db, Dimension::App, week.from(), week.to(), "").unwrap();
        assert_eq!((rows.len(), more), (2, false));
        let (found, _) = all(&db, Dimension::Node, week.from(), week.to(), "jp").unwrap();
        assert_eq!(found.len(), 1);
        let (rows, count) = top(&db, Dimension::Domain, week.from(), week.to()).unwrap();
        assert_eq!((rows.len(), count), (2, 2));
        assert_eq!(recent(&db, NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()).unwrap()[6].total(), 70);
        let (id, samples) = batch_of(&serde_json::json!({"id": 3, "entries": [{"slot": d1, "app": "a", "domain": "", "host": "", "node": "HK", "direct": false, "up": 1, "down": 2}]}));
        assert_eq!((id, samples.len(), samples[0].down), (3, 1, 2));
    }
}
