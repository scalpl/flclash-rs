//! FlClash delay targets, URL-scoped state and bounded background probes.
use crate::api::Api;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::mpsc,
};
pub const DEFAULT_URL: &str = "https://www.gstatic.com/generate_204";
pub const TIMEOUT: u64 = 8000;
pub const CONCURRENCY: usize = 32;
#[derive(Clone, Debug, Hash, Eq, PartialEq)]
pub struct Target {
    pub name: String,
    pub url: String,
}
#[derive(Clone, Default)]
pub struct Context {
    pub default_url: String,
    pub urls: HashMap<String, String>,
}
impl Context {
    pub fn from_config(config: &Value, yaml: Option<&serde_yaml::Value>) -> Self {
        let mut result = Self {
            default_url: config["test-url"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_URL)
                .into(),
            ..Default::default()
        };
        if let Some(y) = yaml {
            if let Some(url) = y["test-url"].as_str().filter(|s| !s.is_empty()) {
                result.default_url = url.into();
            }
            for g in y["proxy-groups"].as_sequence().into_iter().flatten() {
                if let (Some(n), Some(u)) = (
                    g["name"].as_str(),
                    g["url"].as_str().filter(|s| !s.is_empty()),
                ) {
                    result.urls.insert(n.into(), u.into());
                }
            }
        }
        result
    }
    fn group_url<'a>(&'a self, all: &'a Value, name: &str) -> Option<&'a str> {
        all[name]["testUrl"]
            .as_str()
            .or_else(|| all[name]["test-url"].as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| self.urls.get(name).map(String::as_str))
    }
    pub fn resolve(&self, all: &Value, name: &str, group: &str) -> (Target, bool) {
        let mut current = name;
        let fallback = self
            .group_url(all, group)
            .unwrap_or(if self.default_url.is_empty() {
                DEFAULT_URL
            } else {
                &self.default_url
            });
        let mut url = fallback;
        let mut seen = HashSet::new();
        let mut nested = false;
        while seen.insert(current) && seen.len() < 64 {
            if !all[current]["all"].is_array() {
                break;
            }
            nested = true;
            url = self.group_url(all, current).unwrap_or(fallback);
            let Some(next) = all[current]["now"].as_str().filter(|s| !s.is_empty()) else {
                break;
            };
            current = next;
        }
        (
            Target {
                name: current.into(),
                url: url.into(),
            },
            nested,
        )
    }
}
struct Completed {
    generation: u64,
    target: Target,
    result: Option<i64>,
}
pub struct State {
    pub context: Context,
    pub values: HashMap<Target, i64>,
    pub stable: HashMap<Target, i64>,
    http_seen: HashMap<Target, String>,
    queued: VecDeque<(Target, Api, u64)>,
    pending: HashSet<Target>,
    running: HashSet<(u64, Target)>,
    batches: HashMap<String, HashSet<Target>>,
    settling: HashSet<String>,
    generation: u64,
    tx: mpsc::SyncSender<Completed>,
    rx: mpsc::Receiver<Completed>,
}
impl Default for State {
    fn default() -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        Self {
            context: Context::default(),
            values: HashMap::new(),
            stable: HashMap::new(),
            http_seen: HashMap::new(),
            queued: VecDeque::new(),
            pending: HashSet::new(),
            running: HashSet::new(),
            batches: HashMap::new(),
            settling: HashSet::new(),
            generation: 0,
            tx,
            rx,
        }
    }
}
impl State {
    pub fn active(&self) -> bool {
        !self.queued.is_empty() || !self.running.is_empty()
    }
    pub fn testing_group(&self, group: &str) -> bool {
        self.batches.contains_key(group)
    }
    pub fn phase(&self, target: &Target) -> &str {
        if self.running.contains(&(self.generation, target.clone())) {
            "running"
        } else if self.pending.contains(target) {
            "queued"
        } else {
            ""
        }
    }
    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.queued.clear();
        self.pending.clear();
        self.batches.clear();
        self.settling.clear();
        self.values.clear();
        self.stable.clear();
        self.http_seen.clear();
    }
    /// One node's test, as upstream v0.9.6 runs a tap: it does not wait behind
    /// the queued tests, unless that node is already queued or running.
    pub fn start_now(&mut self, key: &str, target: Target, api: Api, timeout: u64) {
        if target.name.is_empty() || self.testing_group(key) {
            return;
        }
        self.batches
            .insert(key.into(), HashSet::from([target.clone()]));
        if self.pending.insert(target.clone()) {
            self.spawn(target, api, timeout);
        }
    }
    pub fn start(
        &mut self,
        group: &str,
        targets: Vec<Target>,
        api: Api,
        settle: bool,
        timeout: u64,
    ) {
        if self.testing_group(group) {
            return;
        }
        let keys: HashSet<_> = targets.into_iter().filter(|t| !t.name.is_empty()).collect();
        if keys.is_empty() {
            return;
        }
        let waiting: HashSet<_> = keys
            .iter()
            .filter(|t| self.pending.contains(*t))
            .cloned()
            .collect();
        let mut batch = waiting;
        for target in keys {
            batch.insert(target.clone());
            if self.pending.insert(target.clone()) {
                self.queued.push_back((target, api.clone(), timeout));
            }
        }
        if settle {
            self.settling.insert(group.into());
        }
        self.batches.insert(group.into(), batch);
        self.dispatch();
    }
    fn dispatch(&mut self) {
        while self.running.len() < CONCURRENCY {
            let Some((target, api, timeout)) = self.queued.pop_front() else {
                break;
            };
            self.spawn(target, api, timeout);
        }
    }
    fn spawn(&mut self, target: Target, api: Api, timeout: u64) {
        let tx = self.tx.clone();
        let generation = self.generation;
        self.running.insert((generation, target.clone()));
        std::thread::spawn(move || {
            let result = api.probe(&target.name, &target.url, timeout).ok().flatten();
            let _ = tx.send(Completed {
                generation,
                target,
                result,
            });
        });
    }
    pub fn tick(&mut self) -> bool {
        let completed: Vec<_> = self.rx.try_iter().collect();
        let mut changed = false;
        for done in completed {
            self.running.remove(&(done.generation, done.target.clone()));
            if done.generation != self.generation {
                continue;
            }
            changed = true;
            self.pending.remove(&done.target);
            if let Some(value) = done.result {
                self.values.insert(done.target.clone(), value);
            }
            for targets in self.batches.values_mut() {
                targets.remove(&done.target);
            }
        }
        let finished_keys: Vec<_> = self
            .batches
            .iter()
            .filter(|(_, v)| v.is_empty())
            .map(|(k, _)| k.clone())
            .collect();
        let mut finished = false;
        for key in finished_keys {
            finished |= self.settling.remove(&key);
        }
        self.batches.retain(|_, v| !v.is_empty());
        if finished {
            self.stable = self.values.clone();
        }
        self.dispatch();
        changed
    }
    pub fn remote(&mut self, data: &Value) -> bool {
        let (Some(name), Some(url), Some(value)) = (
            data["name"].as_str(),
            data["url"].as_str(),
            data["value"].as_i64(),
        ) else {
            return false;
        };
        if !(-2..=u16::MAX as i64).contains(&value) {
            return false;
        }
        let target = Target {
            name: name.into(),
            url: url.into(),
        };
        self.values.insert(target.clone(), value);
        if self.pending.is_empty() {
            self.stable.insert(target, value);
        }
        true
    }
    pub fn import_http(&mut self, all: &Value) {
        for (name, node) in all.as_object().into_iter().flatten() {
            for (url, extra) in node["extra"].as_object().into_iter().flatten() {
                if let Some(last) = extra["history"].as_array().and_then(|h| h.last()) {
                    if let Some(delay) = last["delay"].as_i64() {
                        let key = Target {
                            name: name.clone(),
                            url: url.clone(),
                        };
                        let stamp = last.to_string();
                        if self.http_seen.get(&key) == Some(&stamp) {
                            continue;
                        }
                        self.http_seen.insert(key.clone(), stamp);
                        if !self.pending.contains(&key) {
                            self.values
                                .insert(key.clone(), if delay > 0 { delay } else { -1 });
                            if self.pending.is_empty() {
                                self.stable.insert(key.clone(), self.values[&key]);
                            }
                        }
                    }
                }
            }
        }
    }
    pub fn delay(&self, all: &Value, name: &str, group: &str, stable: bool) -> (Option<i64>, bool) {
        let (target, nested) = self.context.resolve(all, name, group);
        (
            (if stable { &self.stable } else { &self.values })
                .get(&target)
                .copied(),
            nested,
        )
    }
}
pub fn label(delay: Option<i64>) -> String {
    match delay {
        Some(n) if n > 0 => format!("{n} ms"),
        Some(-1) => "超时".into(),
        Some(n) if n < 0 => "失败".into(),
        _ => "未测速".into(),
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn queued_batches_capture_their_own_timeout() {
        let mut state = super::State::default();
        for n in 0..super::CONCURRENCY {
            state.running.insert((
                0,
                super::Target {
                    name: format!("held-{n}"),
                    url: "https://example.invalid/".into(),
                },
            ));
        }
        let api = crate::api::Api::new("http://127.0.0.1:1", "").unwrap();
        state.start(
            "a",
            vec![super::Target {
                name: "a".into(),
                url: "https://example.invalid/".into(),
            }],
            api.clone(),
            true,
            500,
        );
        state.start(
            "b",
            vec![super::Target {
                name: "b".into(),
                url: "https://example.invalid/".into(),
            }],
            api,
            true,
            8000,
        );
        assert_eq!(
            state
                .queued
                .iter()
                .map(|(_, _, timeout)| *timeout)
                .collect::<Vec<_>>(),
            vec![500, 8000]
        );
    }
    use super::*;
    use serde_json::json;
    #[test]
    fn a_tapped_node_does_not_wait_behind_queued_tests() {
        let mut s = State::default();
        let url = "https://example.invalid/";
        for n in 0..CONCURRENCY {
            s.running.insert((
                0,
                Target {
                    name: format!("held-{n}"),
                    url: url.into(),
                },
            ));
        }
        let api = crate::api::Api::new("http://127.0.0.1:1", "").unwrap();
        let queued = Target {
            name: "queued".into(),
            url: url.into(),
        };
        s.start("g", vec![queued.clone()], api.clone(), true, 500);
        assert_eq!(s.phase(&queued), "queued");
        s.start_now("node:queued", queued.clone(), api.clone(), 500);
        assert_eq!(s.phase(&queued), "queued", "an already queued node keeps its place");
        let tapped = Target {
            name: "tapped".into(),
            url: url.into(),
        };
        s.start_now("node:tapped", tapped.clone(), api, 500);
        assert_eq!(s.phase(&tapped), "running");
        assert_eq!(s.queued.len(), 1);
        assert!(s.testing_group("node:tapped"));
    }
    #[test]
    fn health_notifications_coalesce_by_url_without_touching_history_queue() {
        let mut q = Events::default();
        for value in 1..1000 {
            q.offer(&json!({"name":"n","url":"https://a.invalid/","value":value}));
        }
        q.offer(&json!({"name":"n","url":"https://b.invalid/","value":8}));
        let result = q.take();
        assert_eq!(result.len(), 2);
        assert!(result
            .iter()
            .any(|v| v["url"] == "https://a.invalid/" && v["value"] == 999));
        assert_eq!(q.dropped, 0);
        assert!(q.take().is_empty());
    }
    #[test]
    fn urls_follow_nested_selection_and_do_not_mix_probe_results() {
        let all = json!({"g":{"all":["nested"],"testUrl":"https://a.invalid/"},"nested":{"all":["node"],"now":"node","testUrl":"https://b.invalid/"},"node":{"type":"Shadowsocks"}});
        let mut s = State::default();
        let (key, nested) = s.context.resolve(&all, "nested", "g");
        assert!(nested);
        assert_eq!(key.url, "https://b.invalid/");
        s.remote(&json!({"url":"https://a.invalid/","name":"node","value":32}));
        assert_eq!(s.delay(&all, "nested", "g", false).0, None);
        s.remote(&json!({"url":"https://b.invalid/","name":"node","value":-2}));
        assert_eq!(s.delay(&all, "nested", "g", false).0, Some(-2));
        assert_eq!(label(Some(-1)), "超时");
        assert_eq!(label(Some(-2)), "失败");
        assert_eq!(label(None), "未测速");
    }
    #[test]
    fn http_only_imports_url_scoped_history_and_keeps_unrelated_samples_separate() {
        let all = json!({"node":{"history":[{"delay":1}],"extra":{"https://a.invalid/":{"history":[{"delay":25}]},"https://b.invalid/":{"history":[{"delay":0}]}}}});
        let mut s = State::default();
        s.import_http(&all);
        assert_eq!(s.values.len(), 2);
        assert_eq!(
            s.values[&Target {
                name: "node".into(),
                url: "https://a.invalid/".into()
            }],
            25
        );
        assert_eq!(
            s.values[&Target {
                name: "node".into(),
                url: "https://b.invalid/".into()
            }],
            -1
        );
        assert!(!s.values.keys().any(|k| k.url == DEFAULT_URL));
    }
    #[test]
    fn cancelling_old_generation_cannot_overwrite_new_results() {
        let mut s = State::default();
        let key = Target {
            name: "node".into(),
            url: DEFAULT_URL.into(),
        };
        let generation = s.generation;
        s.cancel();
        s.remote(&json!({"name":"node","url":DEFAULT_URL,"value":23}));
        s.tx.send(Completed {
            generation,
            target: key.clone(),
            result: Some(999),
        })
        .unwrap();
        s.tick();
        assert_eq!(s.values[&key], 23);
        assert!(!s.active());
    }
    #[test]
    fn timeout_hiding_and_sorting_freeze_until_the_batch_finishes() {
        let all = json!({"g":{"all":["a","b"],"testUrl":DEFAULT_URL},"a":{"type":"Shadowsocks"},"b":{"type":"Shadowsocks"}});
        let mut s = State::default();
        let a = s.context.resolve(&all, "a", "g").0;
        let b = s.context.resolve(&all, "b", "g").0;
        s.pending.insert(a.clone());
        s.pending.insert(b.clone());
        s.settling.insert("g".into());
        s.batches
            .insert("g".into(), HashSet::from([a.clone(), b.clone()]));
        s.stable.insert(a.clone(), 30);
        s.stable.insert(b.clone(), 40);
        s.tx.send(Completed {
            generation: s.generation,
            target: a.clone(),
            result: Some(-1),
        })
        .unwrap();
        s.tick();
        assert_eq!(s.delay(&all, "a", "g", false).0, Some(-1));
        assert_eq!(s.delay(&all, "a", "g", true).0, Some(30));
        s.tx.send(Completed {
            generation: s.generation,
            target: b,
            result: Some(10),
        })
        .unwrap();
        s.tick();
        assert_eq!(s.delay(&all, "a", "g", true).0, Some(-1));
    }
}
/// Coalesce health samples separately, so a probe burst cannot fill the request/DNS queue.
#[derive(Default)]
pub struct Events {
    samples: HashMap<Target, Value>,
    pub dropped: u64,
}
impl Events {
    pub fn offer(&mut self, data: &Value) {
        let (Some(name), Some(url)) = (data["name"].as_str(), data["url"].as_str()) else {
            return;
        };
        let key = Target {
            name: name.into(),
            url: url.into(),
        };
        if data.to_string().len() > 16 * 1024
            || (self.samples.len() >= 8192 && !self.samples.contains_key(&key))
        {
            self.dropped += 1;
            return;
        }
        self.samples.insert(key, data.clone());
    }
    pub fn take(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.samples).into_values().collect()
    }
}
