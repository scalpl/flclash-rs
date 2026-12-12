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

/// `TextInputLimits.name` / `.url`.
pub const NAME_LIMIT: usize = 64;
pub const URL_LIMIT: usize = 2048;

/// providers.dart `_validateLabel` (`except`: the set being edited).
pub fn label_issue(label: &str, providers: &[RuleProvider], except: &str) -> Option<String> {
    let label = label.trim();
    if label.is_empty() {
        return Some("名称不能为空".into());
    }
    if label.encode_utf16().count() > NAME_LIMIT {
        return Some(format!("名称长度不能超过 {NAME_LIMIT}"));
    }
    if providers.iter().any(|p| p.id != except && p.label == label) {
        return Some("名称当前已存在".into());
    }
    None
}

/// providers.dart `_validateProviderUrl`.
pub fn url_issue(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return Some("URL不能为空".into());
    }
    if url.len() > URL_LIMIT {
        return Some(format!("URL长度不能超过 {URL_LIMIT}"));
    }
    match url::Url::parse(url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => None,
        _ => Some("仅支持远程资源".into()),
    }
}

/// string.dart `fileStem`.
pub fn file_stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// `url.urlFileName.fileStem`: the last non-empty path segment, decoded.
pub fn url_stem(url: &str) -> String {
    let segment = url::Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().and_then(|s| s.filter(|s| !s.is_empty()).last().map(str::to_owned)))
        .unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(&segment).decode_utf8_lossy().into_owned();
    file_stem(&decoded).to_string()
}

/// A label for a new set (`_uniqueLabel`, fallback `ruleProviders`).
pub fn new_label(name: &str, taken: &HashSet<String>) -> String {
    crate::custom_import::unique_label(name, "规则集", |l| taken.contains(l))
}

/// input_entries.dart `parseUrlInput`: whitespace separates urls, a YAML
/// list marker / trailing comma / quotes are dropped, repeats collapse and
/// urls already held are skipped. Issues are (1-based line, url).
pub struct ParsedUrls {
    pub entries: Vec<String>,
    pub skipped_existing: usize,
    pub issues: Vec<(usize, String)>,
}
pub fn parse_urls(text: &str, existing: &HashSet<String>) -> ParsedUrls {
    parse_lines(text, existing, |_| false, |url| url_issue(url).is_none())
}
/// `whole` lines are one entry however many spaces they hold.
pub fn parse_lines(text: &str, existing: &HashSet<String>, whole: fn(&str) -> bool, valid: fn(&str) -> bool) -> ParsedUrls {
    let mut parsed = ParsedUrls { entries: Vec::new(), skipped_existing: 0, issues: Vec::new() };
    let mut seen = HashSet::new();
    for (index, line) in text.lines().enumerate() {
        let mut line = line.trim();
        if let Some(rest) = line.strip_prefix("- ") {
            line = rest.trim();
        }
        if let Some(rest) = line.strip_suffix(',') {
            line = rest.trim();
        }
        let parts = if whole(line) { vec![line] } else { line.split_whitespace().collect() };
        for raw in parts {
            let url = unquote(raw);
            if url.is_empty() {
                continue;
            }
            if !valid(url) {
                parsed.issues.push((index + 1, url.to_string()));
                continue;
            }
            if !seen.insert(url.to_string()) {
                continue;
            }
            if existing.contains(url) {
                parsed.skipped_existing += 1;
                continue;
            }
            parsed.entries.push(url.to_string());
        }
    }
    parsed
}
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && (bytes[0] == b'"' || bytes[0] == b'\'') && bytes[bytes.len() - 1] == bytes[0] {
        return value[1..value.len() - 1].trim();
    }
    value
}

/// `profilesUsing`: the custom profiles whose rules, DNS or sniffer name the
/// set (the only profiles a shared set is injected into).
pub fn users(store: &crate::store::Store, label: &str) -> anyhow::Result<Vec<String>> {
    let mut names = Vec::new();
    for profile in store.profiles()?.into_iter().filter(|p| p.custom) {
        let raw = crate::profile_ops::raw(store, &profile.id)?;
        let Ok(y) = serde_yaml::from_slice::<Value>(&raw) else { continue };
        if crate::config_references::rule_sets(&y).contains(label) {
            names.push(profile.name);
        }
    }
    Ok(names)
}

