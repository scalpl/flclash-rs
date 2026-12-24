//! A Concord core this program starts and drives, behind the same `Host` the
//! Go event core gives the worker (upstream v0.9.6 lib/core/controller.dart,
//! lib/core/api/rpc_core_api.dart and core_watch.dart).
//!
//! The worker still speaks the Go event core's method names and event shapes;
//! this adapter maps them onto Concord's JSON-RPC methods and streams so the
//! rest of the program follows unchanged while the switch is under way
//! (UPSTREAM_SYNC.md, v0.9.6 stage 1). Calls with no Concord counterpart yet
//! answer `not_implemented`, which callers already treat as a missing feature.
use serde_json::{json, Map, Value};

/// The developer switch for stage 1: the path of a Concord `concord.exe`,
/// or empty for the Go event core even where a package bundles Concord.
pub const ENV: &str = "FLCLASH_RS_CONCORD";

/// The Concord core to run: the switch's, else the one a package bundles in
/// `core\` beside the program (release.yml). A cargo build has none there, so
/// development keeps the Go event core unless the switch names one.
pub fn executable() -> Option<std::path::PathBuf> {
    let path = match std::env::var_os(ENV) {
        Some(value) if value.is_empty() => return None,
        Some(value) => std::path::PathBuf::from(value),
        None => std::env::current_exe().ok()?.parent()?.join("core").join("concord.exe"),
    };
    path.is_file().then_some(path)
}

/// Unix milliseconds as the RFC 3339 text the Go events carried.
fn time(ms: &Value) -> Value {
    ms.as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| Value::String(t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)))
        .unwrap_or(Value::Null)
}

/// A `connection.watch` ConnectionInfo as the Go core's `request` event
/// (mihomo's TrackerInfo: an id string, RFC 3339 start, Metadata keys).
pub fn request_event(info: &Value) -> Option<Value> {
    let id = info["id"].as_u64()?;
    let pick = |key: &str| info.get(key).cloned().unwrap_or(Value::Null);
    let metadata = json!({
        "network": pick("network"),
        "type": pick("inboundType"),
        "sourceIP": pick("sourceIp"),
        "sourcePort": pick("sourcePort"),
        "destinationIP": pick("destinationIp"),
        "destinationPort": pick("destinationPort"),
        "host": pick("host"),
        "sniffHost": pick("sniffHost"),
        "inboundIP": pick("inboundIp"),
        "inboundPort": pick("inboundPort"),
        "inboundName": pick("inboundName"),
        "inboundUser": pick("inboundUser"),
        "dnsMode": pick("dnsMode"),
        "uid": pick("uid"),
        "process": pick("process"),
        "processPath": pick("processPath"),
        "remoteDestination": pick("remoteDestination"),
        "sourceGeoIP": pick("sourceGeoIp"),
        "destinationGeoIP": pick("destinationGeoIp"),
        "sourceIPASN": pick("sourceAsn"),
        "destinationIPASN": pick("destinationAsn"),
        "specialRules": pick("specialRules"),
        "specialProxy": pick("specialProxy"),
        "mitm": info["mitm"].as_bool().unwrap_or(false),
        "mitmRefused": info["mitmRefused"].as_bool().unwrap_or(false),
    });
    let mut event = json!({
        "id": id.to_string(),
        "start": time(&info["start"]),
        "metadata": metadata,
        "chains": pick("chains"),
        "providerChains": pick("providerChains"),
        "rule": pick("rule"),
        "rulePayload": pick("rulePayload"),
        "upload": info["upload"].as_u64().unwrap_or(0),
        "download": info["download"].as_u64().unwrap_or(0),
    });
    for key in ["ruleIndex", "failure", "dnsQueries", "timing"] {
        if info.get(key).is_some_and(|v| !v.is_null()) {
            event[key] = pick(key);
        }
    }
    Some(event)
}

/// One ConnectionDelta as the Go events, in the order the delta asks for:
/// `opened` first, then the counters, closing the ones in `closed`.
pub fn connection_events(delta: &Value) -> Vec<(&'static str, Value)> {
    let mut events: Vec<(&'static str, Value)> = delta["opened"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(request_event)
        .map(|e| ("request", e))
        .collect();
    let closed: std::collections::HashSet<u64> =
        delta["closed"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
    // Why each closed one ended, its time as text like the rest.
    let ended: std::collections::HashMap<u64, Value> = delta["ended"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let mut end = json!({"reason": e["reason"], "endedAt": time(&e["endedAt"])});
            if let Some(message) = e["message"].as_str() {
                end["message"] = message.into();
            }
            Some((e["id"].as_u64()?, end))
        })
        .collect();
    let mut traffic: Vec<Value> = delta["counters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let id = c["id"].as_u64()?;
            let mut item = json!({"id": id.to_string(), "upload": c["upload"], "download": c["download"]});
            if closed.contains(&id) {
                item["closed"] = true.into();
                if let Some(end) = ended.get(&id) {
                    item["end"] = end.clone();
                }
            }
            Some(item)
        })
        .collect();
    // Every closed id has a counter; one without would still have to close.
    let counted: std::collections::HashSet<String> =
        traffic.iter().filter_map(|i| i["id"].as_str().map(str::to_owned)).collect();
    traffic.extend(
        closed
            .iter()
            .filter(|id| !counted.contains(&id.to_string()))
            .map(|id| {
                let mut item = json!({"id": id.to_string(), "closed": true});
                if let Some(end) = ended.get(id) {
                    item["end"] = end.clone();
                }
                item
            }),
    );
    if !traffic.is_empty() {
        events.push(("requestTraffic", Value::Array(traffic)));
    }
    events
}

/// A `dns.watch` DnsEntry as the Go `dns` event: the same keys, its time as text.
pub fn dns_event(entry: &Value) -> Value {
    let mut event = entry.clone();
    event["time"] = time(&entry["time"]);
    event
}

/// A RouteStamp as the Go `routeChanged` state.
pub fn route_state(stamp: &Value) -> Option<Value> {
    Some(json!({
        "core-epoch": stamp["epoch"].as_u64()?,
        "route-version": stamp["version"].as_u64()?,
        "running": stamp["running"].as_bool().unwrap_or(false),
    }))
}

/// What an `events.watch` CoreEvent means to the worker.
#[derive(Debug, PartialEq)]
pub enum CoreEvent {
    Delay(Value),
    /// The Go `geoUpdate` event.
    Geo(Value),
    /// The Go `dialerLoop` event: the proxy's name.
    DialerLoop(Value),
    /// A module's remote files are being fetched or were: its name.
    Module(Value),
    /// `scriptNotification`, as the core tells it.
    Script(Value),
    Other,
}

pub fn core_event(event: &Value) -> CoreEvent {
    match event["type"].as_str() {
        Some("delay") => CoreEvent::Delay(json!({"name": event["name"], "url": event["url"], "value": event["value"]})),
        Some("dialerLoop") => CoreEvent::DialerLoop(event["name"].clone()),
        Some("scriptNotification") => CoreEvent::Script(event.clone()),
        Some("resourceUpdate") if event["kind"] == "mitmModule" => CoreEvent::Module(event["name"].clone()),
        Some("resourceUpdate") if event["kind"] == "geo" => {
            let phase = event["phase"].as_str().unwrap_or("");
            CoreEvent::Geo(json!({
                "type": event["name"],
                "updating": phase == "updating",
                "skipped": phase == "unchanged",
                "error": if phase == "failed" { event["error"].clone() } else { Value::Null },
            }))
        }
        _ => CoreEvent::Other,
    }
}

/// The Go core's `probe.services` / `probe.outboundIp` arguments as
/// Concord's (ServicesParams / OutboundIpParams): the proxy under `proxy`,
/// empty for the route the rules pick.
pub fn probe_params(arguments: &Value) -> Value {
    let mut params = arguments.clone();
    if let Some(map) = params.as_object_mut() {
        let proxy = map.remove("proxy-name").unwrap_or_else(|| Value::String(String::new()));
        map.insert("proxy".into(), proxy);
    }
    params
}

/// A ServiceItem or OutboundIp under the Go reply's route stamp keys; Concord
/// reports no route hits, so a changed route reprobes instead of verifying.
pub fn probe_reply(item: &Value) -> Value {
    let mut reply = item.clone();
    if let Some(map) = reply.as_object_mut() {
        for (from, to) in [("epoch", "core-epoch"), ("version", "route-version"), ("checkedAt", "checked-at")] {
            if let Some(value) = map.remove(from) {
                map.insert(to.into(), value);
            }
        }
    }
    reply
}

/// The Go core's pure calls, which a short-lived core also serves, as
/// Concord's method and params (shareLink.* became convert.*, the
/// validators validate.*, file reads take a profile ref and inline output).
pub fn pure_request(method: &str, arguments: &Value) -> Option<(&'static str, Value)> {
    let path = || json!({"path": arguments["path"]});
    Some(match method {
        "shareLink.encode" => ("convert.encodeLinks", json!({"proxies": arguments["proxies"]})),
        "shareLink.decode" => ("convert.decodeLinks", json!({"lines": arguments["lines"]})),
        "proxy.validate" => ("validate.proxies", json!({"proxies": arguments["proxies"]})),
        "filter.validate" => ("validate.filters", json!({"filters": arguments["filters"]})),
        "ruleSet.dump" => ("ruleSet.dump", json!({"profile": path(), "output": {"inline": true}})),
        "ruleSet.compile" => ("ruleSet.compile", json!({"name": arguments["name"], "url": arguments["url"]})),
        "config.decrypt" => (
            "config.decrypt",
            json!({"profile": path(), "key": arguments["age-secret-key"], "output": {"inline": true}}),
        ),
        "proxy.convert" => ("convert.subscription", json!({"profile": path()})),
        "mitm.readModule" => ("mitm.readModule", arguments.clone()),
        "mitm.validate" => ("mitm.validate", arguments.clone()),
        _ => return None,
    })
}

