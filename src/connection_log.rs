//! The connections of this run in the order they opened: every open one and
//! the last `capacity` that closed (lib/models/connection_log.dart). A
//! connection keeps its place when it closes, and the open ones never make
//! way for the history. Fed by the event core's `request` and
//! `requestTraffic` events and settled by `/connections` snapshots.
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// common/constant.dart maxRequestsLength.
pub const CAPACITY: usize = 2000;

/// A connection is announced before the core stores it, so one missing from a
/// snapshot this soon after it opened may still be opening.
const OPENING_GRACE: chrono::Duration = chrono::Duration::seconds(1);

/// enum.dart ConnectionFailureKind; an unknown kind reads as `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    Timeout,
    Refused,
    Unreachable,
    Dns,
    Handshake,
    Other,
}

impl FailureKind {
    fn parse(text: &str) -> Self {
        match text {
            "timeout" => Self::Timeout,
            "refused" => Self::Refused,
            "unreachable" => Self::Unreachable,
            "dns" => Self::Dns,
            "handshake" => Self::Handshake,
            _ => Self::Other,
        }
    }
}

/// ConnectionTiming: when each step of setting the connection up happened,
/// in microseconds after `accepted`; a step it did not take is absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub accepted: DateTime<Utc>,
    pub dns_start: Option<u32>,
    pub dns_end: Option<u32>,
    pub routed: Option<u32>,
    pub dial_start: Option<u32>,
    pub connected: Option<u32>,
    pub tls: Option<u32>,
    pub dial_end: Option<u32>,
    pub decrypted: Option<u32>,
}

impl Timing {
    /// ConnectionTiming.fromJson: `accepted` in Unix milliseconds.
    fn parse(data: &Value) -> Option<Self> {
        let accepted = DateTime::from_timestamp_millis(data["accepted"].as_i64()?)?;
        let at = |key: &str| data[key].as_u64().and_then(|v| u32::try_from(v).ok());
        Some(Self {
            accepted,
            dns_start: at("dnsStart"),
            dns_end: at("dnsEnd"),
            routed: at("routed"),
            dial_start: at("dialStart"),
            connected: at("connected"),
            tls: at("tls"),
            dial_end: at("dialEnd"),
            decrypted: at("decrypted"),
        })
    }

    /// The time `offset` microseconds after it was accepted.
    pub fn at(&self, offset: Option<u32>) -> Option<DateTime<Utc>> {
        offset.map(|o| self.accepted + chrono::Duration::microseconds(o.into()))
    }
}

/// enum.dart ConnectionEndReason; an unknown reason reads as `Error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Local,
    Remote,
    Finished,
    Timeout,
    Reset,
    Core,
    Error,
    Failed,
}

impl EndReason {
    fn parse(text: &str) -> Self {
        match text {
            "local" => Self::Local,
            "remote" => Self::Remote,
            "finished" => Self::Finished,
            "timeout" => Self::Timeout,
            "reset" => Self::Reset,
            "core" => Self::Core,
            "failed" => Self::Failed,
            _ => Self::Error,
        }
    }

    /// l10n_labels.dart ConnectionEndReasonL10n.label; a failed dial says
    /// so by its failure instead.
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::Local => "本地关闭",
            Self::Remote => "对端关闭",
            Self::Finished => "已结束",
            Self::Timeout => "超时",
            Self::Reset => "被重置",
            Self::Core => "被核心关闭",
            Self::Error => "错误",
            Self::Failed => return None,
        })
    }
}

/// ConnectionEnd: why a connection ended and when, as the core tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    pub reason: EndReason,
    pub ended_at: DateTime<Utc>,
    pub message: String,
}

