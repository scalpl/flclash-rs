//! providers/route_state.dart, service_status.dart, outbound_ip.dart and
//! ip_quality.dart: runs what `RoutedProbe` asks for on short-lived threads
//! and keeps the answers the dashboard shows.
use crate::{
    event_core::Client,
    ip_quality::{self, Failure, IpQuality, Records, Source},
    routed_probe::{Answer, Check as RouteCheck, Launch, Phase, Route, RoutedProbe, Work},
    service_probe::{self as service, Check, IpInfo, Status},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

const RETRY: [u64; 5] = [1, 2, 5, 10, 30];

#[derive(Clone)]
pub enum Core {
    /// The bundled core answers `probe.*` and reports its route.
    Native(Client),
    /// An external controller has neither, so the plain requests go through
    /// its HTTP port and only a node picked here counts as a route change.
    Http(reqwest::blocking::Client),
}

enum Message {
    Service(Launch, HashMap<String, Answer<Check>>),
    Ip(Launch, HashMap<String, Answer<IpInfo>>),
    Checked { services: Option<RouteCheck>, ips: Option<RouteCheck>, asked: (usize, usize) },
    Route(u64, Option<Value>),
    Quality(String, Result<IpQuality, Vec<(Source, Failure)>>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Quality {
    Loading,
    Known(IpQuality),
    Failed(Vec<(Source, Failure)>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Address {
    pub phase: Phase,
    pub ip: String,
    pub country: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServiceRow {
    pub target: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub enabled: bool,
    pub phase: Phase,
    pub check: Option<Check>,
    /// Where its traffic leaves from: the address the service saw, or the
    /// node's own when it did not say.
    pub address: Address,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub outbound: Address,
    pub services: Vec<ServiceRow>,
    pub qualities: HashMap<String, Quality>,
}

pub struct Probes {
    services: RoutedProbe<Check>,
    ips: RoutedProbe<IpInfo>,
    route: Route,
    core: Option<Core>,
    /// Messages of a core that is gone are dropped with their session.
    session: u64,
    tx: Sender<(u64, Message)>,
    rx: Receiver<(u64, Message)>,
    watching: bool,
    subscribing: bool,
    resubscribe: bool,
    failures: usize,
    retry: Option<Instant>,
    records: Records,
    qualities: HashMap<String, (Quality, Instant)>,
    wanted: HashSet<String>,
    /// The app's own requests go through the proxy port, as findProxy does.
    http: Option<reqwest::blocking::Client>,
}

impl Probes {
    pub fn new(dir: &std::path::Path) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            services: RoutedProbe::new(true, Check::failed),
            ips: RoutedProbe::new(false, |_| false),
            route: Route::default(),
            core: None,
            session: 0,
            tx,
            rx,
            watching: false,
            subscribing: false,
            resubscribe: false,
            failures: 0,
            retry: None,
            records: Records::load(dir),
            qualities: HashMap::new(),
            wanted: HashSet::new(),
            http: None,
        }
    }

    /// Whether the caller should come back soon.
    pub fn busy(&self) -> bool {
        self.services.busy() || self.ips.busy() || self.subscribing || self.qualities.values().any(|(q, _)| *q == Quality::Loading)
    }

    pub fn connect(&mut self, core: Core) {
        self.disconnect();
        self.route = Route { host_epoch: self.route.host_epoch + 1, ..Route::default() };
        if matches!(core, Core::Http(_)) {
            self.route.synced = true;
            self.route.proxied = true;
        }
        self.core = Some(core);
        self.watching = false;
    }

    /// The client through the current port and account, None without one.
    pub fn set_http(&mut self, client: Option<reqwest::blocking::Client>) {
        if let (Some(Core::Http(_)), Some(client)) = (&self.core, &client) {
            self.core = Some(Core::Http(client.clone()));
        }
        self.http = client;
    }

    pub fn disconnect(&mut self) {
        if self.core.take().is_some() {
            self.session += 1;
            self.services.reset();
            self.ips.reset();
            self.route.synced = false;
            self.route.live = false;
            self.subscribing = false;
            self.retry = None;
            self.failures = 0;
            self.qualities.retain(|_, (q, _)| *q != Quality::Loading);
        }
    }

    /// markPicked: the user chose a node, which is no churn to wait out.
    pub fn picked(&mut self) {
        self.route.picks += 1;
        if matches!(self.core, Some(Core::Http(_))) {
            self.route.version += 1;
        }
        self.apply_route(Instant::now());
    }

    fn apply_route(&mut self, now: Instant) {
        self.services.route(now, self.route.clone());
        self.ips.route(now, self.route.clone());
    }

    /// The core's own `routeChanged` event or the reply to `route.watch`.
    pub fn route_changed(&mut self, state: &Value) {
        let (Some(epoch), Some(version)) = (state["core-epoch"].as_u64(), state["route-version"].as_u64()) else { return };
        // Replies and events cross; the counters only grow within a session.
        if self.route.synced && (epoch < self.route.core_epoch || version < self.route.version) {
            return;
        }
        self.route.core_epoch = epoch;
        self.route.version = version;
        self.route.proxied = state["running"].as_bool().unwrap_or(true);
        self.route.synced = true;
        self.apply_route(Instant::now());
    }

    /// What is on screen: the services checked by themselves, and whether the
    /// outbound address and each listed service's node are shown. EXIT is
    /// appSetting.statusCardExitAddress: off, the status card shows no
    /// address and none is looked up.
    pub fn watch(&mut self, visible: bool, exit: bool, shown: &[&'static service::Target], listed: &[&'static service::Target]) {
        let mut targets = HashSet::new();
        let mut addresses = HashSet::new();
        if visible {
            targets.extend(shown.iter().map(|t| t.id.to_string()));
            if exit {
                addresses.insert(service::ROUTED.to_string());
            }
            for target in listed {
                if let Some(check) = self.services.entry(target.id).value.filter(|c| c.ip.is_empty() && !c.node.is_empty()) {
                    addresses.insert(check.node);
                }
            }
        }
        // Hidden, the targets stay watched and simply do not launch.
        if visible {
            self.services.watch(targets);
            self.ips.watch(addresses);
        }
        let live = visible && self.core.is_some() && self.route.synced;
        if live != self.route.live {
            self.route.live = live;
            self.apply_route(Instant::now());
        }
        self.wanted.clear();
        if visible {
            let mut ips: Vec<String> = self.ips.entry(service::ROUTED).value.map(|i| i.ip).into_iter().collect();
            for target in listed {
                ips.extend(self.address(&self.services.entry(target.id).value).map(|a| a.ip).filter(|ip| !ip.is_empty()));
            }
            self.wanted.extend(ips);
        }
        self.subscribe(visible);
    }

    pub fn check(&mut self, targets: impl IntoIterator<Item = String>) {
        self.services.refresh(targets);
    }

    /// _CurrentOutboundCardState._refresh.
    pub fn refresh_ip(&mut self) {
        let current = self.ips.entry(service::ROUTED).value;
        self.ips.refresh([service::ROUTED.to_string()]);
        if let Some(info) = current.filter(|i| matches!(self.qualities.get(&i.ip), Some((Quality::Failed(_), _)))) {
            self.qualities.remove(&info.ip);
        }
    }

    /// ref.invalidate: skips the stored record and asks the sources again.
    pub fn refresh_quality(&mut self, ip: &str) {
        self.ask_quality(ip);
    }

    fn subscribe(&mut self, wanted: bool) {
        let Some(Core::Native(client)) = &self.core else { return };
        if self.retry.is_some_and(|at| at > Instant::now()) && !self.resubscribe {
            return;
        }
        if self.subscribing || (wanted == self.watching && !(wanted && (self.resubscribe || !self.route.synced))) {
            return;
        }
        self.watching = wanted;
        self.resubscribe = false;
        self.subscribing = true;
        let (client, tx, session) = (client.clone(), self.tx.clone(), self.session);
        std::thread::spawn(move || {
            let reply = client.call("route.watch", json!({"watch": wanted})).ok();
            let _ = tx.send((session, Message::Route(u64::from(wanted), reply)));
        });
    }

    fn ask_quality(&mut self, ip: &str) {
        let Some(client) = self.http.clone() else { return };
        self.qualities.insert(ip.into(), (Quality::Loading, Instant::now()));
        let (tx, session, ip) = (self.tx.clone(), self.session, ip.to_string());
        std::thread::spawn(move || {
            let result = ip_quality::lookup(ip_quality::fetcher(client), &ip);
            let _ = tx.send((session, Message::Quality(ip, result)));
        });
    }

    fn address(&self, check: &Option<Check>) -> Option<Address> {
        let check = check.as_ref()?;
        if !check.ip.is_empty() {
            return Some(Address { phase: Phase::Fresh, ip: check.ip.clone(), country: check.region.clone() });
        }
        if check.node.is_empty() {
            return Some(Address { phase: Phase::Empty, ip: String::new(), country: check.region.clone() });
        }
        let entry = self.ips.entry(&check.node);
        let value = entry.value;
        Some(Address {
            phase: entry.phase,
            country: value.as_ref().map(|v| v.country.clone()).unwrap_or_else(|| check.region.clone()),
            ip: value.map(|v| v.ip).unwrap_or_default(),
        })
    }

    /// Takes answers in and sends the next questions out; true when what is
    /// shown may have changed.
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;
        while let Ok((session, message)) = self.rx.try_recv() {
            if session != self.session {
                continue;
            }
            changed = true;
            match message {
                Message::Service(launch, answers) => self.services.answer(now, &launch, answers),
                Message::Ip(launch, answers) => self.ips.answer(now, &launch, answers),
                Message::Checked { services, ips, asked } => {
                    if asked.0 > 0 {
                        self.services.verified(now, services);
                    }
                    if asked.1 > 0 {
                        self.ips.verified(now, ips);
                    }
                }
                Message::Route(watched, reply) => {
                    self.subscribing = false;
                    match reply {
                        Some(state) if watched == 1 => {
                            self.failures = 0;
                            self.retry = None;
                            self.route_changed(&state);
                        }
                        None if watched == 1 => {
                            self.watching = false;
                            self.retry = Some(now + Duration::from_secs(RETRY[self.failures.min(RETRY.len() - 1)]));
                            self.failures += 1;
                        }
                        _ => {}
                    }
                }
                Message::Quality(ip, result) => {
                    let quality = match result {
                        Ok(quality) => {
                            self.records.put(quality.clone(), crate::subscriptions::unix_now());
                            Quality::Known(quality)
                        }
                        Err(failures) => Quality::Failed(failures),
                    };
                    self.qualities.insert(ip, (quality, now));
                }
            }
        }
        for ip in self.wanted.clone() {
            let known = match self.qualities.get(&ip) {
                Some((Quality::Failed(_), at)) => at.elapsed() < ip_quality::COOLDOWN,
                Some(_) => true,
                None => false,
            };
            if known {
                continue;
            }
            changed = true;
            match self.records.fresh(&ip, crate::subscriptions::unix_now()) {
                Some(quality) => {
                    self.qualities.insert(ip, (Quality::Known(quality), now));
                }
                None => self.ask_quality(&ip),
            }
        }
        let services = self.services.tick(now);
        let ips = self.ips.tick(now);
        changed |= !services.launches.is_empty() || !ips.launches.is_empty();
        self.run(services, ips);
        changed
    }

    fn run(&mut self, services: Work, ips: Work) {
        self.resubscribe |= services.resync || ips.resync;
        let Some(core) = self.core.clone() else { return };
        let spawn = |job: Box<dyn FnOnce() -> Message + Send>| {
            let (tx, session) = (self.tx.clone(), self.session);
            std::thread::spawn(move || {
                let _ = tx.send((session, job()));
            });
        };
        for launch in services.launches {
            let core = core.clone();
            spawn(Box::new(move || {
                let answer = match &core {
                    Core::Native(client) => client
                        .call("probe.services", service::check_arguments(&launch.target, launch.route.proxied))
                        .ok()
                        .and_then(|reply| service::check_answer(&launch.target, &reply)),
                    Core::Http(client) => Some(Answer { value: Some(plain_check(client, &launch.target)), ..Answer::default() }),
                };
                let answers = answer.map(|a| (launch.target.clone(), a)).into_iter().collect();
                Message::Service(launch, answers)
            }));
        }
        for launch in ips.launches {
            let core = core.clone();
            spawn(Box::new(move || {
                let answers = match &core {
                    Core::Native(client) => {
                        let proxy = if launch.target == service::ROUTED && !launch.route.proxied { service::DIRECT } else { &launch.target };
                        client.call("probe.outboundIp", service::ip_arguments(proxy, launch.reuse.as_deref())).map(|r| service::ip_answers(&launch.target, &r)).unwrap_or_default()
                    }
                    Core::Http(client) => HashMap::from([(launch.target.clone(), Answer { value: plain_ip(client), ..Answer::default() })]),
                };
                Message::Ip(launch, answers)
            }));
        }
        if services.verify.is_some() || ips.verify.is_some() {
            let first = services.verify.unwrap_or_default();
            let second = ips.verify.unwrap_or_default();
            spawn(Box::new(move || {
                let asked = (first.len(), second.len());
                let reply = match &core {
                    Core::Native(client) => {
                        let routes: Vec<_> = first.into_iter().chain(second).collect();
                        client.call("route.check", json!({"routes": routes})).ok()
                    }
                    Core::Http(_) => None,
                };
                let check = |skip: usize, take: usize| {
                    let reply = reply.as_ref()?;
                    let held = reply["held"].as_array()?;
                    Some(RouteCheck {
                        core_epoch: reply["core-epoch"].as_u64()?,
                        version: reply["route-version"].as_u64()?,
                        held: held.iter().skip(skip).take(take).map(|h| h == &Value::Bool(true)).collect(),
                    })
                };
                Message::Checked { services: check(0, asked.0), ips: check(asked.0, asked.1), asked }
            }));
        }
    }

    pub fn view(&self, order: &[String], disabled: &[String]) -> View {
        let outbound = self.ips.entry(service::ROUTED);
        let enabled = service::enabled(order, disabled);
        View {
            outbound: Address {
                phase: outbound.phase,
                ip: outbound.value.as_ref().map(|v| v.ip.clone()).unwrap_or_default(),
                country: outbound.value.map(|v| v.country).unwrap_or_default(),
            },
            services: service::ordered(order)
                .into_iter()
                .map(|target| {
                    let entry = self.services.entry(target.id);
                    ServiceRow {
                        target: target.id,
                        label: target.label,
                        icon: target.icon,
                        enabled: enabled.iter().any(|t| t.id == target.id),
                        phase: entry.phase,
                        address: self.address(&entry.value).unwrap_or_default(),
                        check: entry.value,
                    }
                })
                .collect(),
            qualities: self.qualities.iter().map(|(ip, (q, _))| (ip.clone(), q.clone())).collect(),
        }
    }
}

/// checkReachable for the two services with no unlock rules of their own; the
/// others' rules live in the bundled core.
fn plain_check(client: &reqwest::blocking::Client, target: &str) -> Check {
    let url = match target {
        "google" => "https://www.google.com/generate_204",
        "github" => "https://github.com/",
        _ => return Check::plain(Status::NeedsCore, 0),
    };
    let started = Instant::now();
    match client.get(url).timeout(Duration::from_secs(10)).send() {
        Ok(response) => {
            let delay = started.elapsed().as_millis().max(1) as u64;
            let status = match response.status().as_u16() {
                200..=299 => Status::Available,
                401 | 403 | 429 | 451 => Status::Restricted,
                _ => Status::Unavailable,
            };
            Check::plain(status, delay)
        }
        Err(error) if error.is_timeout() => Check::plain(Status::Timeout, 0),
        Err(_) => Check::plain(Status::Failed, 0),
    }
}

fn plain_ip(client: &reqwest::blocking::Client) -> Option<IpInfo> {
    use std::io::Read;
    service::IP_SOURCES.iter().take(3).find_map(|url| {
        let response = client.get(*url).timeout(Duration::from_secs(3)).send().ok()?.error_for_status().ok()?;
        let mut body = String::new();
        response.take(4096).read_to_string(&mut body).ok()?;
        service::parse_ip(url, &body)
    })
}