/// A reply to `pure_request` in the shape the Go core gave it.
pub fn pure_reply(method: &str, reply: Value) -> Value {
    let field = match method {
        "shareLink.encode" => "links",
        "shareLink.decode" => "results",
        "proxy.validate" | "filter.validate" => "issues",
        "ruleSet.dump" | "config.decrypt" => "text",
        "proxy.convert" => "proxies",
        _ => return reply,
    };
    reply.get(field).cloned().unwrap_or(Value::Null)
}

/// A LogEntry as the log line the Go core's events gave the log page.
pub fn log_line(entry: &Value) -> Option<String> {
    let text = entry["text"].as_str()?;
    let level: String = entry["level"].as_str().unwrap_or("info").chars().take(32).collect();
    Some(format!("[{level}] {text}").chars().take(2048).collect())
}

/// A Clash `PATCH /configs` body (the Go core's `config.update`) as
/// `config.patch` params; keys Concord does not change live are left out.
pub fn patch_params(body: &Value) -> Value {
    let mut params = Map::new();
    let Some(body) = body.as_object() else { return Value::Object(params) };
    for (key, value) in body {
        let name = match key.as_str() {
            "allow-lan" => "allowLan",
            "bind-address" => "bindAddress",
            "lan-allowed-ips" => "lanAllowedIps",
            "lan-disallowed-ips" => "lanDisallowedIps",
            "mixed-port" => "mixedPort",
            "find-process-mode" => "findProcessMode",
            "mode" => "mode",
            "log-level" => "logLevel",
            "ipv6" => "ipv6",
            "tcp-concurrent" => "tcpConcurrent",
            "unified-delay" => "unifiedDelay",
            "authentication" => "authentication",
            "geo-auto-update" => "geoAutoUpdate",
            "geo-update-interval" => "geoUpdateInterval",
            "geox-url" => "geoxUrl",
            "tun" => {
                let mut tun = Map::new();
                for (k, v) in value.as_object().into_iter().flatten() {
                    match k.as_str() {
                        "enable" => tun.insert("enable".into(), v.clone()),
                        "device" => tun.insert("device".into(), v.clone()),
                        "auto-route" => tun.insert("autoRoute".into(), v.clone()),
                        _ => None,
                    };
                }
                if tun.contains_key("enable") {
                    params.insert("tun".into(), Value::Object(tun));
                }
                continue;
            }
            "options" => {
                if let Some(timeout) = value.get("delay-test-timeout") {
                    params.insert("options".into(), json!({"delayTestTimeout": timeout}));
                }
                continue;
            }
            _ => continue,
        };
        params.insert(name.into(), value.clone());
    }
    Value::Object(params)
}

/// The profile the core applies: this program, as the host, gives the
/// controller and secret itself (upstream task.dart clears them).
pub fn profile_text(payload: &str) -> anyhow::Result<String> {
    let mut yaml: serde_yaml::Value = serde_yaml::from_str(payload)?;
    for key in ["external-controller", "external-controller-cors", "external-controller-tls", "external-controller-unix", "external-controller-pipe", "secret"] {
        if let Some(map) = yaml.as_mapping_mut() {
            map.remove(key);
        }
    }
    Ok(serde_yaml::to_string(&yaml)?)
}

/// The controller address the core listens on, from the client's endpoint.
pub fn controller(endpoint: &str) -> anyhow::Result<String> {
    let address = url::Url::parse(endpoint)?;
    Ok(format!("127.0.0.1:{}", address.port_or_known_default().unwrap_or(9090)))
}

