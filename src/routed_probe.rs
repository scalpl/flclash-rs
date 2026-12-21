//! providers/routed_probe.dart: one answer per target, shown only while it
//! still describes the current route. Upstream's timers and futures become
//! deadlines checked by `tick` and answers handed back by the caller, so the
//! whole policy runs without a clock or a core of its own.
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// probeSettleDuration, probeThrottleDuration, probeMoveSettleDuration and
/// probeConfirmDelay of constant.dart.
const SETTLE: Duration = Duration::from_millis(1500);
const THROTTLE: Duration = Duration::from_secs(5);
const MOVE_SETTLE: Duration = Duration::from_millis(300);
const CONFIRM: Duration = Duration::from_secs(1);
const RECHECK: [Duration; 3] = [Duration::from_secs(60), Duration::from_secs(120), Duration::from_secs(300)];

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Hit {
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proxy: String,
    #[serde(default)]
    pub exit: String,
}

/// RouteState: what an answer is judged against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Route {
    pub core_epoch: u64,
    pub version: u64,
    pub host_epoch: u64,
    pub proxied: bool,
    pub synced: bool,
    pub live: bool,
    pub picks: u64,
}

/// RouteStamp: the route an answer was produced under.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub core_epoch: u64,
    pub version: u64,
    pub host_epoch: u64,
    pub proxied: bool,
    pub hits: Vec<Hit>,
}

