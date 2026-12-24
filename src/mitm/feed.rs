//! Where the captured requests are read from: this app's own proxy, or the
//! Concord core that decrypts instead (http_requests.dart follows
//! `mitm.query` by version; `mitm.exchange` and `mitm.body` give one).
use super::{proxy::Capture, MitmBody, MitmExchange, MitmExchangeSummary};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// http_requests.dart:mitmQueryPageLimit.
const PAGE: usize = 64;
/// The capture's top option over a page, with room for what arrives meanwhile.
const PAGES: usize = 20_000 / PAGE + 16;

#[derive(Default)]
struct Held {
    version: Option<u64>,
    capturing: bool,
    since: Option<String>,
    exchanges: BTreeMap<i64, MitmExchangeSummary>,
}

type Call = dyn Fn(&str, Value) -> anyhow::Result<Value> + Send + Sync;

/// What the core has captured, kept here and moved on by each read.
pub struct CoreFeed {
    call: Box<Call>,
    held: Mutex<Held>,
}

impl CoreFeed {
    pub fn new(call: impl Fn(&str, Value) -> anyhow::Result<Value> + Send + Sync + 'static) -> Self {
        Self { call: Box::new(call), held: Mutex::default() }
    }

    /// One pass: the pages changed since the pass before, newest first. A
    /// pass cut short keeps the old version, so the next asks for it again.
    fn advance(&self, held: &mut Held) -> anyhow::Result<()> {
        let since = held.version;
        let mut before: Option<i64> = None;
        let mut version = None;
        for _ in 0..PAGES {
            let mut params = json!({"limit": PAGE});
            if let Some(since) = since {
                params["since"] = since.into();
            }
            if let Some(before) = before {
                params["before"] = before.into();
            }
            let page = (self.call)("mitm.query", params)?;
            let at = page["version"].as_u64().unwrap_or(0);
            if version.is_none() {
                // An older version is a core that began again.
                if since.is_some_and(|since| at < since) {
                    *held = Held::default();
                    return self.advance(held);
                }
                version = Some(at);
                held.capturing = page["capturing"].as_bool().unwrap_or(false);
                held.since = page["since"].as_str().map(str::to_owned);
            }
            for exchange in page["exchanges"].as_array().into_iter().flatten() {
                let exchange: MitmExchangeSummary = serde_json::from_value(exchange.clone())?;
                held.exchanges.insert(exchange.id, exchange);
            }
            let oldest = page["oldest"].as_i64().unwrap_or(0);
            held.exchanges = held.exchanges.split_off(&oldest);
            if page["held"].as_u64() == Some(0) {
                held.exchanges.clear();
            }
            before = page["next"].as_i64();
            if before.is_none() {
                held.version = version;
                return Ok(());
            }
        }
        Ok(())
    }

    fn read<T>(&self, of: impl FnOnce(&Held) -> T) -> Option<T> {
        let mut held = self.held.lock().ok()?;
        // What an unanswered read left is still what was captured.
        let _ = self.advance(&mut held);
        Some(of(&held))
    }

    fn body(&self, id: i64, response: bool) -> Option<MitmBody> {
        let reply = (self.call)("mitm.body", json!({"id": id, "response": response})).ok()?;
        serde_json::from_value(reply["result"].clone()).ok()
    }
}

#[derive(Clone)]
pub enum Feed {
    Own { capture: Arc<Capture>, capturing: bool },
    Core(Arc<CoreFeed>),
}

impl Feed {
    /// Oldest first.
    pub fn summaries(&self) -> Vec<MitmExchangeSummary> {
        match self {
            Self::Own { capture, .. } => capture.summaries(),
            Self::Core(feed) => feed.read(|held| held.exchanges.values().cloned().collect()).unwrap_or_default(),
        }
    }

    /// `summaries`, whether it captures, and since when, of one moment.
    pub fn list(&self) -> (Vec<MitmExchangeSummary>, bool, Option<String>) {
        match self {
            Self::Own { capture, capturing } => (capture.summaries(), *capturing, capture.since()),
            Self::Core(feed) => feed
                .read(|held| (held.exchanges.values().cloned().collect(), held.capturing, held.since.clone()))
                .unwrap_or_default(),
        }
    }

    /// The request alone, without reading its bodies.
    pub fn exchange(&self, id: i64) -> Option<MitmExchange> {
        match self {
            Self::Own { capture, .. } => capture.exchange(id),
            Self::Core(feed) => {
                let reply = (feed.call)("mitm.exchange", json!({"id": id})).ok()?;
                serde_json::from_value(reply["result"].clone()).ok()
            }
        }
    }

    pub fn snapshot(&self, id: i64) -> Option<(MitmExchange, MitmBody, MitmBody)> {
        match self {
            Self::Own { capture, .. } => capture.snapshot(id),
            Self::Core(feed) => {
                let exchange = self.exchange(id)?;
                let side = |size: i64, response| if size > 0 { feed.body(id, response).unwrap_or_default() } else { MitmBody::default() };
                let request = side(exchange.request_size, false);
                let response = side(exchange.response_size, true);
                Some((exchange, request, response))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, pending: bool) -> Value {
        json!({"id": id, "start": "2027-01-15T08:00:00Z", "pending": pending, "duration": 1, "method": "GET",
            "url": "https://a.test/", "status": 200, "request-size": 0, "response-size": 2, "host": "a.test",
            "path": "/", "status-class": "2xx", "kind": "text", "connection-id": 9, "answer": "redirect"})
    }

    /// The first pass pages through, later ones ask by version, and a core
    /// that started again is read from the start.
    #[test]
    fn the_core_is_followed_by_version() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let feed = Feed::Core(Arc::new(CoreFeed::new(move |method, params| {
            let mut log = log.lock().unwrap();
            log.push((method.to_owned(), params.clone()));
            Ok(match log.len() {
                1 => json!({"capturing": true, "since": "s", "version": 5, "oldest": 1, "held": 2, "matched": 2, "exchanges": [row(2, true)], "next": 2}),
                2 => json!({"capturing": true, "version": 6, "oldest": 1, "held": 2, "matched": 2, "exchanges": [row(1, false)]}),
                3 => json!({"capturing": false, "version": 7, "oldest": 2, "held": 1, "matched": 1, "exchanges": [row(2, false)]}),
                4 => json!({"capturing": true, "version": 1, "oldest": 1, "held": 0, "matched": 0, "exchanges": []}),
                _ => json!({"capturing": true, "version": 1, "oldest": 1, "held": 0, "matched": 0, "exchanges": []}),
            })
        })));
        let (rows, capturing, since) = feed.list();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!((rows[0].connection_id, rows[0].answer.as_str()), (Some(9), "redirect"));
        assert_eq!((capturing, since.as_deref()), (true, Some("s")));
        let rows = feed.summaries();
        assert_eq!((rows.len(), rows[0].id, rows[0].pending), (1, 2, false));
        assert!(feed.summaries().is_empty());
        let asked = asked.lock().unwrap();
        assert_eq!(asked[1].1, json!({"limit": 64, "before": 2}));
        assert_eq!(asked[2].1, json!({"limit": 64, "since": 5}));
        assert_eq!(asked[4].1, json!({"limit": 64}));
    }
}