#[cfg(windows)]
pub use windows::{start, Client, OneShot};

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::concord_core::{CallError, Core, Subscription, WatchEvent};
    use crate::event_core::{Event, Host};
    use anyhow::{bail, Result};
    use std::{
        collections::VecDeque,
        fs,
        path::{Path, PathBuf},
        sync::{
            atomic::{AtomicBool, AtomicU64, Ordering},
            mpsc::{self, SyncSender},
            Arc, Mutex,
        },
        thread,
        time::Duration,
    };

    /// How many batches each stream may have in flight.
    const DEPTH: u64 = 4;
    const LOG_LIMIT: usize = 256;

    // mapping.dart hostSettingsOf: omission would retain an earlier grant.
    fn cors_arg(enabled: bool) -> Value {
        json!({"allowOrigins": if enabled { vec!["*"] } else { vec![] }, "allowPrivateNetwork": enabled})
    }

    /// The profile a reload writes before `config.apply` takes it whole.
    const STAGED_PROFILE: &str = "pending.yaml";

    /// `config.apply` params for a whole profile file (ConfigApplyParams.source.whole): the
    /// selections, options and host settings ride with it as they did beside `profile` before.
    fn whole_apply(path: &Path, selected: Value, timeout: u64, capture: bool, controller: &str, secret: &str, cors: bool, inbound: &Value) -> Value {
        let mut whole = json!({
            "path": path.to_string_lossy(),
            "selection": if selected.is_object() { selected } else { json!({}) },
            "options": {"delayTestTimeout": timeout, "mitmCapture": capture},
            "host": {"externalController": controller, "secret": secret, "externalControllerCors": cors_arg(cors)},
        });
        // v0.9.7 e143ebd: the ports tailnet peers may reach, whole; absent opens none.
        if !inbound.is_null() {
            whole["tailscaleInbound"] = inbound.clone();
        }
        json!({"source": {"whole": whole}})
    }

    struct Session {
        core: Core,
        home: PathBuf,
        controller: String,
        secret: String,
        controller_cors: Mutex<bool>,
        /// Tailscale.openInbound, sent with every apply.
        tailscale_inbound: Mutex<Value>,
        probe_timeout: AtomicU64,
        /// Options.mitmCapture, sent with every options change: one that
        /// leaves it out turns capture off.
        mitm_capture: AtomicBool,
        /// hostCredential: what this app's own requests carry to the mixed
        /// port, which MITM then leaves alone; new with each core.
        host_credential: String,
        quit: AtomicBool,
        dropped: AtomicU64,
        delays: Mutex<crate::delay::Events>,
        route: Mutex<Option<Value>>,
        /// The latest RouteStamp, for `route.watch` callers.
        stamp: Mutex<Option<Value>>,
        logs: Mutex<VecDeque<String>>,
        log_watch: Mutex<Option<Subscription>>,
        traffic: Mutex<Option<(bool, Subscription, Value)>>,
        pump: Mutex<Option<thread::JoinHandle<()>>>,
        /// The profile text the core last accepted, for a reload's rollback: a host's apply is
        /// saved under `accepted/`, not as a `config.yaml` this side could read back.
        accepted: Mutex<Option<String>>,
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.quit.store(true, Ordering::Relaxed);
        }
    }

    #[derive(Clone)]
    pub struct Client(Arc<Session>);

    impl Client {
        pub fn take_logs(&self) -> Vec<String> {
            self.0.logs.lock().map(|mut logs| logs.drain(..).collect()).unwrap_or_default()
        }
        pub fn take_delays(&self) -> Vec<Value> {
            self.0.delays.lock().map(|mut d| d.take()).unwrap_or_default()
        }
        pub fn take_route(&self) -> Option<Value> {
            self.0.route.lock().ok()?.take()
        }
        pub fn dropped(&self) -> u64 {
            self.0.dropped.load(Ordering::Relaxed)
        }
        pub fn set_controller_cors(&self, enabled: bool) -> Result<()> {
            let mut current = self.0.controller_cors.lock().map_err(|_| anyhow::anyhow!("控制器设置锁异常"))?;
            self.0.core.call("config.patch", json!({"externalControllerCors": cors_arg(enabled)}))?;
            *current = enabled;
            Ok(())
        }

        /// rpc_core_api.dart updateNetwork: another uplink resets the
        /// network, anything else takes the soft path.
        pub fn update_network(&self, interface_changed: bool) -> Result<()> {
            self.0.core.call("network.update", json!({"interfaceChanged": interface_changed}))?;
            Ok(())
        }

        /// Takes effect with the next apply, as the core reads it from there only.
        pub fn set_tailscale_inbound(&self, inbound: Value) {
            if let Ok(mut current) = self.0.tailscale_inbound.lock() {
                *current = inbound;
            }
        }

        pub fn set_probe_timeout(&self, timeout: u64) -> Result<()> {
            self.0.core.call("config.patch", json!({"options":{"delayTestTimeout":timeout,"mitmCapture":self.0.mitm_capture.load(Ordering::Relaxed)}}))?;
            self.0.probe_timeout.store(timeout, Ordering::Relaxed);
            Ok(())
        }

        pub fn set_mitm_capture(&self, capture: bool) -> Result<()> {
            self.0.core.call("config.patch", json!({"options":{"delayTestTimeout":self.0.probe_timeout.load(Ordering::Relaxed),"mitmCapture":capture}}))?;
            self.0.mitm_capture.store(capture, Ordering::Relaxed);
            Ok(())
        }

        /// `user:password` for this app's requests through the mixed port.
        pub fn host_credential(&self) -> &str {
            &self.0.host_credential
        }

        /// The Go core's method names, mapped onto Concord's.
        pub fn call_checked(&self, method: &str, arguments: Value) -> std::result::Result<Value, CallError> {
            let core = &self.0.core;
            if let Some((concord, params)) = pure_request(method, &arguments) {
                return core.call(concord, params).map(|reply| pure_reply(method, reply));
            }
            match method {
                "config.update" => core.call("config.patch", patch_params(&arguments)),
                // proxies.dart changeProxy: selectProxy, then closeConnections
                // or resetNetwork; a delay test is delay.test.
                "proxy.select" => core.call(
                    "proxy.select",
                    json!({"group": arguments["group-name"], "proxy": arguments["proxy-name"]}),
                ),
                "connection.closeAll" => core.call("connection.close", json!({"all": true})),
                "connection.reset" => core.call("network.reset", json!({})),
                "proxy.testDelay" => core.call(
                    "delay.test",
                    json!({"proxy": arguments["proxy-name"], "url": arguments["test-url"], "timeout": arguments["timeout"]}),
                ),
                "proxy.definition" => core.call("proxy.definition", arguments).map(|r| r["proxy"].clone()),
                // Concord reads GeoIP from the MMDB and keeps no GeoIP.dat
                // (GeoFile::ALL); resources::files leaves it out.
                "geo.update" if arguments["type"] == "GEOIP" => Ok(json!({})),
                "dns.clearCache" | "geo.update" | "provider.update" => core.call(method, arguments),
                "profile.clearEffect" => core.call("profile.clearEffect", json!({"profileId": arguments["profile-id"]})),
                "core.gc" => core.call("core.releaseMemory", json!({})),
                // getMemoryStats: Concord reports its resident size, no Go heap.
                "core.memory" => core.call("core.stats", json!({})).map(|stats| json!({"rss": stats["rss"]})),
                "traffic.current" | "traffic.total" => self.traffic(method == "traffic.total", arguments["only-proxy"].as_bool().unwrap_or(false)),
                "log.start" => {
                    let watch = core.watch("log.watch", json!({}), DEPTH)?;
                    *self.0.log_watch.lock().map_err(|_| CallError::ipc("IPC 锁异常"))? = Some(watch);
                    Ok(Value::Null)
                }
                "log.stop" => {
                    self.0.log_watch.lock().map_err(|_| CallError::ipc("IPC 锁异常"))?.take();
                    Ok(Value::Null)
                }
                // The route stream stays open; a watcher is given its latest stamp.
                "route.watch" => self
                    .0
                    .stamp
                    .lock()
                    .ok()
                    .and_then(|stamp| stamp.as_ref().and_then(route_state))
                    .ok_or_else(|| CallError::new("unavailable", "Concord 内核尚未报告路由状态")),
                "probe.services" => core
                    .call("probe.services", probe_params(&arguments))
                    .map(|list| Value::Array(list["items"].as_array().into_iter().flatten().map(probe_reply).collect())),
                "probe.outboundIp" => core.call("probe.outboundIp", probe_params(&arguments)).map(|ip| probe_reply(&ip)),
                // MITM and the rest call Concord's own methods by name.
                _ if method.starts_with("mitm.") => core.call(method, arguments),
                // rpc_core_api.dart: the tailnet's calls name the network.
                // core_manager.dart / actions/usage.dart: the traffic batches.
                "usage.take" | "usage.stop" => core.call(method, json!({})),
                "usage.ack" => core.call(method, json!({"id": arguments["id"]})),
                "mesh.status" | "mesh.login" | "mesh.logout" => core.call(method, json!({"network": "tailscale"})),
                // mesh_api.dart setExitNode / pingPeer.
                "mesh.setExitNode" => core.call(method, json!({"network": "tailscale", "exitNode": arguments["exitNode"]})),
                "mesh.ping" => core.call(
                    method,
                    json!({"network": "tailscale", "addr": arguments["addr"], "timeoutMs": arguments["timeoutMs"].as_u64().unwrap_or(5000)}),
                ),
                _ => Err(CallError::new(CallError::NOT_IMPLEMENTED, format!("Concord 内核尚未接入 {method}"))),
            }
        }

        pub fn call(&self, method: &str, arguments: Value) -> Result<Value> {
            self.call_checked(method, arguments).map_err(Into::into)
        }

        /// traffic.watch's latest sample, its subscription kept for the next ask.
        fn traffic(&self, total: bool, only_proxy: bool) -> std::result::Result<Value, CallError> {
            let mut slot = self.0.traffic.lock().map_err(|_| CallError::ipc("IPC 锁异常"))?;
            if slot.as_ref().is_none_or(|(only, _, _)| *only != only_proxy) {
                let watch = self.0.core.watch("traffic.watch", json!({"onlyProxy": only_proxy}), DEPTH)?;
                let snapshot = watch.snapshot.clone();
                *slot = Some((only_proxy, watch, snapshot));
            }
            let (_, watch, latest) = slot.as_mut().expect("traffic stream");
            while let Some(event) = watch.try_next() {
                match event {
                    WatchEvent::Batch { data, .. } => {
                        if let Some(sample) = data.last() {
                            *latest = sample.clone();
                        }
                    }
                    WatchEvent::Resync => {
                        slot.take();
                        drop(slot);
                        return self.traffic(total, only_proxy);
                    }
                }
            }
            Ok(if total {
                json!({"up": latest["totalUp"], "down": latest["totalDown"]})
            } else {
                json!({"up": latest["up"], "down": latest["down"]})
            })
        }

        fn apply(&self, payload: &str, selected: Value) -> Result<()> {
            // ApplySource::Whole (Concord 75f4014): the core reads the file and keeps what it
            // accepts itself; the staging copy is ours to remove.
            let path = self.0.home.join(STAGED_PROFILE);
            fs::write(&path, profile_text(payload)?)?;
            // Serialize with the live patch so a profile reload cannot restore a revoked grant.
            let cors = self.0.controller_cors.lock().map_err(|_| anyhow::anyhow!("控制器设置锁异常"))?;
            let inbound = self.0.tailscale_inbound.lock().map(|i| i.clone()).unwrap_or(Value::Null);
            let applied = self.0.core.call("config.apply", whole_apply(&path, selected, self.0.probe_timeout.load(Ordering::Relaxed), self.0.mitm_capture.load(Ordering::Relaxed), &self.0.controller, &self.0.secret, *cors, &inbound));
            drop(cors);
            let _ = fs::remove_file(&path);
            let applied = applied?;
            *self.0.accepted.lock().map_err(|_| anyhow::anyhow!("配置锁异常"))? = Some(payload.to_owned());
            if let Some(warnings) = applied["warnings"].as_array().filter(|w| !w.is_empty()) {
                let mut logs = self.0.logs.lock().map_err(|_| anyhow::anyhow!("日志锁异常"))?;
                for warning in warnings.iter().take(64) {
                    if let Some(message) = warning["message"].as_str() {
                        logs.push_back(format!("[warning] {}: {message}", warning["path"].as_str().unwrap_or("")));
                    }
                }
                while logs.len() > LOG_LIMIT {
                    logs.pop_front();
                }
            }
            Ok(())
        }

        pub fn reload(&self, payload: &str, selected: Value) -> Result<Value> {
            self.reload_with_rollback(payload, selected.clone(), selected)
        }

        pub fn reload_with_rollback(&self, payload: &str, selected: Value, rollback: Value) -> Result<Value> {
            let old = self.0.accepted.lock().map_err(|_| anyhow::anyhow!("配置锁异常"))?.clone();
            if let Err(error) = self.apply(payload, selected) {
                // A rejected profile leaves the core refusing every connection until one loads.
                if let Some(Err(rollback)) = old.map(|old| self.apply(&old, rollback)) {
                    bail!("{error}；Concord 内核配置恢复失败：{rollback}");
                }
                return Err(error);
            }
            Ok(Value::Null)
        }
    }

    /// Starts a Concord core in `home`, applies `runtime` with the selections
    /// and starts its listeners (controller.dart setupConfig, setup.dart
    /// startEngine); its streams feed the returned events.
    /// A short-lived core of our own for the pure calls when none runs, as
    /// event_core::Helper is for the Go core: initialised, no config, no
    /// listener; dropping it ends the process.
    pub struct OneShot(Core);

    impl OneShot {
        pub fn start(executable: &Path, home: &Path) -> std::result::Result<Self, CallError> {
            Core::start(executable, home).map(Self).map_err(|error| CallError::ipc(format!("{error:#}")))
        }

        pub fn call(&self, method: &str, arguments: Value) -> std::result::Result<Value, CallError> {
            match pure_request(method, &arguments) {
                Some((concord, params)) => self.0.call(concord, params).map(|reply| pure_reply(method, reply)),
                None => Err(CallError::new(CallError::NOT_IMPLEMENTED, format!("Concord 辅助内核不提供 {method}"))),
            }
        }

        pub fn alive(&mut self) -> bool {
            self.0.alive()
        }
    }

    pub fn start(
        executable: &Path,
        home: &Path,
        runtime: &Path,
        endpoint: &str,
        secret: &str,
        controller_cors: bool,
        tailscale_inbound: Value,
        selected: Value,
        probe_timeout: u64,
        mitm_capture: bool,
        through_helper: bool,
    ) -> Result<Host> {
        let (core, mut child) = Core::launch(executable, home, through_helper)?;
        let session = Arc::new(Session {
            core,
            home: home.to_owned(),
            controller: controller(endpoint)?,
            secret: secret.into(),
            controller_cors: Mutex::new(controller_cors),
            tailscale_inbound: Mutex::new(tailscale_inbound),
            probe_timeout: AtomicU64::new(probe_timeout),
            mitm_capture: AtomicBool::new(mitm_capture),
            host_credential: format!("flclash-rs:{}", crate::credentials::random_secret()?),
            quit: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
            delays: Default::default(),
            route: Default::default(),
            stamp: Default::default(),
            logs: Default::default(),
            log_watch: Default::default(),
            traffic: Default::default(),
            pump: Default::default(),
            accepted: Default::default(),
        });
        let client = Client(session.clone());
        let opened = (|| -> Result<mpsc::Receiver<Event>> {
            client.apply(&fs::read_to_string(runtime)?, selected)?;
            // An apply keeps it.
            session.core.call("config.patch", json!({"hostCredential": session.host_credential}))?;
            let (tx, rx) = mpsc::sync_channel(256);
            let streams = Streams::open(&session.core)?;
            let pumped = session.clone();
            let pump = thread::Builder::new().name("concord-events".into()).spawn(move || pump(pumped, streams, tx))?;
            *session.pump.lock().map_err(|_| anyhow::anyhow!("事件线程锁异常"))? = Some(pump);
            session.core.call("engine.start", json!({}))?;
            // core.dart _loadCapabilities: a core that cannot tell keeps
            // everything.
            if let Ok(reply) = session.core.call("core.capabilities", json!({})) {
                crate::core_capabilities::set(crate::core_capabilities::Capabilities::from_reply(&reply));
            }
            Ok(rx)
        })();
        match opened {
            Ok(events) => Ok(Host {
                child,
                client: crate::event_core::Client::Concord(client),
                events,
            }),
            Err(error) => {
                session.quit.store(true, Ordering::Relaxed);
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    /// The streams the Go core pushed as events, each reopened on a resync.
    struct Streams {
        connections: Subscription,
        dns: Subscription,
        route: Subscription,
        events: Subscription,
    }

    impl Streams {
        fn open(core: &Core) -> std::result::Result<Self, CallError> {
            Ok(Self {
                connections: core.watch("connection.watch", json!({"counters": true}), DEPTH)?,
                dns: core.watch("dns.watch", json!({}), DEPTH)?,
                route: core.watch("route.watch", json!({}), DEPTH)?,
                events: core.watch("events.watch", json!({"delays": true}), DEPTH)?,
            })
        }
    }

    fn reopen(core: &Core, slot: &mut Subscription, method: &str, params: Value) -> bool {
        match core.watch(method, params, DEPTH) {
            Ok(watch) => {
                *slot = watch;
                true
            }
            Err(_) => false,
        }
    }

    fn pump(session: Arc<Session>, mut streams: Streams, tx: SyncSender<Event>) {
        let send = |kind: &str, data: Value| {
            if data.to_string().len() > 16 * 1024 || tx.try_send(Event { kind: kind.into(), data }).is_err() {
                session.dropped.fetch_add(1, Ordering::Relaxed);
            }
        };
        let mut route = |stamp: &Value| {
            if let Ok(mut latest) = session.stamp.lock() {
                *latest = Some(stamp.clone());
            }
            if let (Some(state), Ok(mut route)) = (route_state(stamp), session.route.lock()) {
                *route = Some(state);
            }
        };
        let open_connections = |snapshot: &Value| {
            let infos = snapshot["connections"].as_array().into_iter().flatten();
            let mut opened: Vec<Value> = infos.filter_map(request_event).collect();
            crate::connection_owner::fill(opened.iter_mut());
            opened.into_iter().for_each(|event| send("request", event));
        };
        open_connections(&streams.connections.snapshot);
        route(&streams.route.snapshot);
        while !session.quit.load(Ordering::Relaxed) {
            let mut idle = true;
            while let Some(event) = streams.connections.try_next() {
                idle = false;
                match event {
                    WatchEvent::Batch { data, .. } => {
                        for delta in &data {
                            let mut events = connection_events(delta);
                            let opened = events.iter_mut().filter(|(kind, _)| *kind == "request");
                            crate::connection_owner::fill(opened.map(|(_, event)| event));
                            events.into_iter().for_each(|(kind, event)| send(kind, event));
                        }
                    }
                    WatchEvent::Resync => {
                        if !reopen(&session.core, &mut streams.connections, "connection.watch", json!({"counters": true})) {
                            return;
                        }
                        open_connections(&streams.connections.snapshot);
                        break;
                    }
                }
            }
            while let Some(event) = streams.dns.try_next() {
                idle = false;
                match event {
                    WatchEvent::Batch { data, .. } => data.iter().for_each(|entry| send("dns", dns_event(entry))),
                    WatchEvent::Resync => {
                        if !reopen(&session.core, &mut streams.dns, "dns.watch", json!({})) {
                            return;
                        }
                        break;
                    }
                }
            }
            while let Some(event) = streams.route.try_next() {
                idle = false;
                match event {
                    WatchEvent::Batch { data, .. } => data.last().into_iter().for_each(&mut route),
                    WatchEvent::Resync => {
                        if !reopen(&session.core, &mut streams.route, "route.watch", json!({})) {
                            return;
                        }
                        route(&streams.route.snapshot);
                        break;
                    }
                }
            }
            while let Some(event) = streams.events.try_next() {
                idle = false;
                match event {
                    WatchEvent::Batch { data, .. } => {
                        for event in &data {
                            match core_event(event) {
                                CoreEvent::Delay(delay) => {
                                    if let Ok(mut delays) = session.delays.lock() {
                                        delays.offer(&delay);
                                    }
                                }
                                CoreEvent::Geo(geo) => send("geoUpdate", geo),
                                CoreEvent::DialerLoop(name) => send("dialerLoop", name),
                                CoreEvent::Module(name) => send("mitmModule", name),
                                CoreEvent::Script(notice) => send("scriptNotification", notice),
                                CoreEvent::Other => {}
                            }
                        }
                    }
                    WatchEvent::Resync => {
                        if !reopen(&session.core, &mut streams.events, "events.watch", json!({"delays": true})) {
                            return;
                        }
                        break;
                    }
                }
            }
            if let Ok(mut slot) = session.log_watch.lock() {
                let mut resync = false;
                if let Some(watch) = slot.as_ref() {
                    while let Some(event) = watch.try_next() {
                        idle = false;
                        match event {
                            WatchEvent::Batch { data, .. } => {
                                if let Ok(mut logs) = session.logs.lock() {
                                    logs.extend(data.iter().filter_map(log_line));
                                    while logs.len() > LOG_LIMIT {
                                        logs.pop_front();
                                    }
                                }
                            }
                            WatchEvent::Resync => {
                                resync = true;
                                break;
                            }
                        }
                    }
                }
                if resync {
                    *slot = session.core.watch("log.watch", json!({}), DEPTH).ok();
                }
            }
            if idle {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_reads_as_the_go_request_event() {
        let info = json!({
            "id": 7, "start": 1_700_000_000_123i64, "network": "tcp", "sourceIp": "127.0.0.1", "sourcePort": 50000,
            "destinationIp": "1.2.3.4", "destinationPort": 443, "host": "example.test", "inboundType": "mixed",
            "processPath": "C:\\app.exe", "chains": ["node", "Proxy"], "rule": "DOMAIN", "rulePayload": "example.test",
            "ruleIndex": 3, "upload": 10, "download": 20, "dnsQueries": [5]
        });
        let event = request_event(&info).unwrap();
        assert_eq!(event["id"], "7");
        assert_eq!(event["start"], "2023-11-14T22:13:20.123Z");
        assert_eq!(event["metadata"]["destinationIP"], "1.2.3.4");
        assert_eq!(event["metadata"]["host"], "example.test");
        assert_eq!(event["ruleIndex"], 3);
        assert!(event.get("failure").is_none());
        let tracker = crate::connection_log::Tracker::from_json(&event).unwrap();
        assert_eq!(tracker.id, "7");
        assert_eq!(tracker.rule, "DOMAIN");
    }

    #[test]
    fn a_delta_opens_then_counts_then_closes() {
        let delta = json!({
            "opened": [{"id": 1, "start": 0, "network": "udp", "sourceIp": "", "sourcePort": 0, "destinationPort": 53, "inboundType": "tun", "chains": [], "rule": "", "upload": 0, "download": 0}],
            "counters": [{"id": 1, "upload": 5, "download": 6}, {"id": 2, "upload": 1, "download": 1}],
            "closed": [1, 3],
            "ended": [{"id": 3, "reason": "remote", "endedAt": 1_768_464_000_000_i64}]
        });
        let events = connection_events(&delta);
        assert_eq!(events[0].0, "request");
        assert_eq!(events[1].0, "requestTraffic");
        let traffic = events[1].1.as_array().unwrap();
        assert_eq!(traffic[0], json!({"id":"1","upload":5,"download":6,"closed":true}));
        assert_eq!(traffic[1], json!({"id":"2","upload":1,"download":1}));
        // Why it ended rides with the close, its time as text.
        assert_eq!(traffic[2], json!({"id":"3","closed":true,"end":{"reason":"remote","endedAt":"2026-01-15T08:00:00.000Z"}}));
    }

    #[test]
    fn core_events_become_delay_geo_and_loop_events() {
        assert_eq!(
            core_event(&json!({"type":"delay","name":"a","url":"u","value":12})),
            CoreEvent::Delay(json!({"name":"a","url":"u","value":12}))
        );
        let CoreEvent::Geo(geo) = core_event(&json!({"type":"resourceUpdate","kind":"geo","name":"GEOSITE","phase":"unchanged"})) else {
            panic!()
        };
        assert_eq!(geo["type"], "GEOSITE");
        assert_eq!(geo["skipped"], true);
        assert_eq!(geo["updating"], false);
        assert_eq!(core_event(&json!({"type":"dialerLoop","name":"n"})), CoreEvent::DialerLoop(json!("n")));
        assert_eq!(core_event(&json!({"type":"resourceUpdate","kind":"ruleProvider","name":"x","phase":"updated"})), CoreEvent::Other);
        assert_eq!(route_state(&json!({"epoch":2,"version":5})).unwrap(), json!({"core-epoch":2,"route-version":5,"running":false}));
    }

    #[test]
    fn a_clash_patch_becomes_config_patch_params() {
        let params = patch_params(&json!({
            "tun": {"enable": true, "auto-route": false, "stack": "gvisor"},
            "mode": "global", "log-level": "info", "allow-lan": true, "port": 7890,
            "options": {"delay-test-timeout": 3000}
        }));
        assert_eq!(params, json!({
            "tun": {"enable": true, "autoRoute": false},
            "mode": "global", "logLevel": "info", "allowLan": true,
            "options": {"delayTestTimeout": 3000}
        }));
    }

    #[test]
    fn probes_take_concord_arguments_and_give_go_stamps() {
        let services = crate::service_probe::check_arguments("netflix", true);
        assert_eq!(probe_params(&services), json!({"proxy":"", "names":["netflix"], "timeout": services["timeout"]}));
        let ip = probe_params(&crate::service_probe::ip_arguments("JP-02", None));
        assert_eq!(ip["proxy"], "JP-02");
        assert!(ip.get("proxy-name").is_none());
        let item = json!({"name":"netflix","status":"available","region":"JP","delay":80,"chains":["JP-02"],"checkedAt":5,"epoch":2,"version":9});
        let reply = Value::Array(vec![probe_reply(&item)]);
        let answer = crate::service_probe::check_answer("netflix", &reply).unwrap();
        assert_eq!((answer.core_epoch, answer.version), (Some(2), Some(9)));
        assert!(answer.hits.is_empty());
        let outbound = probe_reply(&json!({"url":"https://ipinfo.io/json","body":"{\"ip\":\"198.51.100.1\",\"country\":\"JP\"}","delay":5,"chains":["JP-02"],"epoch":2,"version":9}));
        let answers = crate::service_probe::ip_answers("JP-02", &outbound);
        assert_eq!(answers["JP-02"].value.as_ref().unwrap().ip, "198.51.100.1");
        assert_eq!(answers["JP-02"].version, Some(9));
    }

    #[test]
    fn pure_calls_take_concord_names_and_give_go_replies() {
        let (method, params) = pure_request("shareLink.decode", &json!({"lines": ["a"]})).unwrap();
        assert_eq!((method, params), ("convert.decodeLinks", json!({"lines": ["a"]})));
        assert_eq!(pure_reply("shareLink.decode", json!({"results": [[{"name": "x"}]]})), json!([[{"name": "x"}]]));
        let (method, params) = pure_request("config.decrypt", &json!({"path": "C:/p.yaml", "age-secret-key": "k"})).unwrap();
        assert_eq!(method, "config.decrypt");
        assert_eq!(params, json!({"profile": {"path": "C:/p.yaml"}, "key": "k", "output": {"inline": true}}));
        assert_eq!(pure_reply("config.decrypt", json!({"text": "proxies: []"})), json!("proxies: []"));
        assert_eq!(pure_request("proxy.convert", &json!({"path": "x"})).unwrap().0, "convert.subscription");
        let issues = pure_reply("proxy.validate", json!({"issues": [{"index": 1, "message": "bad"}]}));
        assert_eq!(crate::proxy_link::issue_at(&issues, 1).as_deref(), Some("bad"));
        assert_eq!(pure_reply("ruleSet.compile", json!({"behavior": "domain", "format": "text"}))["format"], "text");
        assert!(pure_request("core.init", &json!({})).is_none());
    }

    #[test]
    fn the_host_keeps_the_controller_out_of_the_profile() {
        let text = profile_text("mixed-port: 7890\nexternal-controller: 0.0.0.0:9090\nexternal-controller-cors: {allow-origins: ['*']}\nsecret: s\nproxies: []\n").unwrap();
        assert!(!text.contains("external-controller") && !text.contains("secret"));
        assert!(text.contains("mixed-port: 7890"));
        assert_eq!(controller("http://127.0.0.1:19090").unwrap(), "127.0.0.1:19090");
    }

    /// The worker's whole start against a real core: a profile applied, the
    /// controller answering, the selection kept and a connection's events.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn a_real_core_takes_the_tailnet() {
        // task_mesh.dart _applyMesh against the real core, its control server
        // a closed local port so nothing leaves the machine.
        let Some(executable) = executable() else {
            eprintln!("{ENV} is not set");
            return;
        };
        let home = std::env::temp_dir().join(format!("flclash-rs-concord-mesh-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (mixed, control, closed) = (free(), free(), free());
        let mut config: serde_yaml::Value = serde_yaml::from_str(&format!(
            "mixed-port: {mixed}\nmode: rule\nproxies: []\nproxy-groups:\n  - {{name: Pick, type: select, proxies: [DIRECT]}}\nrules:\n  - DOMAIN-SUFFIX,ts.net,TAILSCALE\n  - MATCH,Pick\n"
        ))
        .unwrap();
        let settings = crate::tailscale::Tailscale {
            enable: true,
            control_url: format!("http://127.0.0.1:{closed}"),
            ephemeral: true,
            ..Default::default()
        };
        assert_eq!(crate::tailscale::apply_mesh(&mut config, &settings, Some("Pick"), "flclash-test").as_deref(), Some("Pick"));
        let runtime = home.join("runtime.yaml");
        std::fs::write(&runtime, serde_yaml::to_string(&config).unwrap()).unwrap();
        let endpoint = format!("http://127.0.0.1:{control}");
        let mut host = start(&executable, &home, &runtime, &endpoint, "s3cret", false, Value::Null, json!({}), 2000, false, false).unwrap();
        let mut states = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let status = host.client.call("mesh.status", Value::Null).unwrap();
            let read = crate::tailscale::Status::from_json(&status);
            assert!(["starting", "needsLogin", "needsApproval", "running", "stopped", "failed"].contains(&read.state.as_str()), "{status}");
            states.push(read.state);
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        eprintln!("mesh states: {states:?}");
        drop(host.client);
        host.child.kill().unwrap();
        host.child.wait().unwrap();
        let _ = std::fs::remove_dir_all(home);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "isolated Concord controller on an ephemeral loopback port"]
    fn a_network_change_reaches_the_core_both_ways() -> anyhow::Result<()> {
        let Some(executable) = executable() else { return Ok(()) };
        let home = std::env::temp_dir().join(format!("flclash-rs-network-{}", std::process::id()));
        std::fs::create_dir_all(&home)?;
        let endpoint = format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?);
        let runtime = home.join("runtime.yaml");
        std::fs::write(&runtime, "proxies: []\nrules: ['MATCH,DIRECT']\n")?;
        let mut host = start(&executable, &home, &runtime, &endpoint, "fixture", false, Value::Null, json!({}), 2000, false, false)?;
        let result = host.client.report_network_change(false).and_then(|_| host.client.report_network_change(true));
        drop(host.client);
        host.child.kill()?;
        host.child.wait()?;
        std::fs::remove_dir_all(home)?;
        result
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "isolated Concord controller on an ephemeral loopback port"]
    fn tailscale_inbound_goes_with_every_apply() -> anyhow::Result<()> {
        let Some(executable) = executable() else { return Ok(()) };
        let home = std::env::temp_dir().join(format!("flclash-rs-inbound-{}", std::process::id()));
        std::fs::create_dir_all(&home)?;
        let endpoint = format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?);
        let runtime = home.join("runtime.yaml");
        let profile = "proxies: []\nrules: ['MATCH,DIRECT']\n";
        std::fs::write(&runtime, profile)?;
        let mut host = start(&executable, &home, &runtime, &endpoint, "fixture", false, json!({"tcp": [22], "udp": [53]}), json!({}), 2000, false, false)?;
        let check = || -> anyhow::Result<()> {
            // The core checks the table it is sent: TCP 1 is the node's PeerAPI.
            host.client.set_tailscale_inbound(json!({"tcp": [1], "udp": []}));
            let refused = host.client.reload(profile, json!({})).expect_err("TCP 1 is refused");
            anyhow::ensure!(format!("{refused:#}").contains("tailscaleInbound"), "{refused:#}");
            host.client.set_tailscale_inbound(Value::Null);
            host.client.reload(profile, json!({}))?;
            Ok(())
        };
        let result = check();
        drop(host.client);
        host.child.kill()?;
        host.child.wait()?;
        std::fs::remove_dir_all(home)?;
        result
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "isolated Concord controller on an ephemeral loopback port"]
    fn controller_cors_follows_the_host_across_reloads() -> anyhow::Result<()> {
        use std::time::{Duration, Instant};
        let Some(executable) = executable() else { return Ok(()) };
        let home = std::env::temp_dir().join(format!("flclash-rs-cors-{}", std::process::id()));
        std::fs::create_dir_all(&home)?;
        let endpoint = format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?);
        let runtime = home.join("runtime.yaml");
        let profile = "external-controller-cors: {allow-origins: ['*'], allow-private-network: true}\nproxies: []\nrules: ['MATCH,DIRECT']\n";
        std::fs::write(&runtime, profile)?;
        let mut host = start(&executable, &home, &runtime, &endpoint, "fixture", false, Value::Null, json!({}), 2000, false, false)?;
        let check = || -> anyhow::Result<()> {
            let client = reqwest::blocking::Client::builder()
                .no_proxy().pool_max_idle_per_host(0).timeout(Duration::from_secs(1)).build()?;
            let expect = |enabled: bool| -> anyhow::Result<()> {
                // Concord rebinds the listener asynchronously after a policy change.
                let deadline = Instant::now() + Duration::from_secs(4);
                loop {
                    let response = client.request(reqwest::Method::OPTIONS, &endpoint)
                        .header("Origin", "https://board.example")
                        .header("Access-Control-Request-Method", "GET")
                        .header("Access-Control-Request-Private-Network", "true")
                        .send();
                    if let Ok(response) = response {
                        let headers = response.headers();
                        let origin = headers.get("access-control-allow-origin");
                        let private = headers.get("access-control-allow-private-network");
                        if response.status().is_success() && if enabled {
                            origin.is_some_and(|v| v == "*") && private.is_some_and(|v| v == "true")
                        } else {
                            origin.is_none() && private.is_none()
                        } {
                            return Ok(());
                        }
                    }
                    anyhow::ensure!(Instant::now() < deadline, "expected CORS enabled={enabled}");
                    std::thread::sleep(Duration::from_millis(40));
                }
            };
            expect(false)?;
            for enabled in [true, false] {
                host.client.set_controller_cors(enabled)?;
                expect(enabled)?;
                host.client.reload(profile, json!({}))?;
                expect(enabled)?;
            }
            Ok(())
        };
        let result = check();
        drop(host.client);
        host.child.kill()?;
        host.child.wait()?;
        std::fs::remove_dir_all(home)?;
        result
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn a_real_core_serves_the_worker() {
        let Some(executable) = executable() else {
            eprintln!("{ENV} is not set");
            return;
        };
        let home = std::env::temp_dir().join(format!("flclash-rs-concord-host-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (mixed, control) = (free(), free());
        let runtime = home.join("runtime.yaml");
        std::fs::write(
            &runtime,
            format!(
                "mixed-port: {mixed}\nexternal-controller: 127.0.0.1:1\nsecret: ignored\nmode: rule\nproxies: []\nproxy-groups:\n  - {{name: Pick, type: select, proxies: [REJECT, DIRECT]}}\n  - {{name: Best, type: smart, proxies: [DIRECT, REJECT], tolerance: 30, policy-priority: 'DIRECT:0.8'}}\ndns: {dns}\nrules:\n  - MATCH,Pick\n",
                dns = serde_json::to_string(&crate::dns_section::default_section()).unwrap()
            ),
        )
        .unwrap();
        let endpoint = format!("http://127.0.0.1:{control}");
        let mut host = start(&executable, &home, &runtime, &endpoint, "s3cret", false, Value::Null, json!({"Pick":"DIRECT"}), 2000, false, false).unwrap();
        let api = crate::api::Api::new(&endpoint, "s3cret").unwrap().with_events(host.client.clone());
        let proxies = api.get(&["proxies"]).unwrap();
        assert_eq!(proxies["proxies"]["Pick"]["now"], "DIRECT", "{}", proxies["proxies"]["Pick"]);
        assert!(crate::api::Api::new(&endpoint, "wrong").unwrap().get(&["proxies"]).is_err());
        // core.dart _loadCapabilities: Concord reports what it runs.
        let capabilities = crate::core_capabilities::current();
        assert!(capabilities.restricted && capabilities.supports_proxy_type("ss"), "{capabilities:?}");
        assert!(capabilities.supports_network("ws") && !capabilities.transports.is_empty(), "{capabilities:?}");
        // Concord 75f4014 refuses a rule that names a missing proxy; the reload rolls back to the
        // profile the core last accepted instead of leaving it refusing every connection.
        let broken = format!("mixed-port: {mixed}\nproxies: []\nrules:\n  - MATCH,Missing\n");
        assert!(host.client.reload(&broken, json!({"Pick": "DIRECT"})).is_err());
        let kept = api.get(&["proxies"]).unwrap();
        assert_eq!(kept["proxies"]["Pick"]["now"], "DIRECT", "{}", kept["proxies"]["Pick"]);
        // A connection through the mixed port to a local server is reported.
        let target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = target.local_addr().unwrap().port();
        // Held open: a closed one no longer has an owner to look up.
        let _held = std::net::TcpStream::connect(("127.0.0.1", mixed)).and_then(|mut s| {
            use std::io::{Read, Write};
            write!(s, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n")?;
            s.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
            let mut reply = [0u8; 64];
            assert!(s.read(&mut reply)? > 0);
            Ok(s)
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut kinds = Vec::new();
        while std::time::Instant::now() < deadline && !kinds.iter().any(|k: &String| k == "request") {
            if let Ok(event) = host.events.recv_timeout(std::time::Duration::from_millis(200)) {
                if event.kind == "request" {
                    assert_eq!(event.data["metadata"]["destinationPort"], port, "{}", event.data);
                    // No process rule asked the core for it; connection_owner did.
                    let exe = std::env::current_exe().unwrap();
                    assert_eq!(event.data["metadata"]["process"], exe.file_name().unwrap().to_str().unwrap());
                }
                kinds.push(event.kind);
            }
        }
        assert!(
            kinds.iter().any(|k| k == "request"),
            "{kinds:?} {}",
            std::fs::read_to_string(home.join("core.log")).unwrap_or_default()
        );
        // usage.dart: what went through is taken, stored and acknowledged.
        // The core records from the first take on.
        assert_eq!(crate::usage::batch_of(&host.client.call_checked("usage.take", json!({})).unwrap()).0, 0);
        let echo = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let echo_port = echo.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut s, _)) = echo.accept() {
                let mut buf = [0u8; 4];
                if s.read_exact(&mut buf).is_ok() {
                    let _ = s.write_all(&buf);
                }
            }
        });
        {
            use std::io::{Read, Write};
            let mut s = std::net::TcpStream::connect(("127.0.0.1", mixed)).unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
            write!(s, "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n\r\n").unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && s.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            s.write_all(b"ping").unwrap();
            let mut back = [0u8; 4];
            s.read_exact(&mut back).unwrap();
            assert_eq!(&back, b"ping");
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let (id, samples) = loop {
            let (id, samples) = crate::usage::batch_of(&host.client.call_checked("usage.take", json!({})).unwrap());
            if samples.iter().any(|s| s.host == "127.0.0.1" && s.up >= 4 && s.down >= 4) || std::time::Instant::now() > deadline {
                break (id, samples);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        assert!(id != 0 && samples.iter().any(|s| s.direct && s.up >= 4 && s.down >= 4), "{samples:?}");
        let mut db = crate::usage::Db::open(&home.join("usage.sqlite")).unwrap();
        db.ingest_all(&[(id, samples)]).unwrap();
        host.client.call_checked("usage.ack", json!({"id": id})).unwrap();
        assert_eq!(crate::usage::batch_of(&host.client.call_checked("usage.take", json!({})).unwrap()).0, 0);
        let today = crate::usage::day_of(chrono::Local::now().date_naive());
        let nodes = db.ranking(crate::usage::Dimension::Node, today - 1, today, None, &[], None).unwrap();
        assert!(nodes.iter().any(|r| r.name == "DIRECT" && r.up >= 4), "{nodes:?}");
        host.client.call_checked("usage.stop", json!({})).unwrap();
        drop(db);
        // TUN and mode go through config.patch, which a host-owned core takes.
        api.patch(json!({"mode": "global"})).unwrap();
        assert_eq!(api.get(&["configs"]).unwrap()["mode"].as_str().map(str::to_lowercase).as_deref(), Some("global"));
        // traffic.watch's snapshot answers at once; totals count relayed payload only.
        assert!(api.traffic(false).unwrap().is_some());
        assert!(api.traffic(true).unwrap().is_some());
        let memory = api.memory_stats().unwrap();
        assert!(memory.rss > 0);
        // proxies.dart changeProxy against the running core.
        let picked = host.client.call("proxy.select", json!({"group-name": "Pick", "proxy-name": "REJECT"})).unwrap();
        assert_eq!(picked["changed"], true, "{picked}");
        // GroupType.Smart: listed as a computed group whose pick can be fixed and released.
        for pick in ["REJECT", ""] {
            host.client.call("proxy.select", json!({"group-name": "Best", "proxy-name": pick})).unwrap();
            let best = api.get(&["proxies"]).unwrap()["proxies"]["Best"].clone();
            assert!(crate::proxies::computed(best["type"].as_str().unwrap()), "{best}");
            assert_eq!(best["fixed"].as_str().unwrap_or(""), pick, "{best}");
        }
        host.client.call("connection.reset", Value::Null).unwrap();
        host.client.call("connection.closeAll", Value::Null).unwrap();
        let delay = host.client.call("proxy.testDelay", json!({"proxy-name": "REJECT", "test-url": "http://127.0.0.1:9/", "timeout": 500})).unwrap();
        assert!(delay["value"].is_i64(), "{delay}");
        // The pure calls the worker makes of a running core (helper_call).
        let links = host.client.call("shareLink.encode", json!({"proxies": [
            {"name": "Node A", "type": "trojan", "server": "example.invalid", "port": 443, "password": "fixture"}
        ]})).unwrap();
        let decoded = host.client.call("shareLink.decode", json!({"lines": [links[0].clone()]})).unwrap();
        assert_eq!(decoded[0][0]["name"], "Node A", "{decoded}");
        let issues = host.client.call("proxy.validate", json!({"proxies": [{"name": "bad", "server": "example.invalid", "port": 443}]})).unwrap();
        assert!(crate::proxy_link::issue_at(&issues, 0).is_some(), "{issues}");
        // ruleSet.compile writes the binary set beside the source; dump reads it back.
        let rules = home.join("providers").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(rules.join("t.yaml"), "payload:\n  - example.test\n").unwrap();
        let info = host.client.call("ruleSet.compile", json!({"name": "t.yaml", "url": ""})).unwrap();
        assert_eq!(info["behavior"], "domain", "{info}");
        let dumped = host.client.call("ruleSet.dump", json!({"path": rules.join("t.yaml.mrs")})).unwrap();
        assert!(dumped.as_str().is_some_and(|text| text.contains("example.test")), "{dumped}");
        // probe.services answers per service whatever the network does.
        let checked = host.client.call("probe.services", json!({"proxy-name": "DIRECT", "names": ["google"], "timeout": 1500})).unwrap();
        let answer = crate::service_probe::check_answer("google", &checked).expect("a google item");
        assert!(answer.core_epoch.is_some() && answer.version.is_some(), "{checked}");
        assert!(host.client.call("route.watch", json!({"watch": true})).unwrap()["route-version"].is_u64());
        host.client.call("log.start", Value::Null).unwrap();
        host.client.call("log.stop", Value::Null).unwrap();
        drop(api);
        drop(host.client);
        host.child.kill().unwrap();
        host.child.wait().unwrap();
        let _ = std::fs::remove_dir_all(home);
    }

    /// Step 1 of the Concord MITM: the app's own CA, handed over, decrypts a
    /// listed host; the request is read back, and what carries the host
    /// credential is left alone.
    #[cfg(windows)]
    #[test]
    #[ignore = "real Concord core decrypting an isolated loopback TLS server"]
    fn a_real_core_decrypts_with_the_apps_ca() {
        use std::io::{Read, Write};
        let Some(executable) = executable() else {
            eprintln!("{ENV} is not set");
            return;
        };
        let home = std::env::temp_dir().join(format!("flclash-rs-concord-mitm-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let ca = crate::mitm::ca::Authority::load_or_create(&home).unwrap().info();
        crate::mitm::ca::share_with_core(&home, true).unwrap();

        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["mitm.test".to_string()]).unwrap().self_signed(&key).unwrap();
        let origin_der = cert.der().clone();
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let server = std::sync::Arc::new(
            rustls::ServerConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![origin_der.clone()], rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()))
                .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = server.clone();
                std::thread::spawn(move || {
                    let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(server).unwrap(), stream);
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && tls.read(&mut byte).is_ok_and(|n| n == 1) {
                        head.push(byte[0]);
                    }
                    let _ = tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\norigin");
                    tls.conn.send_close_notify();
                    let _ = tls.flush();
                });
            }
        });

        let settings = crate::mitm::Mitm {
            enable: true,
            hostname: vec![format!("mitm.test:{port}")],
            skip_server_cert_verify: true,
            trusted_fingerprint: Some(ca.fingerprint.clone()),
            capture: true,
            ..Default::default()
        };
        let mut section = crate::mitm::runtime::core_section(&home, &settings, str::to_owned).unwrap();
        section["url-rewrite"] = json!(["^https://mitm\\.test(:\\d+)?/blocked - reject"]);
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (mixed, control) = (free(), free());
        let runtime = home.join("runtime.yaml");
        let config = |section: &Value| {
            serde_json::to_string(&json!({
                "mixed-port": mixed, "mode": "rule", "hosts": {"mitm.test": "127.0.0.1"}, "proxies": [],
                "rules": ["MATCH,DIRECT"], "mitm": section,
            }))
            .unwrap()
        };
        std::fs::write(&runtime, config(&section)).unwrap();
        let mut host = start(&executable, &home, &runtime, &format!("http://127.0.0.1:{control}"), "s", false, Value::Null, json!({}), 2000, true, false).unwrap();

        // The reply, when the certificate served verifies against `root`.
        let get = |root: rustls::pki_types::CertificateDer<'static>, auth: Option<&str>, path: &str| -> std::io::Result<String> {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(root).unwrap();
            let client = rustls::ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
            let mut tcp = std::net::TcpStream::connect(("127.0.0.1", mixed))?;
            tcp.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            let auth = auth.map(|a| format!("Proxy-Authorization: Basic {}\r\n", crate::mitm::base64::encode(a.as_bytes()))).unwrap_or_default();
            write!(tcp, "CONNECT mitm.test:{port} HTTP/1.1\r\nHost: mitm.test:{port}\r\n{auth}\r\n")?;
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && tcp.read(&mut byte)? == 1 {
                head.push(byte[0]);
            }
            assert!(head.starts_with(b"HTTP/1.1 200"), "{}", String::from_utf8_lossy(&head));
            let name = rustls::pki_types::ServerName::try_from("mitm.test").unwrap();
            let mut tls = rustls::StreamOwned::new(rustls::ClientConnection::new(std::sync::Arc::new(client), name).unwrap(), tcp);
            write!(tls, "GET {path} HTTP/1.1\r\nHost: mitm.test:{port}\r\nConnection: close\r\n\r\n")?;
            let mut reply = Vec::new();
            match tls.read_to_end(&mut reply) {
                Err(error) if reply.is_empty() => Err(error),
                _ => Ok(String::from_utf8_lossy(&reply).into_owned()),
            }
        };
        let ca_der = || {
            let text: String = ca.pem.lines().filter(|l| !l.starts_with("-----")).collect();
            rustls::pki_types::CertificateDer::from(crate::mitm::base64::decode(&text))
        };
        let reply = get(ca_der(), None, "/page?q=1").unwrap();
        assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with("origin"), "{reply}");
        let blocked = get(ca_der(), None, "/blocked");
        assert!(!blocked.as_ref().is_ok_and(|r| r.contains("origin")), "{blocked:?}");

        // http_requests.dart: what was captured, and one of it whole.
        let client = host.client.clone();
        let feed = crate::mitm::feed::CoreFeed::new(move |m, p| client.call(m, p));
        let (rows, capturing, _) = feed.list();
        assert!(capturing);
        let row = rows.iter().find(|r| r.url.contains("/page?q=1")).unwrap_or_else(|| panic!("{rows:?}"));
        assert_eq!((row.method.as_str(), row.status), ("GET", 200));
        assert!(row.connection_id.is_some(), "{row:?}");
        let (exchange, _, body) = feed.snapshot(row.id).unwrap();
        assert_eq!(crate::mitm::base64::decode(&body.data), b"origin", "{exchange:?}");
        assert!(rows.iter().any(|r| r.url.contains("/blocked") && r.answer == "reject"), "{rows:?}");
        // HttpField.kind and the rest the filters read come from the core.
        assert_eq!((row.host.as_str(), row.path.as_str(), row.kind.as_str(), row.status_class.as_str(), row.rewritten), ("mitm.test", "/page?q=1", "text", "2xx", false));
        assert!(rows.iter().any(|r| r.url.contains("/blocked") && r.rewritten), "{rows:?}");
        assert_eq!(exchange.reason, "OK");
        assert_eq!(exchange.route.as_ref().map(|r| r.rule.to_ascii_uppercase()).as_deref(), Some("MATCH"), "{exchange:?}");
        let har: Value = serde_json::from_str(&crate::mitm::export::har(&exchange, None, Some(&body), "test")).unwrap();
        assert_eq!(har["log"]["entries"][0]["response"]["content"]["text"], "origin");

        // hostCredential: the origin's own certificate comes through.
        let own = host.client.host_credential().unwrap().to_owned();
        assert!(get(origin_der.clone(), None, "/").is_err());
        assert!(get(origin_der.clone(), Some(&own), "/").unwrap().ends_with("origin"));

        // Options that say nothing of capture leave it on; the switch ends it.
        host.client.set_probe_timeout(3000).unwrap();
        assert!(feed.list().1);
        host.client.set_mitm_capture(false).unwrap();
        assert!(!feed.list().1);

        // A replaced CA is read again by the next apply, and off is off.
        crate::mitm::ca::remove(&home).unwrap();
        let next = crate::mitm::ca::Authority::load_or_create(&home).unwrap().info();
        crate::mitm::ca::share_with_core(&home, true).unwrap();
        let replaced = crate::mitm::Mitm { trusted_fingerprint: None, decrypt_untrusted: true, ..settings.clone() };
        host.client.reload(&config(&crate::mitm::runtime::core_section(&home, &replaced, str::to_owned).unwrap()), json!({})).unwrap();
        assert!(get(ca_der(), None, "/").is_err(), "the old CA still signs");
        assert_ne!(next.fingerprint, ca.fingerprint);
        let off = crate::mitm::Mitm { enable: false, ..settings };
        host.client.reload(&config(&crate::mitm::runtime::core_section(&home, &off, str::to_owned).unwrap()), json!({})).unwrap();
        assert!(get(origin_der, None, "/").unwrap().ends_with("origin"));
        crate::mitm::ca::share_with_core(&home, false).unwrap();
        assert!(!home.join("mitm/ca.key").exists() && home.join("mitm/ca-key.dpapi").exists());
        drop(host.client);
        let _ = host.child.kill();
        let _ = host.child.wait();
        let _ = std::fs::remove_dir_all(home);
    }

    /// v0.9.7: the core reads the modules, applies them and keeps their
    /// remote files; this app only names them (UPSTREAM_SYNC.md, step 2).
    #[cfg(windows)]
    #[test]
    #[ignore = "starts a real Concord core, FLCLASH_RS_CONCORD"]
    fn a_real_core_reads_and_applies_the_modules() {
        use crate::mitm::{modules::{Module, Repository}, reader};
        use std::io::{Read, Write};
        let Some(executable) = executable() else {
            eprintln!("{ENV} is not set");
            return;
        };
        let home = std::env::temp_dir().join(format!("flclash-rs-concord-modules-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        // The remote script and, for any other path, the plain-HTTP origin.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let (status, body) = if head.contains("/tick.js") {
                    ("200 OK", "$notification.post('T', 'S', 'B', {url: 'https://open.test/'}); $done();")
                } else if head.contains("/gone.js") {
                    ("404 Not Found", "")
                } else {
                    ("200 OK", "origin")
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });

        let mut reading = crate::module_reader::Host::new(&home);
        reading.sync(true, None);
        let mut repository = Repository::new(&home).unwrap();
        let empty = std::collections::BTreeMap::new();
        let loon = repository.parse("#!name = L\n[Argument]\nmode = select,\"a\",\"b\",tag=Mode\n[Rule]\nDOMAIN,l.test,REJECT\n[Mitm]\nhostname = l.test", &empty, &empty).unwrap();
        assert_eq!((loon.name.as_deref(), loon.arguments[0].options.len(), loon.rules.as_slice()), (Some("L"), 2, ["DOMAIN,l.test,REJECT".to_string()].as_slice()));
        // mitmHostnameIssues, by the user's own line.
        let hosts = ["api.example.com".to_string(), "bad host".into(), "-*.example.com".into()];
        let issues = reader::of(&home).unwrap().hostname_issues(&hosts).unwrap();
        assert_eq!(issues.keys().collect::<Vec<_>>(), ["bad host"]);
        assert!(!issues["bad host"].is_empty());
        // _MitmLineParts from the core's own views.
        let laid = repository.parse("#!name=P\n[Rule]\nDOMAIN,p.test,REJECT,no-resolve\n[URL Rewrite]\n^http://p\\.test/a http://p.test/b 302\n[Header Rewrite]\nhttp-response ^http://p\\.test header-del X-A\n[MITM]\nhostname = p.test, -q.test", &empty, &empty).unwrap();
        let laid = laid.core.unwrap();
        let shown: Vec<_> = laid.lists.iter().flat_map(|(_, lines)| lines).map(|line| line.parts.clone().unwrap_or_else(|| panic!("{line:?}"))).chain(laid.rule_parts.iter().map(|p| p.clone().unwrap()))
            .map(|p| (p.primary, p.details, p.tag)).collect();
        let row = |primary: &str, details: &[&str], tag: &str| (primary.to_string(), details.iter().map(|d| d.to_string()).collect::<Vec<_>>(), tag.to_string());
        assert_eq!(shown, [
            row("p.test", &[], ""), row("q.test", &[], "排除"),
            row("^http://p\\.test/a", &["→ http://p.test/b"], "302"),
            row("^http://p\\.test", &["header-del X-A"], "响应"),
            row("DOMAIN", &["p.test"], "REJECT"),
        ]);
        let stash = repository.parse("name: S\nhttp:\n  mitm:\n    - s.test\n  url-rewrite:\n    - ^http://s\\.test/x _ reject\n", &empty, &empty).unwrap();
        let lists: Vec<_> = stash.core.as_ref().unwrap().lists.iter().map(|(k, l)| (k.as_str(), l.len())).collect();
        assert_eq!((stash.name.as_deref(), lists), (Some("S"), vec![("hostname", 1), ("url-rewrite", 1)]));
        assert!(repository.create(Module { id: 9, name: "no".into(), ..Default::default() }, "hello", empty.clone(), false, false).is_err());

        let text = format!("#!name=M\n[Rule]\nDOMAIN,blocked.test,REJECT\nDOMAIN,named.test,AI\nFINAL,DIRECT\n[URL Rewrite]\n^http://127\\.0\\.0\\.1:{port}/blocked - reject\n[MITM]\nhostname = 127.0.0.1:{port}\n[Script]\ntick = type=generic,script-path=http://127.0.0.1:{port}/tick.js\ngone = type=generic,script-path=http://127.0.0.1:{port}/gone.js\n");
        let on = repository.create(Module { id: 1, name: "on".into(), ..Default::default() }, &text, empty.clone(), false, false).unwrap();
        assert_eq!((on.name.as_str(), on.scripts, on.enabled, on.resources.len()), ("M", 2, false, 0));
        repository.set_enabled(1, true, true).unwrap();
        repository.create(Module { id: 2, name: "off".into(), ..Default::default() }, "[Rule]\nDOMAIN,off.test,REJECT", empty.clone(), false, false).unwrap();
        repository.set_enabled(2, false, false).unwrap();

        let settings = crate::mitm::Mitm { enable: true, decrypt_untrusted: true, ..Default::default() };
        crate::mitm::ca::Authority::load_or_create(&home).unwrap();
        crate::mitm::ca::share_with_core(&home, true).unwrap();
        let section = crate::mitm::runtime::core_section(&home, &settings, |policy| if policy == "AI" { "DIRECT".into() } else { policy.into() }).unwrap();
        assert_eq!(section["module-policy"], json!({"AI": "DIRECT"}));
        assert_eq!(section["modules"][1], json!({"name": "2", "path": "modules/2.txt", "enabled": false}));
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (mixed, control) = (free(), free());
        let runtime = home.join("runtime.yaml");
        std::fs::write(&runtime, serde_json::to_string(&json!({"mixed-port": mixed, "mode": "rule", "proxies": [], "rules": ["MATCH,DIRECT"], "mitm": section})).unwrap()).unwrap();
        let mut host = start(&executable, &home, &runtime, &format!("http://127.0.0.1:{control}"), "s", false, Value::Null, json!({}), 2000, false, false).unwrap();

        let mut status = Default::default();
        for _ in 0..100 {
            status = reader::statuses(&host.client.call("mitm.moduleStatus", json!({})).unwrap());
            let m: &reader::Status = &status[&1];
            if m.resources.iter().all(|r| !r.fetching && r.state != "尚未下载") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let of = |name: &str| status[&1].resources.iter().find(|r| r.url.contains(name)).unwrap().state.clone();
        assert_eq!((of("tick.js").as_str(), of("gone.js").as_str()), ("已下载", "下载失败：服务器返回 404"), "{status:?}");
        assert!(status.contains_key(&2) && status[&1].refused.is_empty());
        let raw = host.client.call("mitm.moduleStatus", json!({})).unwrap();
        assert!(raw["modules"][1]["problem"].is_null() && raw["modules"][0]["inForce"] == true && raw["modules"][1]["inForce"] == false, "{raw}");

        let get = |path: &str| {
            let mut tcp = std::net::TcpStream::connect(("127.0.0.1", mixed)).unwrap();
            tcp.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            write!(tcp, "GET http://127.0.0.1:{port}{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
            let mut reply = Vec::new();
            let _ = tcp.read_to_end(&mut reply);
            String::from_utf8_lossy(&reply).into_owned()
        };
        assert!(get("/page").ends_with("origin"));
        assert!(!get("/blocked").contains("origin"));
        let rules = host.client.call_checked("rule.list", json!({}));
        if let Ok(rules) = rules {
            let text = rules.to_string();
            assert!(text.contains("blocked.test") && !text.contains("off.test"), "{text}");
        }

        host.client.call("mitm.runScript", json!({"name": "tick"})).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut notice = None;
        while notice.is_none() && std::time::Instant::now() < until {
            if let Ok(event) = host.events.recv_timeout(std::time::Duration::from_millis(200)) {
                if event.kind == "scriptNotification" {
                    notice = Some(event.data);
                }
            }
        }
        let notice = notice.expect("scriptNotification");
        assert_eq!((&notice["title"], &notice["subtitle"], &notice["body"], &notice["url"]), (&json!("T"), &json!("S"), &json!("B"), &json!("https://open.test/")), "{notice}");
        // MitmModulesAction.fetchResources, told of by `resourceUpdate`.
        host.client.call("mitm.fetchModule", json!({"name": "1"})).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut fetched = false;
        while !fetched && std::time::Instant::now() < until {
            fetched = host.events.recv_timeout(std::time::Duration::from_millis(200)).is_ok_and(|event| event.kind == "mitmModule" && event.data == "1");
        }
        assert!(fetched);
        // Files the core keeps are not this app's to clean.
        let managed = || std::fs::read_dir(home.join("mitm/resources/managed")).unwrap().count();
        let kept = managed();
        assert!(kept > 0);
        repository.clean(&Default::default()).unwrap();
        assert_eq!(managed(), kept);
        drop(reading);
        assert!(reader::of(&home).is_none());
        drop(host.client);
        let _ = host.child.kill();
        let _ = host.child.wait();
        let _ = std::fs::remove_dir_all(home);
    }
}