impl End {
    /// connectionEndOf over a closed `requestTraffic` item's `end`.
    pub fn parse(data: &Value) -> Option<Self> {
        Some(Self {
            reason: EndReason::parse(data["reason"].as_str()?),
            ended_at: time(&data["endedAt"])?,
            message: text(&data["message"], 1024),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
}

/// TrackerInfo: one connection as the core reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracker {
    pub id: String,
    pub upload: u64,
    pub download: u64,
    pub start: DateTime<Utc>,
    /// The core's metadata object as sent.
    pub metadata: Value,
    pub chains: Vec<String>,
    pub rule: String,
    pub rule_payload: String,
    pub upload_speed: Option<u64>,
    pub download_speed: Option<u64>,
    pub closed_at: Option<DateTime<Utc>>,
    pub failure: Option<Failure>,
    pub rule_index: Option<i64>,
    /// DnsQuery ids of the queries that gave its address.
    pub dns_queries: Vec<u64>,
    /// Concord times each step; the Go cores do not.
    pub timing: Option<Timing>,
    pub end: Option<End>,
}

fn text(value: &Value, limit: usize) -> String {
    value.as_str().unwrap_or("").chars().take(limit).collect()
}

fn time(value: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.as_str()?).ok().map(|t| t.with_timezone(&Utc))
}

impl Tracker {
    /// TrackerInfo.fromJson over a `request` event or a `/connections` item;
    /// `None` without an id or a start.
    pub fn from_json(data: &Value) -> Option<Self> {
        let id = text(&data["id"], 128);
        if id.is_empty() {
            return None;
        }
        // Go writes a zero time for "never"; it is not a close.
        let closed_at = time(&data["closedAt"]).filter(|t| t.timestamp() > 0);
        Some(Self {
            id,
            upload: data["upload"].as_u64().unwrap_or(0),
            download: data["download"].as_u64().unwrap_or(0),
            start: time(&data["start"])?,
            metadata: data["metadata"].clone(),
            chains: data["chains"].as_array().into_iter().flatten().take(16).map(|v| text(v, 256)).collect(),
            rule: text(&data["rule"], 128),
            rule_payload: text(&data["rulePayload"], 256),
            upload_speed: None,
            download_speed: None,
            closed_at,
            failure: data["failure"].as_object().map(|f| Failure {
                kind: FailureKind::parse(f.get("kind").and_then(Value::as_str).unwrap_or("")),
                message: f.get("message").map(|m| text(m, 1024)).unwrap_or_default(),
            }),
            rule_index: data["ruleIndex"].as_i64(),
            dns_queries: data["dnsQueries"].as_array().into_iter().flatten().filter_map(Value::as_u64).take(64).collect(),
            timing: Timing::parse(&data["timing"]),
            end: None,
        })
    }

    pub fn is_active(&self) -> bool {
        self.closed_at.is_none()
    }

    /// endedAt: when a closed connection ended, the core's time where it
    /// gave one, else when the app saw it go.
    pub fn ended_at(&self) -> Option<DateTime<Utc>> {
        self.closed_at.map(|at| self.end.as_ref().map_or(at, |e| e.ended_at))
    }
}

/// A DNS query a connection's address came from, as its detail shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DnsLink {
    pub id: u64,
    pub kind: String,
    /// The error, a failing rcode, or the answers.
    pub summary: String,
    pub cached: bool,
    pub delay: i64,
    pub failed: bool,
}

/// A hop of a connection's chain: a group with its type, or a node with
/// its type and its delay at the group that picked it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hop {
    pub group: bool,
    pub kind: String,
    pub delay: Option<i64>,
}

/// What a connection's detail reads beside the log: the DNS queries and the
/// chain's hops.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub dns: std::collections::HashMap<u64, DnsLink>,
    pub hops: std::collections::HashMap<String, Hop>,
    /// TrackerAppWell: each process path's cached icon PNG, where it has one.
    pub icons: std::collections::HashMap<String, String>,
    /// The connections whose rule still stands at its index in the rules in force.
    pub standing: std::collections::HashSet<String>,
    /// mitmExchanges: each decrypted connection's captured requests.
    pub mitm: std::collections::HashMap<String, crate::mitm::MitmExchangeList>,
    /// The MITM hostnames, none while decryption is off.
    pub hostname: Option<Vec<String>>,
}

/// Start, then the order the log learned of it.
type Key = (DateTime<Utc>, u64);

#[derive(Default)]
pub struct ConnectionLog {
    capacity: usize,
    entries: BTreeMap<Key, Tracker>,
    keys: HashMap<String, Key>,
    /// The closed ones in the order they closed; the earliest go first.
    closed_order: VecDeque<String>,
    /// As each was last held after the log let it go, oldest first.
    trimmed: VecDeque<Tracker>,
    seq: u64,
    failed: usize,
    revision: u64,
}