/// database.dart `ClashProviders.put` on a rename: every custom profile's
/// references follow the new label. Returns the rewritten profile files.
pub fn renamed_references(
    store: &crate::store::Store,
    old: &str,
    new: &str,
) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let names = std::collections::HashMap::from([(old.to_string(), new.to_string())]);
    let mut files = Vec::new();
    for profile in store.profiles()?.into_iter().filter(|p| p.custom) {
        let raw = crate::profile_ops::raw(store, &profile.id)?;
        let Ok(mut y) = serde_yaml::from_slice::<Value>(&raw) else { continue };
        if crate::config_references::rename_rule_sets(&mut y, &names) {
            files.push((profile.id, serde_yaml::to_string(&y)?.into_bytes()));
        }
    }
    Ok(files)
}

/// `_clearCache`.
pub fn clear_cache(provider: &RuleProvider, home: &Path) {
    let _ = std::fs::remove_file(provider.path(home));
    let _ = std::fs::remove_file(provider.compiled_path(home));
}

/// The set's files as they were before a content save, put back when the
/// save is not committed.
pub struct PreviousFiles(Vec<(PathBuf, Option<Vec<u8>>)>);
impl PreviousFiles {
    pub fn restore(self) {
        for (path, bytes) in self.0 {
            match bytes {
                Some(bytes) => {
                    let _ = std::fs::write(&path, bytes);
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

/// clash_providers.dart `_compileContent`: the content is compiled under a
/// staged name and moved into place only when the core accepted it.
/// `compile` runs `ruleSet.compile` for a name in the data home.
pub fn compile_content(
    provider: &RuleProvider,
    home: &Path,
    content: &[u8],
    compile: impl FnOnce(&str) -> anyhow::Result<serde_json::Value>,
) -> anyhow::Result<(RuleProvider, PreviousFiles)> {
    let staged_name = format!("{}.new", provider.file_name());
    let dir = home.join("providers").join("rules");
    std::fs::create_dir_all(&dir)?;
    let staged = dir.join(&staged_name);
    let staged_mrs = dir.join(format!("{staged_name}.mrs"));
    let result = (|| {
        std::fs::write(&staged, content)?;
        let info = compile(&staged_name)?;
        let mut next = provider.clone();
        next.with_info(&info);
        let previous = PreviousFiles(
            [next.path(home), next.compiled_path(home)]
                .into_iter()
                .map(|p| {
                    let bytes = std::fs::read(&p).ok();
                    (p, bytes)
                })
                .collect(),
        );
        if next.is_compiled() {
            std::fs::rename(&staged_mrs, next.compiled_path(home))?;
        } else {
            let _ = std::fs::remove_file(next.compiled_path(home));
        }
        std::fs::rename(&staged, next.path(home))?;
        Ok((next, previous))
    })();
    let _ = std::fs::remove_file(&staged);
    let _ = std::fs::remove_file(&staged_mrs);
    result
}

/// The update time shown beside a set: its cache file's (`_RuleSetUpdateTime`).
pub fn updated(provider: &RuleProvider, home: &Path) -> Option<u64> {
    let modified = std::fs::metadata(provider.path(home)).ok()?.modified().ok()?;
    modified.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Whether two lists define the same sets for the core. An update time
/// alone does not, so a refresh reloads the provider instead of the profile
/// (clash_providers.dart _reloadIfReferenced).
pub fn same_definitions(a: &[RuleProvider], b: &[RuleProvider]) -> bool {
    let key = |p: &RuleProvider| (p.id.clone(), p.label.clone(), p.url.clone(), p.behavior.clone(), p.format.clone());
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| key(x) == key(y))
}

/// The shared sets the active custom profile gets injected, by label: the
/// sets it references and does not define itself (`remoteProviderOf`
/// matches by path; here the profile's own definitions are excluded).
pub fn injected<'a>(raw: &[u8], providers: &'a [RuleProvider]) -> Vec<&'a RuleProvider> {
    let Ok(y) = serde_yaml::from_slice::<Value>(raw) else { return Vec::new() };
    let used = crate::config_references::rule_sets(&y);
    providers
        .iter()
        .filter(|p| used.contains(&p.label) && y["rule-providers"].get(p.label.as_str()).is_none())
        .collect()
}

/// What a dialog opened on: a sync or another edit changes it.
pub fn token(provider: &RuleProvider) -> String {
    format!("{}:{}:{}:{}:{}", provider.file_name(), provider.last_update, provider.label, provider.behavior, provider.format)
}

/// `getLastUpdateTimeDesc(compact: true)`.
pub fn ago(time: u64) -> String {
    let age = crate::subscriptions::unix_now().saturating_sub(time);
    match age {
        0..=59 => "刚刚".into(),
        60..=3599 => format!("{} 分钟前", age / 60),
        3600..=86_399 => format!("{} 小时前", age / 3600),
        86_400..=2_591_999 => format!("{} 天前", age / 86_400),
        2_592_000..=31_535_999 => format!("{} 个月前", age / 2_592_000),
        _ => format!("{} 年前", age / 31_536_000),
    }
}

/// clash_providers.dart _compile, one set at a time off the worker thread.
#[derive(Default)]
pub struct Compiles {
    queue: std::collections::VecDeque<(String, bool)>,
    running: Option<Running>,
}
struct Running {
    id: String,
    file_name: String,
    definition: Mapping,
    receive: std::sync::mpsc::Receiver<anyhow::Result<serde_json::Value>>,
    thread: std::thread::JoinHandle<()>,
}
pub struct Compiled {
    pub id: String,
    /// The set's file name when the job started; a url edited meanwhile
    /// makes the result stale.
    pub file_name: String,
    /// The injected definition when the job started: a first download or
    /// first mrs changes it, which only a profile reload picks up.
    pub definition: Mapping,
    pub result: anyhow::Result<serde_json::Value>,
}
impl Compiles {
    /// `download`: fetch the url afresh; otherwise compile the local file.
    pub fn enqueue(&mut self, id: &str, download: bool) {
        if self.running.as_ref().is_some_and(|r| r.id == id) || self.queue.iter().any(|(q, _)| q == id) {
            return;
        }
        self.queue.push_back((id.into(), download));
    }
    pub fn active(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }
    /// Sets waiting for or in a compile, shown as updating.
    pub fn ids(&self) -> Vec<String> {
        self.running.iter().map(|r| r.id.clone()).chain(self.queue.iter().map(|(id, _)| id.clone())).collect()
    }
    /// Starts the next job and returns a finished one, if any.
    pub fn tick(
        &mut self,
        providers: &[RuleProvider],
        home: &Path,
        native: Option<crate::event_core::Client>,
    ) -> Option<Compiled> {
        if let Some(running) = &self.running {
            let result = match running.receive.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(_) => Err(anyhow::anyhow!("规则集合更新异常结束")),
            };
            let running = self.running.take()?;
            let _ = running.thread.join();
            return Some(Compiled { id: running.id, file_name: running.file_name, definition: running.definition, result });
        }
        let (id, download) = self.queue.pop_front()?;
        let Some(provider) = providers.iter().find(|p| p.id == id).cloned() else {
            return None;
        };
        let home = home.to_path_buf();
        let file_name = provider.file_name();
        let definition = provider.definition(&home);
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
        self.running = Some(Running { id, file_name, definition, receive, thread });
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

    #[test]
    fn page_inputs_follow_upstream_validation_and_url_parsing() {
        let sets = vec![provider("ads", "", "domain", "text")];
        assert_eq!(label_issue(" ", &sets, "").as_deref(), Some("名称不能为空"));
        assert_eq!(label_issue("ads", &sets, "").as_deref(), Some("名称当前已存在"));
        assert_eq!(label_issue("ads", &sets, "1"), None, "the set being edited keeps its name");
        assert!(label_issue(&"x".repeat(65), &sets, "").is_some());
        assert_eq!(url_issue("ftp://a.invalid/x").as_deref(), Some("仅支持远程资源"));
        assert_eq!(url_issue("").as_deref(), Some("URL不能为空"));
        assert_eq!(url_issue("https://a.invalid/x.yaml"), None);
        assert_eq!(url_stem("https://a.invalid/rules/cn%20list.yaml?x=1"), "cn list");
        assert_eq!(url_stem("https://a.invalid/"), "");
        assert_eq!(file_stem(".hidden"), ".hidden");
        let taken: HashSet<String> = ["ads".to_string()].into();
        assert_eq!(new_label("ads", &taken), "ads(1)");
        assert_eq!(new_label("", &taken), "规则集");
        let existing: HashSet<String> = ["https://a.invalid/held".to_string()].into();
        let parsed = parse_urls(
            "- https://a.invalid/one,\n'https://a.invalid/two' https://a.invalid/one\nhttps://a.invalid/held\nnot-a-url",
            &existing,
        );
        assert_eq!(parsed.entries, ["https://a.invalid/one", "https://a.invalid/two"]);
        assert_eq!(parsed.skipped_existing, 1);
        assert_eq!(parsed.issues, [(4, "not-a-url".to_string())]);
        assert_eq!(ago(crate::subscriptions::unix_now() - 3 * 86_400), "3 天前");
    }

    #[test]
    fn content_saves_move_staged_files_into_place_and_restore_on_failure() {
        let home = std::env::temp_dir().join(format!("flclash-rule-set-content-{}", fresh_id()));
        let set = provider("ads", "", "classical", "yaml");
        std::fs::create_dir_all(set.path(&home).parent().unwrap()).unwrap();
        std::fs::write(set.path(&home), "old").unwrap();
        // The core writes the staged mrs beside the staged source.
        let (next, previous) = compile_content(&set, &home, b"new", |name| {
            assert!(name.ends_with(".new"));
            std::fs::write(home.join("providers/rules").join(format!("{name}.mrs")), "mrs").unwrap();
            Ok(serde_json::json!({"behavior": "domain", "format": "text"}))
        })
        .unwrap();
        assert_eq!(next.behavior, "domain");
        assert_eq!(std::fs::read_to_string(next.path(&home)).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(next.compiled_path(&home)).unwrap(), "mrs");
        previous.restore();
        assert_eq!(std::fs::read_to_string(set.path(&home)).unwrap(), "old");
        assert!(!set.compiled_path(&home).exists());
        // A refused compile leaves the files as they were, with nothing staged.
        assert!(compile_content(&set, &home, b"bad", |_| anyhow::bail!("invalid")).is_err());
        assert_eq!(std::fs::read_to_string(set.path(&home)).unwrap(), "old");
        let names: Vec<_> = std::fs::read_dir(home.join("providers/rules")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "{names:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn users_and_renames_cover_every_custom_profile() {
        let (fixture, _) = migration_fixture();
        let store = &fixture.0;
        let mut names = users(store, "ads").unwrap();
        names.sort();
        assert_eq!(names, ["custom-2", "custom-3"]);
        assert_eq!(users(store, "dup").unwrap(), ["custom-2"]);
        let files = renamed_references(store, "ads", "blocked").unwrap();
        assert_eq!(files.len(), 2);
        let two: Value = serde_yaml::from_slice(&files.iter().find(|(id, _)| id == "2").unwrap().1).unwrap();
        assert_eq!(two["rules"][0], "RULE-SET,blocked,REJECT");
        assert!(renamed_references(store, "absent", "x").unwrap().is_empty());
    }

    #[test]
    fn definitions_ignore_update_times_and_injection_skips_own_sets() {
        let mut a = provider("ads", "", "domain", "text");
        let mut b = a.clone();
        b.last_update = 9;
        assert!(same_definitions(&[a.clone()], &[b.clone()]));
        b.behavior = "ipcidr".into();
        assert!(!same_definitions(&[a.clone()], &[b]));
        assert!(!same_definitions(&[a.clone()], &[]));
        a.id = "2".into();
        let sets = vec![provider("web", "", "domain", "text"), provider("own", "", "domain", "text"), provider("unused", "", "domain", "text")];
        let raw = b"rules: ['RULE-SET,web,REJECT', 'RULE-SET,own,DIRECT']\nrule-providers: {own: {type: inline, behavior: domain, payload: []}}\n";
        let labels: Vec<_> = injected(raw, &sets).iter().map(|p| p.label.as_str()).collect();
        assert_eq!(labels, ["web"]);
        assert!(injected(b"not: [yaml", &sets).is_empty());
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