impl Route {
    fn moved_since(&self, stamp: &Stamp) -> bool {
        stamp.core_epoch != self.core_epoch || stamp.host_epoch != self.host_epoch || stamp.proxied != self.proxied
    }
    fn fresh(&self, stamp: &Stamp) -> bool {
        self.synced && !self.moved_since(stamp) && stamp.version == self.version
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Empty,
    Probing,
    Fresh,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry<V> {
    pub phase: Phase,
    pub value: Option<V>,
    stamp: Option<Stamp>,
}

impl<V> Default for Entry<V> {
    fn default() -> Self {
        Self { phase: Phase::Empty, value: None, stamp: None }
    }
}

/// ProbeAnswer: the counters stay None when the core gave no answer at all.
#[derive(Clone, Debug)]
pub struct Answer<V> {
    pub value: Option<V>,
    pub core_epoch: Option<u64>,
    pub version: Option<u64>,
    pub hits: Vec<Hit>,
    pub timed_out: bool,
    /// OutboundIp.route (Concord 75f4014): sent back as `reuse` on the next ask.
    pub route: Option<String>,
    /// OutboundIp.reused: the answer `reuse` came with still stands; `value` is empty.
    pub reused: bool,
}

impl<V> Default for Answer<V> {
    fn default() -> Self {
        Self { value: None, core_epoch: None, version: None, hits: Vec::new(), timed_out: false, route: None, reused: false }
    }
}

/// RouteCheck: which of the asked routes still leave by the same exits.
#[derive(Clone, Debug, Default)]
pub struct Check {
    pub core_epoch: u64,
    pub version: u64,
    pub held: Vec<bool>,
}

#[derive(Clone, Debug)]
pub struct Launch {
    pub target: String,
    pub route: Route,
    pub run: u64,
    /// The core's token for the answer kept for this target (outbound_ip.dart `kept.route`).
    pub reuse: Option<String>,
}

/// What the caller has to do after a step.
#[derive(Default, Debug)]
pub struct Work {
    pub launches: Vec<Launch>,
    /// The hits of each answer to check in one call; `verified` takes the reply.
    pub verify: Option<Vec<Vec<Hit>>>,
    /// An answer carried newer counters than the state: an event was missed.
    pub resync: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Retry {
    Confirm,
    Recheck,
}

#[derive(Clone, Copy, Default, Debug)]
struct Due {
    keep_value: bool,
    forced: bool,
    supersede: bool,
    settle: bool,
    retry: Option<Retry>,
}

pub struct RoutedProbe<V> {
    entries: HashMap<String, Entry<V>>,
    watched: HashSet<String>,
    due: HashMap<String, Due>,
    in_flight: HashMap<String, u64>,
    runs: u64,
    stale_under: HashMap<String, Route>,
    unverified: HashSet<String>,
    landed: HashMap<String, (Entry<V>, bool)>,
    cooling: HashMap<String, Instant>,
    failures: HashMap<String, (Stamp, usize)>,
    retries: HashMap<String, (Instant, Retry)>,
    launch_picks: HashMap<String, u64>,
    verifying: Option<Vec<(String, Stamp)>>,
    ask: Option<Vec<Vec<Hit>>>,
    settle: Option<(Instant, Duration)>,
    route: Route,
    /// The last good answer of each target that came with a core route token.
    kept: HashMap<String, (String, V)>,
    resync: bool,
    recheck_failures: bool,
    is_failure: fn(&V) -> bool,
}

impl<V: Clone + PartialEq> RoutedProbe<V> {
    pub fn new(recheck_failures: bool, is_failure: fn(&V) -> bool) -> Self {
        Self {
            entries: HashMap::new(),
            watched: HashSet::new(),
            due: HashMap::new(),
            in_flight: HashMap::new(),
            runs: 0,
            stale_under: HashMap::new(),
            unverified: HashSet::new(),
            landed: HashMap::new(),
            cooling: HashMap::new(),
            failures: HashMap::new(),
            retries: HashMap::new(),
            launch_picks: HashMap::new(),
            verifying: None,
            ask: None,
            settle: None,
            route: Route::default(),
            kept: HashMap::new(),
            resync: false,
            recheck_failures,
            is_failure,
        }
    }

    pub fn entry(&self, target: &str) -> Entry<V> {
        self.entries.get(target).cloned().unwrap_or_default()
    }

    pub fn loading(&self, target: &str) -> bool {
        self.entries.get(target).is_some_and(|e| e.phase == Phase::Probing)
    }

    /// Whether anything is out or waiting on a deadline soon enough that the
    /// caller should not sleep through it.
    pub fn busy(&self) -> bool {
        !self.in_flight.is_empty()
            || self.verifying.is_some()
            || self.settle.is_some()
            || self.retries.values().any(|(_, retry)| *retry == Retry::Confirm)
            || (self.route.live && !self.due.is_empty())
    }

    /// watch / unwatch, as the whole set on screen.
    pub fn watch(&mut self, targets: HashSet<String>) {
        if targets == self.watched {
            return;
        }
        let previous = std::mem::replace(&mut self.watched, targets);
        for target in previous.difference(&self.watched).cloned().collect::<Vec<_>>() {
            self.failures.remove(&target);
            self.launch_picks.remove(&target);
            let retry = self.retries.remove(&target).is_some();
            let dropped = self.due.get(&target).is_some_and(|d| !d.forced);
            if dropped {
                self.due.remove(&target);
            }
            // A re-probe dropped before it launched would leave its entry
            // loading with nothing left to settle it.
            if (retry || dropped)
                && !self.due.contains_key(&target)
                && !self.in_flight.contains_key(&target)
                && !self.landed.contains_key(&target)
                && self.loading(&target)
            {
                self.entries.remove(&target);
            }
        }
        for target in self.watched.difference(&previous).cloned().collect::<Vec<_>>() {
            if self.entry(&target).phase != Phase::Fresh && !self.landed.contains_key(&target) {
                self.mark(&target, false, false);
            }
        }
    }

    /// The user asking: for targets nobody watches too, waiting neither for
    /// the route to settle nor for the throttle.
    pub fn refresh(&mut self, targets: impl IntoIterator<Item = String>) {
        for target in targets {
            self.mark(&target, true, true);
        }
    }

    fn mark(&mut self, target: &str, keep_value: bool, forced: bool) {
        if self.in_flight.contains_key(target) {
            return;
        }
        let previous = self.due.get(target).copied().unwrap_or_default();
        self.due.insert(
            target.into(),
            Due {
                keep_value: keep_value || previous.keep_value,
                forced: forced || previous.forced,
                supersede: previous.supersede,
                settle: false,
                retry: None,
            },
        );
    }

    /// Runs what is due by `now`.
    pub fn tick(&mut self, now: Instant) -> Work {
        if self.settle.is_some_and(|(at, _)| at <= now) {
            self.settle = None;
        }
        self.cooling.retain(|_, until| *until > now);
        if self.route.live {
            let ready: Vec<_> = self.retries.iter().filter(|(_, (at, _))| *at <= now).map(|(t, (_, r))| (t.clone(), *r)).collect();
            for (target, retry) in ready {
                self.retries.remove(&target);
                if self.watched.contains(&target) && !self.in_flight.contains_key(&target) && !self.due.contains_key(&target) {
                    self.due.insert(target, Due { keep_value: true, retry: Some(retry), ..Due::default() });
                }
            }
        }
        let launches = self.launch(now);
        self.prepare_check();
        Work { launches, verify: self.ask.take(), resync: std::mem::take(&mut self.resync) }
    }

    fn launch(&mut self, now: Instant) -> Vec<Launch> {
        if !self.route.live || self.due.is_empty() {
            return Vec::new();
        }
        let route = self.route.clone();
        let mut launches = Vec::new();
        let mut waiting = HashMap::new();
        let mut due: Vec<_> = std::mem::take(&mut self.due).into_iter().collect();
        due.sort_by(|a, b| a.0.cmp(&b.0));
        for (target, due) in due {
            let wanted = due.forced || self.watched.contains(&target);
            if !wanted || (self.in_flight.contains_key(&target) && !due.supersede) {
                continue;
            }
            let throttled = !due.forced
                && !due.supersede
                && due.retry != Some(Retry::Confirm)
                && self.cooling.contains_key(&target)
                && self.launch_picks.get(&target) == Some(&route.picks);
            if (due.settle && self.settle.is_some()) || throttled {
                waiting.insert(target, due);
                continue;
            }
            self.landed.remove(&target);
            self.unverified.remove(&target);
            self.retries.remove(&target);
            self.launch_picks.insert(target.clone(), route.picks);
            if due.retry != Some(Retry::Confirm) {
                self.cooling.insert(target.clone(), now + THROTTLE);
            }
            if due.retry.is_none() {
                let value = if due.keep_value { self.entry(&target).value } else { None };
                self.entries.insert(target.clone(), Entry { phase: Phase::Probing, value, stamp: None });
            }
            launches.push(target);
        }
        self.due = waiting;
        if launches.is_empty() {
            return Vec::new();
        }
        self.runs += 1;
        let run = self.runs;
        launches
            .into_iter()
            .map(|target| {
                self.in_flight.insert(target.clone(), run);
                let reuse = self.kept.get(&target).map(|(token, _)| token.clone());
                Launch { target, route: route.clone(), run, reuse }
            })
            .collect()
    }

    fn stamp(answer: &Answer<V>, route: &Route) -> Stamp {
        Stamp {
            core_epoch: answer.core_epoch.unwrap_or(route.core_epoch),
            version: answer.version.unwrap_or(route.version),
            host_epoch: route.host_epoch,
            proxied: route.proxied,
            hits: answer.hits.clone(),
        }
    }

    /// A target a newer route asked again belongs to that run from then on.
    /// `answers` may also hold targets that were not asked for.
    pub fn answer(&mut self, now: Instant, launch: &Launch, mut answers: HashMap<String, Answer<V>>) {
        let target = launch.target.clone();
        if self.in_flight.get(&target) != Some(&launch.run) {
            return;
        }
        self.in_flight.remove(&target);
        let current = self.route.clone();
        let mut answer = answers.remove(&target).unwrap_or_default();
        if answer.reused {
            // The core says the kept answer still stands under its route; nothing was asked.
            answer.value = self.kept.get(&target).filter(|(token, _)| launch.reuse.as_ref() == Some(token)).map(|(_, v)| v.clone());
            answer.route = launch.reuse.clone();
        }
        match (&answer.route, &answer.value) {
            (Some(token), Some(value)) if !(self.is_failure)(value) => {
                self.kept.insert(target.clone(), (token.clone(), value.clone()));
            }
            _ => {
                self.kept.remove(&target);
            }
        }
        let stamp = Self::stamp(&answer, &launch.route);
        if !current.synced || current.moved_since(&stamp) {
            // Stale twice under one route: the core and host disagree.
            if self.stale_under.get(&target) != Some(&current) {
                self.stale_under.insert(target.clone(), current.clone());
                self.invalidate(now, &target);
            } else if self.watched.contains(&target) {
                self.show(now, &target, Entry { phase: Phase::Failed, value: None, stamp: Some(stamp.clone()) }, true);
            } else {
                self.entries.remove(&target);
            }
        } else {
            self.stale_under.remove(&target);
            let failed = answer.value.as_ref().is_none_or(|v| (self.is_failure)(v));
            let settled = Entry {
                phase: if failed { Phase::Failed } else { Phase::Fresh },
                value: answer.value.clone(),
                stamp: Some(stamp.clone()),
            };
            if stamp.version == current.version {
                self.show(now, &target, settled, answer.timed_out);
            } else {
                self.landed.insert(target.clone(), (settled, answer.timed_out));
                self.unverified.insert(target.clone());
            }
        }
        for (other, answer) in answers {
            let Some(value) = answer.value.clone().filter(|v| !(self.is_failure)(v)) else { continue };
            let stamp = Self::stamp(&answer, &launch.route);
            if !current.fresh(&stamp) {
                continue;
            }
            self.in_flight.remove(&other);
            self.due.remove(&other);
            self.landed.remove(&other);
            self.unverified.remove(&other);
            self.show(now, &other, Entry { phase: Phase::Fresh, value: Some(value), stamp: Some(stamp) }, false);
        }
        if stamp.core_epoch > current.core_epoch || stamp.version > current.version {
            self.resync = true;
        }
    }

    /// A failure back before its deadline may be the route settling, so it
    /// shows once a second one through the same exits agrees.
    fn show(&mut self, now: Instant, target: &str, entry: Entry<V>, timed_out: bool) {
        self.retries.remove(target);
        if entry.phase != Phase::Failed {
            self.failures.remove(target);
            self.entries.insert(target.into(), entry);
            return;
        }
        if !self.watched.contains(target) {
            self.entries.insert(target.into(), entry);
            return;
        }
        let stamp = entry.stamp.clone().unwrap_or_default();
        let previous = self.failures.get(target);
        let agrees = previous.filter(|(p, _)| p.version == stamp.version && same_exits(&p.hits, &stamp.hits)).map(|(_, step)| *step);
        // Step zero waits for confirmation.
        let mut step = 0;
        if timed_out || agrees.is_some() {
            self.entries.insert(target.into(), entry);
            step = agrees.map(|s| (s + 1).min(RECHECK.len())).unwrap_or(1);
        }
        self.failures.insert(target.into(), (stamp, step));
        if step == 0 {
            self.retries.insert(target.into(), (now + CONFIRM, Retry::Confirm));
        } else if self.recheck_failures {
            self.retries.insert(target.into(), (now + RECHECK[step - 1], Retry::Recheck));
        }
    }

    pub fn route(&mut self, now: Instant, next: Route) {
        if next == self.route {
            return;
        }
        let previous = std::mem::replace(&mut self.route, next.clone());
        let picked = next.picks != previous.picks;
        let moved = next.core_epoch != previous.core_epoch || next.host_epoch != previous.host_epoch || next.proxied != previous.proxied;
        let landed: Vec<_> = self
            .landed
            .iter()
            .filter(|(_, (e, _))| e.stamp.as_ref().is_some_and(|s| next.moved_since(s)))
            .map(|(t, _)| t.clone())
            .collect();
        for target in landed {
            self.invalidate(now, &target);
        }
        if moved {
            // A failure waiting for its second attempt has no stamp to go by.
            for target in self.retries.keys().cloned().collect::<Vec<_>>() {
                self.invalidate(now, &target);
            }
        } else if picked {
            // The user's own switch is no churn: asked now, past the throttle.
            self.settle = None;
            let mut again: HashSet<String> = self.retries.keys().chain(self.in_flight.keys()).cloned().collect();
            again.extend(self.entries.iter().filter(|(_, e)| e.phase == Phase::Failed).map(|(t, _)| t.clone()));
            for target in again {
                if self.watched.contains(&target) {
                    self.failures.remove(&target);
                    self.retries.remove(&target);
                    self.due.insert(target, Due { keep_value: true, supersede: true, ..Due::default() });
                }
            }
        }
        for (target, stamp) in self.entries.iter().map(|(t, e)| (t.clone(), e.stamp.clone())).collect::<Vec<_>>() {
            if self.in_flight.contains_key(&target) {
                if moved {
                    self.invalidate(now, &target);
                }
                continue;
            }
            let Some(stamp) = stamp else { continue };
            if next.moved_since(&stamp) {
                self.invalidate(now, &target);
            } else if stamp.version != next.version {
                self.unverified.insert(target);
            }
        }
        if moved && self.settle.is_some() {
            self.settle_within(now, MOVE_SETTLE);
        }
        if !self.unverified.is_empty() {
            // Checked at once; moves within the window this opens wait for its end.
            if self.settle.is_none() {
                self.prepare_check();
            }
            self.settle_within(now, SETTLE);
        }
    }

    /// Answers the route moved under are checked in one call once it settles,
    /// except a fresh landing, which is held back until its own check.
    fn prepare_check(&mut self) {
        if self.verifying.is_some() || !self.route.live {
            return;
        }
        let mut stamps = Vec::new();
        let mut targets: Vec<_> = self.unverified.iter().cloned().collect();
        targets.sort();
        for target in targets {
            let landed = self.landed.get(&target).map(|(e, _)| e.stamp.clone());
            if landed.is_none() && self.settle.is_some() {
                continue;
            }
            self.unverified.remove(&target);
            let stamp = landed.unwrap_or_else(|| self.entries.get(&target).and_then(|e| e.stamp.clone()));
            if let Some(stamp) = stamp.filter(|_| !self.in_flight.contains_key(&target)) {
                stamps.push((target, stamp));
            }
        }
        if !stamps.is_empty() {
            self.ask = Some(stamps.iter().map(|(_, s)| s.hits.clone()).collect());
            self.verifying = Some(stamps);
        }
    }

    /// The reply to `Work::verify`; None when the core gave none.
    pub fn verified(&mut self, now: Instant, check: Option<Check>) {
        let Some(stamps) = self.verifying.take() else { return };
        let current = self.route.clone();
        for (index, (target, stamp)) in stamps.into_iter().enumerate() {
            let landing = self.landed.get(&target).cloned();
            let Some(entry) = landing.as_ref().map(|(e, _)| e.clone()).or_else(|| self.entries.get(&target).cloned()) else { continue };
            if entry.stamp.as_ref() != Some(&stamp) || self.in_flight.contains_key(&target) {
                continue;
            }
            self.landed.remove(&target);
            if current.moved_since(&stamp) {
                self.invalidate(now, &target);
                continue;
            }
            // An unchanged exit cannot vouch for a failed dial through its
            // front proxy.
            let held = check.as_ref().filter(|check| {
                (entry.phase != Phase::Failed || stamp.version == check.version.max(current.version))
                    && check.core_epoch == stamp.core_epoch
                    && check.held.get(index).copied().unwrap_or(false)
            });
            let Some(check) = held else {
                self.reprobe(&target);
                continue;
            };
            let version = stamp.version.max(check.version);
            let checked = Entry { stamp: Some(Stamp { version, ..stamp.clone() }), ..entry };
            match landing {
                Some((_, timed_out)) => self.show(now, &target, checked, timed_out),
                None => {
                    self.entries.insert(target.clone(), checked);
                }
            }
            if version != current.version && version > stamp.version {
                self.unverified.insert(target);
            }
        }
        if check.is_some_and(|c| c.core_epoch > current.core_epoch || c.version > current.version) {
            self.resync = true;
        }
        if !self.unverified.is_empty() {
            self.settle_within(now, SETTLE);
        }
    }

    /// Nothing made before a move stands, so the question waits for the route
    /// to settle and then overtakes any probe still out.
    fn invalidate(&mut self, now: Instant, target: &str) {
        self.landed.remove(target);
        self.unverified.remove(target);
        self.failures.remove(target);
        self.retries.remove(target);
        if self.watched.contains(target) {
            self.entries.insert(target.into(), Entry { phase: Phase::Probing, value: None, stamp: None });
            self.due.insert(target.into(), Due { supersede: true, settle: true, ..Due::default() });
            self.settle_within(now, MOVE_SETTLE);
        } else {
            self.in_flight.remove(target);
            self.entries.remove(target);
        }
    }

    fn reprobe(&mut self, target: &str) {
        self.failures.remove(target);
        self.retries.remove(target);
        if self.watched.contains(target) {
            self.entries.insert(target.into(), Entry { phase: Phase::Probing, value: None, stamp: None });
            self.due.insert(target.into(), Due::default());
        } else {
            self.entries.remove(target);
        }
    }

    fn settle_within(&mut self, now: Instant, duration: Duration) {
        if self.settle.is_none_or(|(_, length)| length > duration) {
            self.settle = Some((now + duration, duration));
        }
    }

    /// The core is gone: nothing it said is worth showing, and what is on
    /// screen is asked again when one answers.
    pub fn reset(&mut self) {
        let watched = std::mem::take(&mut self.watched);
        let runs = self.runs;
        *self = Self::new(self.recheck_failures, self.is_failure);
        self.runs = runs;
        self.watch(watched);
    }
}

fn same_exits(previous: &[Hit], hits: &[Hit]) -> bool {
    hits.iter().all(|hit| previous.iter().rfind(|p| p.host == hit.host).is_none_or(|p| p.exit == hit.exit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(version: u64) -> Route {
        Route { core_epoch: 1, version, host_epoch: 1, proxied: true, synced: true, live: true, picks: 0 }
    }
    fn hit(exit: &str) -> Hit {
        Hit { host: "a:443".into(), proxy: String::new(), exit: exit.into() }
    }
    fn answer(value: Option<&'static str>, version: u64) -> Answer<&'static str> {
        Answer { value, core_epoch: Some(1), version: Some(version), hits: vec![hit("node")], ..Answer::default() }
    }
    fn set(targets: &[&str]) -> HashSet<String> {
        targets.iter().map(|t| t.to_string()).collect()
    }
    fn one(target: &str, answer: Answer<&'static str>) -> HashMap<String, Answer<&'static str>> {
        HashMap::from([(target.to_string(), answer)])
    }
    fn probe() -> RoutedProbe<&'static str> {
        RoutedProbe::new(true, |v| *v == "bad")
    }
    /// Watches `a` under version 1 and settles it fresh.
    fn settled(now: Instant) -> RoutedProbe<&'static str> {
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let work = p.tick(now);
        p.answer(now, &work.launches[0], one("a", answer(Some("ok"), 1)));
        assert_eq!(p.entry("a").phase, Phase::Fresh);
        p
    }

    #[test]
    fn nothing_is_asked_until_the_route_is_live() {
        let now = Instant::now();
        let mut p = probe();
        p.watch(set(&["a"]));
        assert!(p.tick(now).launches.is_empty());
        p.route(now, route(1));
        assert_eq!(p.tick(now).launches.len(), 1);
        assert!(p.loading("a"));
        assert!(p.tick(now).launches.is_empty(), "one probe per target");
    }

    #[test]
    fn a_held_route_keeps_the_answer_and_a_moved_one_asks_again() {
        let now = Instant::now();
        let mut p = settled(now);
        p.route(now, route(2));
        let work = p.tick(now);
        assert_eq!(work.verify, Some(vec![vec![hit("node")]]));
        assert!(work.launches.is_empty());
        p.verified(now, Some(Check { core_epoch: 1, version: 2, held: vec![true] }));
        assert_eq!(p.entry("a").phase, Phase::Fresh);
        assert!(p.tick(now).launches.is_empty());

        // The next move waits out the window the first one opened.
        p.route(now, route(3));
        assert!(p.tick(now).verify.is_none());
        let later = now + Duration::from_secs(6);
        assert!(p.tick(later).verify.is_some());
        p.verified(later, Some(Check { core_epoch: 1, version: 3, held: vec![false] }));
        assert!(p.loading("a"), "the old verdict is not shown under the new exit");
        assert_eq!(p.tick(later).launches.len(), 1);
    }

    /// outbound_ip.dart (aa3ad92): the next ask carries the kept answer's route token, and a
    /// `reused` reply keeps that answer without the core asking anyone.
    #[test]
    fn a_reused_answer_keeps_the_value_its_token_came_with() {
        let now = Instant::now();
        let later = now + Duration::from_secs(30);
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let work = p.tick(now);
        assert_eq!(work.launches[0].reuse, None);
        p.answer(now, &work.launches[0], one("a", Answer { route: Some("r1".into()), ..answer(Some("ok"), 1) }));
        p.refresh(["a".to_string()]);
        let launch = p.tick(later).launches.remove(0);
        assert_eq!(launch.reuse.as_deref(), Some("r1"));
        p.answer(later, &launch, one("a", Answer { reused: true, ..answer(None, 1) }));
        assert_eq!((p.entry("a").phase, p.entry("a").value), (Phase::Fresh, Some("ok")));
        // An answer without a token clears it: a reused reply then shows nothing fresh.
        p.refresh(["a".to_string()]);
        let launch = p.tick(later + Duration::from_secs(30)).launches.remove(0);
        assert_eq!(launch.reuse.as_deref(), Some("r1"), "the reused answer keeps its token");
        p.answer(later, &launch, one("a", answer(Some("ok"), 1)));
        p.refresh(["a".to_string()]);
        let launch = p.tick(later + Duration::from_secs(60)).launches.remove(0);
        assert_eq!(launch.reuse, None);
        p.answer(later, &launch, one("a", Answer { reused: true, ..answer(None, 1) }));
        assert_ne!(p.entry("a").phase, Phase::Fresh);
    }

    #[test]
    fn an_early_failure_shows_only_once_a_second_one_agrees() {
        let now = Instant::now();
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let work = p.tick(now);
        p.answer(now, &work.launches[0], one("a", answer(Some("bad"), 1)));
        assert_eq!(p.entry("a").phase, Phase::Probing);
        assert!(p.tick(now).launches.is_empty());
        let confirm = now + Duration::from_secs(1);
        let work = p.tick(confirm);
        assert_eq!(work.launches.len(), 1);
        p.answer(confirm, &work.launches[0], one("a", answer(Some("bad"), 1)));
        assert_eq!(p.entry("a").phase, Phase::Failed);
        assert_eq!(p.entry("a").value, Some("bad"));
        // The displayed failure is checked again at lengthening intervals.
        assert!(p.tick(confirm + Duration::from_secs(59)).launches.is_empty());
        assert_eq!(p.tick(confirm + Duration::from_secs(60)).launches.len(), 1);
        assert_eq!(p.entry("a").phase, Phase::Failed, "a recheck keeps the verdict on screen");
    }

    #[test]
    fn a_timeout_shows_at_once() {
        let now = Instant::now();
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let work = p.tick(now);
        p.answer(now, &work.launches[0], one("a", Answer { timed_out: true, ..answer(Some("bad"), 1) }));
        assert_eq!(p.entry("a").phase, Phase::Failed);
    }

    #[test]
    fn a_new_epoch_overtakes_the_probe_still_out() {
        let now = Instant::now();
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let old = p.tick(now).launches.remove(0);
        p.route(now, Route { core_epoch: 2, ..route(1) });
        assert!(p.tick(now).launches.is_empty(), "waits for the burst to settle");
        let later = now + MOVE_SETTLE;
        let new = p.tick(later).launches.remove(0);
        p.answer(later, &old, one("a", answer(Some("old"), 1)));
        assert!(p.loading("a"));
        p.answer(later, &new, one("a", Answer { core_epoch: Some(2), ..answer(Some("new"), 1) }));
        assert_eq!(p.entry("a").value, Some("new"));
    }

    #[test]
    fn refresh_keeps_the_value_and_ignores_the_throttle() {
        let now = Instant::now();
        let mut p = settled(now);
        p.refresh(["a".to_string()]);
        assert_eq!(p.tick(now).launches.len(), 1);
        assert_eq!(p.entry("a").value, Some("ok"));
        assert!(p.loading("a"));
        // Off screen too, and the answer stays until the route moves.
        p.refresh(["b".to_string()]);
        let work = p.tick(now);
        p.answer(now, &work.launches[0], one("b", answer(Some("ok"), 1)));
        assert_eq!(p.entry("b").phase, Phase::Fresh);
        p.route(now, Route { core_epoch: 2, ..route(1) });
        assert_eq!(p.entry("b").phase, Phase::Empty);
    }

    #[test]
    fn an_answer_under_a_newer_version_waits_for_its_check() {
        let now = Instant::now();
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let launch = p.tick(now).launches.remove(0);
        p.answer(now, &launch, one("a", answer(Some("ok"), 2)));
        assert!(p.loading("a"));
        let work = p.tick(now);
        assert!(work.resync);
        assert!(work.verify.is_some());
        p.route(now, route(2));
        p.verified(now, Some(Check { core_epoch: 1, version: 2, held: vec![true] }));
        assert_eq!(p.entry("a").phase, Phase::Fresh);
    }

    #[test]
    fn a_node_answer_also_fills_the_targets_it_was_not_asked_for() {
        let now = Instant::now();
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&[""]));
        let launch = p.tick(now).launches.remove(0);
        let mut answers = one("", answer(Some("ip"), 1));
        answers.insert("node".into(), answer(Some("ip"), 1));
        p.answer(now, &launch, answers);
        assert_eq!(p.entry("node").value, Some("ip"));
    }

    #[test]
    fn leaving_the_screen_forgets_what_had_not_launched() {
        let now = Instant::now();
        let mut p = settled(now);
        p.route(now, Route { core_epoch: 2, ..route(1) });
        assert!(p.loading("a"));
        p.watch(set(&[]));
        assert_eq!(p.entry("a").phase, Phase::Empty);
        assert!(p.tick(now + SETTLE).launches.is_empty());
    }

    #[test]
    fn a_pick_by_the_user_asks_failures_again_at_once() {
        let now = Instant::now();
        let mut p = probe();
        p.route(now, route(1));
        p.watch(set(&["a"]));
        let launch = p.tick(now).launches.remove(0);
        p.answer(now, &launch, one("a", Answer { timed_out: true, ..answer(None, 1) }));
        p.route(now, Route { picks: 1, version: 2, ..route(1) });
        assert_eq!(p.tick(now).launches.len(), 1);
    }
}