impl ConnectionLog {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "a log without a cap grows without bound");
        Self { capacity, ..Default::default() }
    }

    /// Changes with every change, traffic included.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn active_count(&self) -> usize {
        self.entries.len() - self.closed_order.len()
    }

    pub fn failed_count(&self) -> usize {
        self.failed
    }

    /// Oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Tracker> {
        self.entries.values()
    }

    pub fn get(&self, id: &str) -> Option<&Tracker> {
        self.keys.get(id).and_then(|k| self.entries.get(k))
    }

    /// `id` as held, or as last held if the log has since let it go.
    pub fn last_of(&self, id: &str) -> Option<&Tracker> {
        self.get(id).or_else(|| self.trimmed.iter().rev().find(|t| t.id == id))
    }

    /// When every connection the log no longer knows had closed by.
    pub fn forgotten_by(&self) -> Option<DateTime<Utc>> {
        self.trimmed.front().and_then(|t| t.closed_at)
    }

    /// Clears the log, as switching profiles does.
    pub fn clear(&mut self) {
        *self = Self::new(self.capacity);
    }

    fn changed(&mut self) -> bool {
        self.revision = self.revision.wrapping_add(1);
        true
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Tracker> {
        let key = self.keys.get(id)?;
        self.entries.get_mut(key)
    }

    fn append(&mut self, tracker: Tracker) {
        let key = (tracker.start, self.seq);
        self.seq += 1;
        if tracker.failure.is_some() {
            self.failed += 1;
        }
        if !tracker.is_active() {
            self.closed_order.push_back(tracker.id.clone());
        }
        self.keys.insert(tracker.id.clone(), key);
        self.entries.insert(key, tracker);
    }

    fn knows(&self, id: &str) -> bool {
        self.keys.contains_key(id) || self.trimmed.iter().any(|t| t.id == id)
    }

    /// onRequest: a connection opened, or a failed dial arrived closed. One
    /// already held only takes the DNS queries only its opening event names.
    pub fn open(&mut self, tracker: Tracker) -> bool {
        if let Some(known) = self.get_mut(&tracker.id) {
            if known.dns_queries.is_empty() && !tracker.dns_queries.is_empty() {
                known.dns_queries = tracker.dns_queries;
                return self.changed();
            }
            return false;
        }
        if self.knows(&tracker.id) {
            return false;
        }
        self.append(tracker);
        self.trim();
        self.changed()
    }

    /// onRequestTraffic.
    pub fn update_traffic(&mut self, traffic: &[(String, u64, u64)]) -> bool {
        let mut changed = false;
        for (id, upload, download) in traffic {
            if let Some(tracker) = self.get_mut(id) {
                if tracker.upload != *upload || tracker.download != *download {
                    tracker.upload = *upload;
                    tracker.download = *download;
                    changed = true;
                }
            }
        }
        changed && self.changed()
    }

    fn close_one(&mut self, id: &str, at: DateTime<Utc>, end: Option<End>) -> bool {
        let Some(tracker) = self.get_mut(id) else { return false };
        if !tracker.is_active() {
            return false;
        }
        tracker.closed_at = Some(at);
        if end.is_some() {
            tracker.end = end;
        }
        tracker.upload_speed = None;
        tracker.download_speed = None;
        self.closed_order.push_back(id.to_string());
        true
    }

    /// onRequestsClosed.
    pub fn close(&mut self, ids: &[String], at: DateTime<Utc>) -> bool {
        let ended: Vec<(String, Option<End>)> = ids.iter().map(|id| (id.clone(), None)).collect();
        self.close_ended(&ended, at)
    }

    /// _close with the core's ConnectionEnd where it sent one.
    fn close_ended(&mut self, ids: &[(String, Option<End>)], at: DateTime<Utc>) -> bool {
        let mut changed = false;
        for (id, end) in ids {
            changed |= self.close_one(id, at, end.clone());
        }
        if changed {
            self.trim();
        }
        changed && self.changed()
    }

    /// The core went away: every open connection closes.
    pub fn close_all(&mut self, at: DateTime<Utc>) -> bool {
        let open: Vec<String> = self.entries.values().filter(|t| t.is_active()).map(|t| t.id.clone()).collect();
        self.close(&open, at)
    }

    /// A `/connections` snapshot asked for at `requested_at`: takes the open
    /// ones' traffic and speeds, adds one the events missed, and closes an
    /// open one it no longer lists unless it opened too lately to be in it.
    pub fn sync(&mut self, open: Vec<Tracker>, requested_at: DateTime<Utc>) -> bool {
        let mut changed = false;
        let mut listed = std::collections::HashSet::new();
        for snapshot in open {
            listed.insert(snapshot.id.clone());
            match self.get_mut(&snapshot.id) {
                None => {
                    if !self.knows(&snapshot.id) {
                        self.append(snapshot);
                        changed = true;
                    }
                }
                Some(known) if known.is_active() => {
                    let ranked = snapshot.upload_speed.is_some() || snapshot.download_speed.is_some();
                    let mut next = snapshot;
                    // An unranked snapshot keeps the last speeds, and one
                    // without DNS queries keeps those the opening event named.
                    if !ranked {
                        next.upload_speed = known.upload_speed;
                        next.download_speed = known.download_speed;
                    }
                    if next.dns_queries.is_empty() {
                        next.dns_queries = std::mem::take(&mut known.dns_queries);
                    }
                    if next.timing.is_none() {
                        next.timing = known.timing;
                    }
                    next.start = known.start;
                    // metadata.mitm and mitmRefused are marks from the opening
                    // event; a snapshot does not carry it.
                    for mark in ["mitm", "mitmRefused"] {
                        if known.metadata[mark].as_bool() == Some(true) && next.metadata.is_object() {
                            next.metadata[mark] = true.into();
                        }
                    }
                    if *known != next {
                        *known = next;
                        changed = true;
                    }
                }
                Some(_) => {}
            }
        }
        let settled = requested_at - OPENING_GRACE;
        let gone: Vec<String> = self
            .entries
            .values()
            .filter(|t| t.is_active() && !listed.contains(&t.id) && t.start < settled)
            .map(|t| t.id.clone())
            .collect();
        for id in gone {
            changed |= self.close_one(&id, requested_at, None);
        }
        if changed {
            self.trim();
        }
        changed && self.changed()
    }

    /// CoreEventManager: a `request` event opens, a `requestTraffic` batch
    /// moves traffic and closes the items marked `closed`.
    pub fn event(&mut self, kind: &str, data: &Value, now: DateTime<Utc>) -> bool {
        match kind {
            "request" => Tracker::from_json(data).is_some_and(|t| self.open(t)),
            "requestTraffic" => {
                let items: Vec<&Value> = data.as_array().into_iter().flatten().take(4096).collect();
                let traffic: Vec<(String, u64, u64)> = items
                    .iter()
                    .filter_map(|i| {
                        Some((i["id"].as_str()?.to_string(), i["upload"].as_u64().unwrap_or(0), i["download"].as_u64().unwrap_or(0)))
                    })
                    .collect();
                let closed: Vec<(String, Option<End>)> = items
                    .iter()
                    .filter(|i| i["closed"].as_bool() == Some(true))
                    .filter_map(|i| Some((i["id"].as_str()?.to_string(), End::parse(&i["end"]))))
                    .collect();
                let moved = self.update_traffic(&traffic);
                self.close_ended(&closed, now) || moved
            }
            _ => false,
        }
    }

    /// trackerInfosOf: a `/connections` answer's connections.
    pub fn trackers_of(data: &Value) -> Vec<Tracker> {
        data["connections"].as_array().into_iter().flatten().filter_map(Tracker::from_json).collect()
    }

    fn trim(&mut self) {
        while self.closed_order.len() > self.capacity {
            let Some(id) = self.closed_order.pop_front() else { break };
            let Some(key) = self.keys.remove(&id) else { continue };
            let Some(tracker) = self.entries.remove(&key) else { continue };
            if tracker.failure.is_some() {
                self.failed -= 1;
            }
            self.trimmed.push_back(tracker);
            if self.trimmed.len() > self.capacity {
                self.trimmed.pop_front();
            }
        }
    }
}

#[cfg(test)]
#[path = "connection_log_tests.rs"]
mod tests;
