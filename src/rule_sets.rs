//! App-level rule sets, ported from FlClash be847366 `models/common.dart`
//! (`ClashProvider`, `ClashProviderExt`), `providers/actions/setup.dart:
//! _resolveInjectedProviders` (rule part) and `core/rule_set.go` paths. A set
//! is stored once in the app's resources and injected only into the custom
//! profiles that reference it, as upstream.
//!
//! Adaptations: the cache file name hashes `id@url` with SHA-256 (upstream
//! MD5; both only need a stable, core-acceptable name). A remote set whose
//! file has not been downloaded yet is injected as an `http` provider writing
//! to the same cache path, so a migrated or imported set works before the
//! first background compile finishes.
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const BEHAVIORS: &[&str] = &["domain", "ipcidr", "classical"];
pub const FORMATS: &[&str] = &["yaml", "text", "mrs"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleProvider {
    pub id: String,
    pub label: String,
    /// Empty for a local set, whose content is the cache file itself.
    pub url: String,
    pub behavior: String,
    pub format: String,
    /// Unix seconds of the last successful download or compile.
    pub last_update: u64,
}
impl Default for RuleProvider {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            url: String::new(),
            behavior: "classical".into(),
            format: "yaml".into(),
            last_update: 0,
        }
    }
}

impl RuleProvider {
    /// `fileName`: keyed by url so an edited url downloads afresh.
    pub fn file_name(&self) -> String {
        let digest = ring::digest::digest(&ring::digest::SHA256, format!("{}@{}", self.id, self.url).as_bytes());
        digest.as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn is_remote(&self) -> bool {
        !self.url.is_empty()
    }
    /// An mrs set is a zstd stream no text editor can round-trip.
    pub fn is_text_content(&self) -> bool {
        self.format != "mrs"
    }
    pub fn is_compiled(&self) -> bool {
        self.is_text_content() && self.behavior != "classical"
    }
    /// core/rule_set.go ruleSetCachePath under the core's home.
    pub fn path(&self, home: &Path) -> PathBuf {
        home.join("providers").join("rules").join(self.file_name())
    }
    pub fn compiled_path(&self, home: &Path) -> PathBuf {
        let mut path = self.path(home).into_os_string();
        path.push(".mrs");
        path.into()
    }
    /// `corePath`, falling back to the source until the compiled file exists.
    pub fn core_path(&self, home: &Path) -> PathBuf {
        if self.is_compiled() && self.compiled_path(home).is_file() {
            self.compiled_path(home)
        } else {
            self.path(home)
        }
    }
    /// `definition(path)`, with the not-yet-downloaded remote adaptation.
    pub fn definition(&self, home: &Path) -> Mapping {
        let core_path = self.core_path(home);
        let mut map = Mapping::new();
        if self.is_remote() && !core_path.is_file() {
            map.insert("type".into(), "http".into());
            map.insert("url".into(), self.url.clone().into());
            map.insert("path".into(), slash(&self.path(home)).into());
            map.insert("behavior".into(), self.behavior.clone().into());
            if self.format != "mrs" {
                map.insert("format".into(), self.format.clone().into());
            }
            return map;
        }
        map.insert("type".into(), "file".into());
        map.insert("path".into(), slash(&core_path).into());
        map.insert("behavior".into(), self.behavior.clone().into());
        let compiled = core_path != self.path(home);
        map.insert(
            "format".into(),
            if compiled { "mrs".into() } else { self.format.clone().into() },
        );
        map
    }
    /// `withInfo`: what the core's compile detected.
    pub fn with_info(&mut self, info: &serde_json::Value) {
        if let Some(b) = info["behavior"].as_str().filter(|b| BEHAVIORS.contains(b)) {
            self.behavior = b.into();
        }
        if let Some(f) = info["format"].as_str().filter(|f| FORMATS.contains(f)) {
            self.format = f.into();
        }
    }
}
fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// `_resolveInjectedProviders` (rules): only sets the profile references are
/// added, and a definition the profile itself carries is left as it is.
pub fn inject(y: &mut Value, providers: &[RuleProvider], home: &Path) {
    let used = crate::config_references::rule_sets(y);
    if used.is_empty() {
        return;
    }
    for provider in providers.iter().filter(|p| used.contains(&p.label)) {
        if !y["rule-providers"].is_mapping() {
            y["rule-providers"] = Mapping::new().into();
        }
        let map = y["rule-providers"].as_mapping_mut().unwrap();
        if !map.contains_key(provider.label.as_str()) {
            map.insert(provider.label.clone().into(), Value::Mapping(provider.definition(home)));
        }
    }
}

/// uniqueLabelFor over the shared sets.
pub fn free_label(name: &str, providers: &[RuleProvider]) -> String {
    let taken: HashSet<&str> = providers.iter().map(|p| p.label.as_str()).collect();
    crate::custom_import::unique_label(name, name, |l| taken.contains(l))
}

/// Moves every custom profile's own `rule-providers` into the shared sets,
/// once (user-approved migration toward upstream's app-level sets). A remote
/// set already shared under the same URL is reused; another name the shared
/// sets hold takes a free label, and the profile's references follow. Each
/// changed profile file is backed up first; the shared sets are saved before
/// the profile files, so an interruption leaves the old definitions working.
/// Returns how many sets were added and profiles changed.
pub fn migrate(store: &crate::store::Store, settings: &mut crate::store::Settings) -> anyhow::Result<(usize, usize)> {
    use anyhow::Context;
    if settings.config_resources.rule_sets_migrated {
        return Ok((0, 0));
    }
    let home = store.dir.clone();
    let mut providers = settings.config_resources.rule_providers.clone();
    let mut rewritten: Vec<(String, Vec<u8>, Vec<u8>)> = Vec::new();
    let added_before = providers.len();
    for profile in store.profiles()?.into_iter().filter(|p| p.custom) {
        let raw = crate::profile_ops::raw(store, &profile.id)?;
        let mut y: Value = serde_yaml::from_slice(&raw).context("自定义配置不是 YAML")?;
        let Some(section) = y.get("rule-providers").and_then(Value::as_mapping).cloned() else {
            continue;
        };
        let mut names = std::collections::HashMap::new();
        for (key, def) in &section {
            let Some(key) = key.as_str() else { continue };
            let kind = def["type"].as_str().unwrap_or("");
            let url = if kind == "http" { def["url"].as_str().unwrap_or("").trim().to_string() } else { String::new() };
            if let Some(same) = providers.iter().find(|p| !url.is_empty() && p.url == url) {
                names.insert(key.to_string(), same.label.clone());
                continue;
            }
            let mut provider = RuleProvider {
                id: fresh_id(),
                label: free_label(key, &providers),
                url: url.clone(),
                behavior: def["behavior"].as_str().filter(|b| BEHAVIORS.contains(b)).unwrap_or("classical").into(),
                format: def["format"].as_str().filter(|f| FORMATS.contains(f)).unwrap_or("yaml").into(),
                last_update: 0,
            };
            if url.is_empty() {
                // Inline payloads keep their rules; a file set keeps the file
                // it named when readable, otherwise it starts empty.
                let content = match (kind, &def["payload"]) {
                    ("inline", Value::Sequence(items)) => {
                        provider.format = "yaml".into();
                        let mut m = Mapping::new();
                        m.insert("payload".into(), Value::Sequence(items.clone()));
                        serde_yaml::to_string(&m)?.into_bytes()
                    }
                    ("file", _) => def["path"]
                        .as_str()
                        .map(|p| if Path::new(p).is_absolute() { PathBuf::from(p) } else { home.join(p) })
                        .and_then(|p| std::fs::read(p).ok())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                if content.is_empty() {
                    // An empty YAML set still names its payload for the core.
                    provider.format = "yaml".into();
                }
                let content = if content.is_empty() { b"payload: []\n".to_vec() } else { content };
                let path = provider.path(&home);
                std::fs::create_dir_all(path.parent().unwrap())?;
                std::fs::write(&path, &content)?;
                provider.last_update = crate::subscriptions::unix_now();
            }
            names.insert(key.to_string(), provider.label.clone());
            providers.push(provider);
        }
        y.as_mapping_mut().unwrap().shift_remove("rule-providers");
        let changed: std::collections::HashMap<String, String> =
            names.into_iter().filter(|(k, v)| k != v).collect();
        crate::config_references::rename_rule_sets(&mut y, &changed);
        rewritten.push((profile.id.clone(), raw, serde_yaml::to_string(&y)?.into_bytes()));
    }
    if !rewritten.is_empty() {
        let backup = home.join(format!("backups/rule-set-migration-{}", crate::subscriptions::unix_now()));
        std::fs::create_dir_all(&backup)?;
        for (id, raw, _) in &rewritten {
            std::fs::write(backup.join(format!("{id}.yaml")), raw)?;
        }
    }
    settings.config_resources.rule_providers = providers;
    settings.config_resources.rule_sets_migrated = true;
    store.save_settings(settings)?;
    for (id, _, next) in &rewritten {
        store.write(&format!("profiles/{id}.yaml"), next)?;
    }
    Ok((settings.config_resources.rule_providers.len() - added_before, rewritten.len()))
}

/// clash_providers.dart _compile, one set at a time off the worker thread.
#[derive(Default)]
pub struct Compiles {
    queue: std::collections::VecDeque<(String, bool)>,
    running: Option<(String, std::sync::mpsc::Receiver<anyhow::Result<serde_json::Value>>, std::thread::JoinHandle<()>)>,
}
pub struct Compiled {
    pub id: String,
    pub result: anyhow::Result<serde_json::Value>,
}
impl Compiles {
    /// `download`: fetch the url afresh; otherwise compile the local file.
    pub fn enqueue(&mut self, id: &str, download: bool) {
        if self.running.as_ref().is_some_and(|(r, _, _)| r == id) || self.queue.iter().any(|(q, _)| q == id) {
            return;
        }
        self.queue.push_back((id.into(), download));
    }
    pub fn active(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }
    /// Starts the next job and returns a finished one, if any.
    pub fn tick(
        &mut self,
        providers: &[RuleProvider],
        home: &Path,
        native: Option<crate::event_core::Client>,
    ) -> Option<Compiled> {
        if let Some((id, receive, _)) = &self.running {
            let result = match receive.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(_) => Err(anyhow::anyhow!("规则集合更新异常结束")),
            };
            let id = id.clone();
            if let Some((_, _, thread)) = self.running.take() {
                let _ = thread.join();
            }
            return Some(Compiled { id, result });
        }
        let (id, download) = self.queue.pop_front()?;
        let Some(provider) = providers.iter().find(|p| p.id == id).cloned() else {
            return None;
        };
        let home = home.to_path_buf();
        let (send, receive) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("rule-set-compile".into())
            .spawn(move || {
                let result = (|| -> anyhow::Result<serde_json::Value> {
                    // Made here, or a core running elevated would own it.
                    std::fs::create_dir_all(provider.path(&home).parent().unwrap())?;
                    let name = provider.file_name();
                    let url = if download && provider.is_remote() { provider.url.clone() } else { String::new() };
                    let reply = match native {
                        Some(client) => client.call_checked("ruleSet.compile", serde_json::json!({"name": name, "url": url})),
                        None => {
                            let core = crate::event_core::bundled().ok_or_else(|| anyhow::anyhow!("缺少原版事件内核"))?;
                            crate::event_core::compile_rule_set(&core, &home, &name, &url)
                        }
                    };
                    reply.map_err(|e| anyhow::anyhow!("规则集合更新失败：{}", e.message))
                })();
                let _ = send.send(result);
            })
            .ok()?;
        self.running = Some((id, receive, thread));
        None
    }
}

pub fn fresh_id() -> String {
    crate::configuration::fresh_id()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn provider(label: &str, url: &str, behavior: &str, format: &str) -> RuleProvider {
        RuleProvider { id: "1".into(), label: label.into(), url: url.into(), behavior: behavior.into(), format: format.into(), last_update: 0 }
    }
    #[test]
    fn paths_and_definitions_follow_clash_provider_ext() {
        let home = std::env::temp_dir().join(format!("flclash-rule-sets-{}", fresh_id()));
        let domain = provider("ads", "", "domain", "text");
        assert!(domain.is_compiled());
        assert!(domain.file_name().chars().all(|c| c.is_ascii_hexdigit()) && domain.file_name().len() == 32);
        // Until compiled, the source file is read in its own format.
        assert_eq!(domain.definition(&home)["format"], "text");
        std::fs::create_dir_all(domain.path(&home).parent().unwrap()).unwrap();
        std::fs::write(domain.compiled_path(&home), b"x").unwrap();
        let d = domain.definition(&home);
        assert_eq!(d["type"], "file");
        assert_eq!(d["format"], "mrs");
        assert!(d["path"].as_str().unwrap().ends_with(".mrs"));
        let classical = provider("c", "", "classical", "yaml");
        assert!(!classical.is_compiled());
        assert_eq!(classical.definition(&home)["format"], "yaml");
        // A remote set that has not been downloaded yet is fetched by the core.
        let remote = provider("r", "https://example.invalid/r.yaml", "domain", "yaml");
        let r = remote.definition(&home);
        assert_eq!(r["type"], "http");
        assert!(r["path"].as_str().unwrap().ends_with(&remote.file_name()));
        assert_ne!(remote.file_name(), provider("r", "https://example.invalid/other", "domain", "yaml").file_name());
        std::fs::create_dir_all(remote.compiled_path(&home).parent().unwrap()).unwrap();
        std::fs::write(remote.compiled_path(&home), b"x").unwrap();
        assert_eq!(remote.definition(&home)["type"], "file");
        let _ = std::fs::remove_dir_all(&home);
    }
    #[test]
    fn injection_adds_only_referenced_sets_and_keeps_profile_definitions() {
        let home = PathBuf::from("/data");
        let sets = vec![
            provider("ads", "", "domain", "text"),
            provider("cn", "", "ipcidr", "text"),
            provider("unused", "", "domain", "text"),
            provider("own", "", "domain", "text"),
        ];
        let mut y: Value = serde_yaml::from_str("rules: ['RULE-SET,ads,REJECT', 'AND,((RULE-SET,cn),(NETWORK,UDP)),DIRECT', 'RULE-SET,own,DIRECT']\nrule-providers: {own: {type: inline, behavior: domain, payload: [a.invalid]}}\n").unwrap();
        inject(&mut y, &sets, &home);
        let keys: Vec<_> = y["rule-providers"].as_mapping().unwrap().keys().map(|k| k.as_str().unwrap().to_string()).collect();
        assert_eq!(keys, ["own", "ads", "cn"]);
        assert_eq!(y["rule-providers"]["own"]["type"], "inline");
        let mut none: Value = serde_yaml::from_str("rules: ['MATCH,DIRECT']").unwrap();
        inject(&mut none, &sets, &home);
        assert!(none.get("rule-providers").is_none());
        let mut info = provider("x", "", "classical", "yaml");
        info.with_info(&serde_json::json!({"behavior": "domain", "format": "text"}));
        assert_eq!((info.behavior.as_str(), info.format.as_str()), ("domain", "text"));
        assert_eq!(free_label("ads", &sets), "ads(1)");
    }

    fn migration_fixture() -> (crate::profile_ops::tests::Fixture, crate::store::Settings) {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let custom = |id: &str| crate::store::Profile {
            id: id.into(),
            name: format!("custom-{id}"),
            custom: true,
            auto_update: false,
            ..Default::default()
        };
        fixture
            .0
            .commit_profile(
                &custom("2"),
                b"proxies: []\nproxy-groups: [{name: G, type: select, proxies: [DIRECT]}]\nrules: ['RULE-SET,ads,REJECT', 'RULE-SET,web,G', 'AND,((RULE-SET,dup),(NETWORK,UDP)),DIRECT', 'MATCH,G']\nrule-providers:\n  ads: {type: inline, behavior: domain, payload: [a.invalid]}\n  web: {type: http, behavior: domain, url: 'https://example.invalid/web.yaml', path: ./ruleset/web.yaml}\n  dup: {type: http, behavior: domain, url: 'https://example.invalid/web.yaml'}\ndns: {nameserver-policy: {'rule-set:dup': '1.1.1.1'}}\n",
                None,
            )
            .unwrap();
        fixture
            .0
            .commit_profile(
                &custom("3"),
                b"proxies: []\nproxy-groups: [{name: H, type: select, proxies: [DIRECT]}]\nrules: ['RULE-SET,ads,REJECT', 'MATCH,H']\nrule-providers:\n  ads: {type: inline, behavior: domain, payload: [b.invalid]}\n",
                None,
            )
            .unwrap();
        let settings = crate::store::Settings { secret: "migration".into(), ..Default::default() };
        fixture.0.save_settings(&settings).unwrap();
        (fixture, settings)
    }

    #[test]
    fn migration_moves_profile_sets_once_with_backups_and_renames() {
        let (fixture, mut settings) = migration_fixture();
        let store = &fixture.0;
        let before = crate::profile_ops::raw(store, "3").unwrap();
        assert_eq!(migrate(store, &mut settings).unwrap(), (3, 2));
        let labels: Vec<_> = settings.config_resources.rule_providers.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(labels, ["ads", "web", "ads(1)"]);
        let two: Value = serde_yaml::from_slice(&crate::profile_ops::raw(store, "2").unwrap()).unwrap();
        assert!(two.get("rule-providers").is_none());
        // The second name for the same url follows its first holder.
        assert_eq!(two["rules"][2], "AND,((RULE-SET,web),(NETWORK,UDP)),DIRECT");
        assert_eq!(two["dns"]["nameserver-policy"]["rule-set:web"], "1.1.1.1");
        let three: Value = serde_yaml::from_slice(&crate::profile_ops::raw(store, "3").unwrap()).unwrap();
        assert_eq!(three["rules"][0], "RULE-SET,ads(1),REJECT");
        let ads = &settings.config_resources.rule_providers[2];
        assert!(std::fs::read_to_string(ads.path(&store.dir)).unwrap().contains("b.invalid"));
        let web = &settings.config_resources.rule_providers[1];
        assert_eq!((web.url.as_str(), web.behavior.as_str()), ("https://example.invalid/web.yaml", "domain"));
        let backups: Vec<_> = std::fs::read_dir(store.dir.join("backups")).unwrap().collect();
        assert_eq!(backups.len(), 1);
        let backup = backups[0].as_ref().unwrap().path();
        assert_eq!(std::fs::read(backup.join("3.yaml")).unwrap(), before);
        // Saved, and a second run changes nothing.
        let saved = store.settings().unwrap();
        assert!(saved.config_resources.rule_sets_migrated);
        assert_eq!(saved.config_resources.rule_providers.len(), 3);
        let mut again = saved;
        assert_eq!(migrate(store, &mut again).unwrap(), (0, 0));
    }

    #[test]
    #[ignore = "bundled real mihomo validation of an injected runtime"]
    fn migrated_profiles_validate_with_the_shared_sets_injected() {
        let (fixture, mut settings) = migration_fixture();
        let store = &fixture.0;
        migrate(store, &mut settings).unwrap();
        let profiles = store.profiles().unwrap();
        for id in ["2", "3"] {
            let profile = profiles.iter().find(|p| p.id == id).unwrap();
            let raw = crate::profile_ops::raw(store, id).unwrap();
            let runtime = store.runtime_with_profiles(&settings, &raw, profile, &profiles).unwrap();
            let y: Value = serde_yaml::from_slice(&runtime).unwrap();
            assert!(y["rule-providers"].as_mapping().is_some_and(|m| !m.is_empty()), "{id}");
            if id == "2" {
                // Not downloaded yet: the core fetches it into the same cache path.
                assert_eq!(y["rule-providers"]["web"]["type"], "http");
                assert!(y["rule-providers"].get("dup").is_none());
            }
            crate::profile_ops::validate_runtime(store, &runtime).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        }
    }

    #[test]
    #[ignore = "bundled FlClash event core ruleSet.compile"]
    fn compile_queue_detects_and_compiles_a_local_set_in_the_data_home() {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let home = fixture.0.dir.clone();
        let mut set = RuleProvider { id: fresh_id(), label: "ads".into(), ..Default::default() };
        std::fs::create_dir_all(set.path(&home).parent().unwrap()).unwrap();
        std::fs::write(set.path(&home), "payload:\n  - '+.ads.invalid'\n  - 'tracker.invalid'\n").unwrap();
        let mut jobs = Compiles::default();
        jobs.enqueue(&set.id, false);
        jobs.enqueue(&set.id, false);
        let providers = vec![set.clone()];
        let started = std::time::Instant::now();
        let done = loop {
            if let Some(done) = jobs.tick(&providers, &home, None) {
                break done;
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(20), "compile timed out");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(!jobs.active(), "a repeated enqueue runs once");
        let info = done.result.unwrap();
        set.with_info(&info);
        assert_eq!(set.behavior, "domain", "{info}");
        assert_eq!(set.format, "yaml", "{info}");
        assert!(set.compiled_path(&home).is_file(), "the core writes the .mrs beside the source");
        assert_eq!(set.definition(&home)["format"], "mrs");
    }
}
