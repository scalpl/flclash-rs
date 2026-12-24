//! Serialized local module repository. Port of models/common.dart:MitmModule,
//! database/mitm_modules.dart and providers/actions/mitm_modules.dart.
//! This layer stores/compiles modules; it never installs certificates or runs JS.
use super::module::{self, Content};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub const MAX_RESOURCE_SIZE: usize = 16 << 20;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routing {
    pub rules: Vec<String>,
    /// Each exit with the modules whose rules go to it.
    pub exits: Vec<(String, Vec<String>)>,
    pub providers: Vec<(String, serde_yaml::Value)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Module {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub url: Option<String>,
    pub enabled: bool,
    pub order: Option<i64>,
    pub arguments: BTreeMap<String, String>,
    pub resources: BTreeMap<String, String>,
    pub system: Option<String>,
    pub scripts: usize,
    pub last_update_time: String,
    /// v0.9.4 2d31f10: whether the content asks about network changes,
    /// skipped verification or limited clients.
    pub asks_consent: bool,
    /// Null until asked, false once declined or turned off, true once agreed.
    pub accepted: Option<bool>,
    /// Rows from before the consent record are settled once from their files.
    pub consent_settled: bool,
}
impl Default for Module {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            description: String::new(),
            url: None,
            enabled: true,
            order: None,
            arguments: BTreeMap::new(),
            resources: BTreeMap::new(),
            system: None,
            scripts: 0,
            last_update_time: String::new(),
            asks_consent: false,
            accepted: None,
            consent_settled: true,
        }
    }
}
impl Module {
    /// asksBeforeTurningOn.
    pub fn asks_before_turning_on(&self) -> bool {
        self.scripts > 0 || self.asks_consent
    }
    /// awaitsConsent: off, never answered, and asks about something.
    pub fn awaits_consent(&self) -> bool {
        !self.enabled && self.accepted.is_none() && self.asks_before_turning_on()
    }
    /// _withContent: an update that brings what turning it on asks about
    /// turns off a module never agreed to; one agreed to keeps its updates.
    fn take_content(&mut self, content: &Content) {
        self.scripts = content.declared_script_lines.len();
        self.asks_consent = content.asks_consent();
        if self.enabled && self.accepted != Some(true) && self.asks_before_turning_on() {
            self.enabled = false;
            self.accepted = None;
        }
    }
    pub fn filename(&self) -> String {
        format!("{}.txt", self.id)
    }
    pub fn attachments(&self) -> BTreeMap<String, String> {
        if self.url.is_some() {
            BTreeMap::new()
        } else {
            attachments_of(&self.resources)
        }
    }
    /// enabledMitmModules: only what was agreed to, or asks about nothing,
    /// takes effect.
    fn agreed(&self, content: &Content) -> bool {
        match content.core {
            Some(_) => self.accepted == Some(true) || (!content.asks_consent() && content.declared_script_lines.is_empty()),
            None => self.consent_settled || !content.asks_consent(),
        }
    }
}
/// mitmAttachments: the user's own files among a module's resources.
pub fn attachments_of(resources: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    resources
        .iter()
        .filter(|(key, _)| !resource_url(key) && !key.starts_with(module::INLINE_RESOURCE))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
#[derive(Debug, PartialEq, Eq)]
pub enum EnableResult {
    Saved,
    /// Turning it on asks first (scripts, network changes, skipped
    /// verification, limited clients or an unreadable file).
    RequiresConsent,
}
pub struct Repository {
    directory: PathBuf,
    reader: Option<std::sync::Arc<super::reader::Reader>>,
}
impl Repository {
    pub fn new(data: &Path) -> Result<Self> {
        fs::create_dir_all(data)?;
        let base = data.canonicalize()?;
        let directory = base.join("mitm");
        fs::create_dir_all(&directory)?;
        let directory = directory.canonicalize()?;
        if directory.parent() != Some(base.as_path()) {
            bail!("MITM 目录越界");
        }
        for name in ["modules", "resources"] {
            let child = directory.join(name);
            fs::create_dir_all(&child)?;
            if child.canonicalize()?.parent() != Some(directory.as_path()) {
                bail!("MITM 子目录越界");
            }
        }
        Ok(Self { reader: super::reader::of(&base), directory })
    }
    /// The module as the core in use reads it.
    pub fn parse(&self, text: &str, arguments: &BTreeMap<String, String>, resources: &BTreeMap<String, String>) -> Result<Content> {
        match &self.reader {
            Some(reader) => reader.read(text, arguments, resources),
            None => Ok(module::parse(text, arguments, resources)),
        }
    }
    pub fn list(&self) -> Result<Vec<Module>> {
        let file = self.directory.join("modules.json");
        let mut rows: Vec<Module> = if file.exists() {
            serde_json::from_slice(&fs::read(file)?).context("MITM 模块索引损坏")?
        } else {
            Vec::new()
        };
        let mut ids = BTreeSet::new();
        for row in &rows {
            validate(row)?;
            if !ids.insert(row.id) {
                bail!("MITM 模块 ID 重复");
            }
        }
        rows.sort_by_key(|m| (m.order.is_none(), m.order.unwrap_or(0), m.id));
        Ok(rows)
    }
    pub fn read(&self, id: i64) -> Result<String> {
        if id <= 0 {
            bail!("无效的 MITM 模块 ID");
        }
        fs::read_to_string(self.directory.join("modules").join(format!("{id}.txt")))
            .context("无法读取 MITM 模块正文")
    }
    fn index(&self, rows: &[Module]) -> Result<()> {
        let text = serde_json::to_string_pretty(rows)?;
        super::export::save(&self.directory.join("modules.json"), &text)
    }
    fn save(&self, rows: &[Module], module: &Module, text: &str) -> Result<()> {
        let file = self.directory.join("modules").join(module.filename());
        let previous = if file.exists() {
            Some(fs::read(&file)?)
        } else {
            None
        };
        super::export::save(&file, text)?;
        if let Err(error) = self.index(rows) {
            let rollback = match previous {
                Some(bytes) => super::export::save(
                    &file,
                    std::str::from_utf8(&bytes).context("旧模块不是 UTF-8")?,
                ),
                None => fs::remove_file(&file).map_err(Into::into),
            };
            if let Err(rollback) = rollback {
                return Err(error.context(format!("模块索引保存失败且正文回滚失败：{rollback}")));
            }
            return Err(error);
        }
        Ok(())
    }
    pub fn create(
        &mut self,
        mut module: Module,
        text: &str,
        resources: BTreeMap<String, String>,
        edited: bool,
        first: bool,
    ) -> Result<Module> {
        validate(&module)?;
        validate_resources(&resources)?;
        let mut rows = self.list()?;
        if rows.iter().any(|m| m.id == module.id) {
            bail!("MITM 模块 ID 已存在");
        }
        let content = self.parse(text, &module.arguments, &resources)?;
        if !edited && empty(&content) {
            bail!("无效的 MITM 模块");
        }
        apply_metadata(&mut module, &content);
        module.asks_consent = content.asks_consent();
        module.accepted = None;
        module.consent_settled = true;
        module.enabled = !module.asks_before_turning_on();
        module.resources = resources;
        if first {
            module.order = Some(
                rows.iter()
                    .filter_map(|m| m.order)
                    .min()
                    .unwrap_or(0)
                    .saturating_sub(1),
            );
        }
        rows.push(module.clone());
        self.save(&rows, &module, text)?;
        Ok(module)
    }
    /// Apply a completed download against the current row, preserving edits made
    /// while it downloaded. A deleted row or changed source is never resurrected.
    pub fn update(
        &mut self,
        original: &Module,
        text: &str,
        downloaded: BTreeMap<String, String>,
        edited: bool,
    ) -> Result<Module> {
        validate_resources(&downloaded)?;
        let mut rows = self.list()?;
        let row = rows
            .iter_mut()
            .find(|m| m.id == original.id)
            .context("MITM 模块已被删除")?;
        if row.url != original.url {
            bail!("MITM 模块同步地址已变化，丢弃旧下载结果");
        }
        let old_text = self.read(row.id).ok();
        let mut resources = row.attachments();
        resources.extend(downloaded);
        let content = self.parse(text, &row.arguments, &resources)?;
        if !edited && empty(&content) {
            bail!("无效的 MITM 模块");
        }
        let _ = old_text;
        apply_metadata(row, &content);
        row.take_content(&content);
        row.resources = resources;
        let saved = row.clone();
        self.save(&rows, &saved, text)?;
        Ok(saved)
    }
    pub fn set_enabled(
        &mut self,
        id: i64,
        enabled: bool,
        consented: bool,
    ) -> Result<EnableResult> {
        // answerMitmModule asks by the module's file as it reads now; one
        // that cannot be read asks too.
        let asks = self.read(id).ok().and_then(|text| {
            let row = self.list().ok().and_then(|rows| rows.into_iter().find(|m| m.id == id));
            let (arguments, resources) = row.map(|m| (m.arguments, m.resources)).unwrap_or_default();
            self.parse(&text, &arguments, &resources).ok().map(|c| c.asks_consent())
        });
        let mut rows = self.list()?;
        let row = rows
            .iter_mut()
            .find(|m| m.id == id)
            .context("MITM 模块不存在")?;
        if enabled {
            row.asks_consent = asks.unwrap_or(true);
            if (row.asks_before_turning_on() || asks.is_none()) && !consented {
                return Ok(EnableResult::RequiresConsent);
            }
            if consented {
                row.accepted = Some(true);
            }
        } else {
            // turnOff counts as declining it until it is turned on.
            row.accepted = row.accepted.or(Some(false));
        }
        row.enabled = enabled;
        self.index(&rows)?;
        Ok(EnableResult::Saved)
    }
    /// recordConsent with agreed false: an explicit cancel.
    pub fn decline(&mut self, id: i64) -> Result<()> {
        let mut rows = self.list()?;
        let row = rows.iter_mut().find(|m| m.id == id).context("MITM 模块不存在")?;
        row.enabled = false;
        row.accepted = Some(false);
        self.index(&rows)
    }
    /// The modules an update turned off that await an answer.
    pub fn awaiting(&self) -> Result<Vec<Module>> {
        Ok(self.list()?.into_iter().filter(Module::awaits_consent).collect())
    }
    /// v26-style settling of rows saved before the consent record, judged
    /// from their files. Adaptation: an enabled module whose network,
    /// skip-verify or client lines were ignored until now is turned off to
    /// await an answer, since nobody was asked about them; one with scripts
    /// only was agreed to when its scripts were confirmed.
    pub fn migrate_consent(&mut self) -> Result<usize> {
        let mut rows = self.list()?;
        let mut settled = 0;
        for row in rows.iter_mut().filter(|m| !m.consent_settled) {
            let asks = match self.read(row.id) {
                Ok(text) => match self.parse(&text, &row.arguments, &row.resources) {
                    Ok(content) => Some(content.asks_consent()),
                    // Settled once the core reads it.
                    Err(_) => continue,
                },
                Err(_) => None,
            };
            row.asks_consent = asks.unwrap_or(true);
            row.accepted = match (row.enabled, row.asks_consent) {
                (false, _) => Some(false),
                (true, true) => {
                    row.enabled = false;
                    None
                }
                (true, false) if row.scripts > 0 => Some(true),
                (true, false) => None,
            };
            row.consent_settled = true;
            settled += 1;
        }
        // recheckConsent: the core may ask about what this app's own reader
        // left out, so a module on without an answer is judged again.
        if self.reader.is_some() {
            for row in rows.iter_mut().filter(|m| m.enabled && m.accepted != Some(true)) {
                let Ok(content) = self.read(row.id).and_then(|text| self.parse(&text, &row.arguments, &row.resources)) else { continue };
                row.take_content(&content);
                settled += usize::from(!row.enabled);
            }
        }
        if settled > 0 {
            self.index(&rows)?;
        }
        Ok(settled)
    }
    /// setArguments: a new value that brings what turning it on asks about
    /// turns off a module never agreed to. Missing resources are returned
    /// for the caller to fetch.
    pub fn set_arguments(
        &mut self,
        id: i64,
        arguments: BTreeMap<String, String>,
    ) -> Result<BTreeSet<String>> {
        let mut rows = self.list()?;
        let row = rows
            .iter_mut()
            .find(|m| m.id == id)
            .context("MITM 模块不存在")?;
        let content = self.parse(&self.read(id)?, &arguments, &row.resources)?;
        row.arguments = arguments;
        row.take_content(&content);
        let missing = content
            .resource_urls
            .iter()
            .chain(content.inline_resources.keys())
            .filter(|key| !row.resources.contains_key(*key))
            .cloned()
            .collect();
        self.index(&rows)?;
        Ok(missing)
    }
    pub fn reorder(&mut self, ids: &[i64]) -> Result<()> {
        let mut rows = self.list()?;
        let expected: BTreeSet<_> = rows.iter().map(|m| m.id).collect();
        if ids.len() != expected.len() || ids.iter().copied().collect::<BTreeSet<_>>() != expected {
            bail!("MITM 模块顺序与当前列表不一致");
        }
        for row in &mut rows {
            row.order = Some(ids.iter().position(|id| *id == row.id).unwrap() as i64);
        }
        self.index(&rows)
    }
    pub fn store_resource(&mut self, source: &str, bytes: &[u8]) -> Result<String> {
        if bytes.len() > MAX_RESOURCE_SIZE {
            bail!("MITM 资源超过 16 MiB");
        }
        let name = resource_name(source, bytes);
        let file = self.directory.join("resources").join(&name);
        if file.exists() {
            if fs::read(&file)? != bytes {
                bail!("MITM 资源缓存内容与哈希不符");
            }
            return Ok(name);
        }
        let temp = self
            .directory
            .join("resources")
            .join(format!(".{}.tmp", crate::configuration::fresh_id()));
        let mut created = false;
        let result = (|| -> Result<()> {
            use std::io::Write;
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            created = true;
            out.write_all(bytes)?;
            out.sync_all()?;
            drop(out);
            fs::rename(&temp, &file)?;
            Ok(())
        })();
        if result.is_err() && created {
            let _ = fs::remove_file(&temp);
        }
        result?;
        Ok(name)
    }
    /// Failed downloads retain a previous existing file, as the original action
    /// does. URLs stay in the returned state, never in logs or error text.
    pub fn fetch_resources(
        &mut self,
        urls: &BTreeSet<String>,
        previous: &BTreeMap<String, String>,
        mut fetch: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<(BTreeMap<String, String>, BTreeSet<String>)> {
        validate_resources(previous)?;
        let mut fetched = BTreeMap::new();
        let mut failed = BTreeSet::new();
        for url in urls {
            if !resource_url(url) {
                bail!("MITM 资源地址不是 HTTP/HTTPS");
            }
            match fetch(url).and_then(|bytes| self.store_resource(url, &bytes)) {
                Ok(name) => {
                    fetched.insert(url.clone(), name);
                }
                Err(_) => {
                    failed.insert(url.clone());
                    if let Some(name) = previous
                        .get(url)
                        .filter(|name| self.directory.join("resources").join(name).is_file())
                    {
                        fetched.insert(url.clone(), name.clone());
                    }
                }
            }
        }
        Ok((fetched, failed))
    }
    pub fn attach(&mut self, id: i64, filename: &str, bytes: &[u8]) -> Result<()> {
        let mut rows = self.list()?;
        let row = rows
            .iter_mut()
            .find(|m| m.id == id)
            .context("MITM 模块不存在")?;
        if row.url.is_some() {
            bail!("远程模块不保存本地附件");
        }
        let name = self.store_resource(filename, bytes)?;
        row.resources.insert(filename.into(), name);
        self.index(&rows)
    }
    pub fn detach(&mut self, id: i64, filename: &str) -> Result<()> {
        let mut rows = self.list()?;
        let row = rows
            .iter_mut()
            .find(|m| m.id == id)
            .context("MITM 模块不存在")?;
        row.resources.remove(filename);
        self.index(&rows)
    }
    pub fn extend_resources(&mut self,original:&Module,resources:&BTreeMap<String,String>)->Result<()> {
        validate_resources(resources)?;let mut rows=self.list()?;let row=rows.iter_mut().find(|m|m.id==original.id).context("MITM 模块已被删除")?;
        if row.url!=original.url {bail!("MITM 模块同步地址已变化");}
        row.resources.extend(resources.iter().map(|(k,v)|(k.clone(),v.clone())));self.index(&rows)
    }
    pub fn delete(&mut self, id: i64) -> Result<()> {
        let mut rows = self.list()?;
        let Some(index) = rows.iter().position(|m| m.id == id) else {
            bail!("MITM 模块不存在");
        };
        let row = rows.remove(index);
        self.index(&rows)?;
        let path = self.directory.join("modules").join(row.filename());
        if path.is_file() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
    /// What the enabled modules add up to, as the core merges them.
    #[cfg(test)]
    pub fn compiled(&self, hostname: &[String]) -> Result<(super::MitmRules, Vec<String>)> {
        Ok(module::merge(hostname, &self.enabled_contents()?))
    }
    /// task.dart: the enabled modules' rules, the rule sets they name and
    /// the exits each module's rules go to (mitmModuleExits).
    pub fn routing(&self) -> Result<Routing> {
        let mut routing = Routing::default();
        for (row, content) in self.enabled_rows()? {
            routing.rules.extend(content.rules.iter().cloned());
            for (name, def) in content.rule_providers {
                if !routing.providers.iter().any(|(n, _)| *n == name) {
                    routing.providers.push((name, def));
                }
            }
            for exit in content.exits {
                match routing.exits.iter_mut().find(|(e, _)| *e == exit) {
                    Some((_, modules)) => modules.push(row.name.clone()),
                    None => routing.exits.push((exit, vec![row.name.clone()])),
                }
            }
        }
        Ok(routing)
    }
    /// mitmModuleSourcesOf: every installed module as the core's `modules`
    /// list names it, so that it keeps the files of those off, and the
    /// policies those in force leave to the profile.
    pub fn sources(&self) -> Result<(Vec<serde_json::Value>, Vec<String>)> {
        use serde_json::json;
        let in_force = self.enabled_rows()?;
        let mut policies: Vec<String> = Vec::new();
        let mut modules = Vec::new();
        for row in self.list()? {
            let mut entry = json!({"name": row.id.to_string()});
            match in_force.iter().find(|(m, _)| m.id == row.id) {
                Some((_, content)) => {
                    entry["text"] = self.read(row.id)?.into();
                    for exit in &content.exits {
                        if !policies.contains(exit) {
                            policies.push(exit.clone());
                        }
                    }
                }
                None => {
                    entry["path"] = format!("modules/{}", row.filename()).into();
                    entry["enabled"] = false.into();
                }
            }
            if !row.arguments.is_empty() {
                entry["arguments"] = json!(row.arguments);
            }
            let attachments = row.attachments();
            if !attachments.is_empty() {
                entry["attachments"] = json!(attachments);
            }
            modules.push(entry);
        }
        Ok((modules, policies))
    }
    fn enabled_contents(&self) -> Result<Vec<module::Content>> {
        Ok(self.enabled_rows()?.into_iter().map(|(_, c)| c).collect())
    }
    fn enabled_rows(&self) -> Result<Vec<(Module, module::Content)>> {
        let mut contents = Vec::new();
        for row in self.list()?.iter().filter(|m| m.enabled) {
            match self.read(row.id) {
                Ok(text)=>{
                    // enabledMitmModules: one that fails to read adds nothing, so the
                    // core still starts; it is read again later.
                    let Ok(content) = self.parse(&text, &row.arguments, &row.resources) else { continue };
                    if row.agreed(&content) {
                        contents.push((row.clone(), content));
                    }
                }
                Err(error) if error.downcast_ref::<std::io::Error>().is_some_and(|e|e.kind()==std::io::ErrorKind::NotFound)=>{},
                Err(error)=>return Err(error)
            }
        }
        Ok(contents)
    }
    /// _MitmHostnameView._moduleSections: each enabled module's hosts.
    pub fn host_sections(&self) -> Result<Vec<super::reader::HostSection>> {
        use super::reader::{HostSection, Line};
        let mut sections = Vec::new();
        for row in self.list()?.into_iter().filter(|m| m.enabled) {
            let read = self.read(row.id).and_then(|text| self.parse(&text, &row.arguments, &row.resources));
            let section = match read {
                Ok(content) => HostSection {
                    title: row.name,
                    rows: match &content.core {
                        Some(core) => core.lists.iter().find(|(key, _)| key == "hostname").map(|(_, rows)| rows.clone()).unwrap_or_default(),
                        None => content.inserted_hostname.iter().chain(&content.mitm.hostname).map(|host| Line { text: host.clone(), ..Default::default() }).collect(),
                    },
                    unread: None,
                },
                Err(error) if error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) => continue,
                Err(error) => HostSection { title: row.name, rows: Vec::new(), unread: Some(format!("{error:#}")) },
            };
            if !section.rows.is_empty() || section.unread.is_some() {
                sections.push(section);
            }
        }
        Ok(sections)
    }
    /// The enabled modules' network changes in their order, with each
    /// module's id and name (mitmModuleNetworkChanges, mitmTakeover).
    pub fn networks(&self) -> Result<Vec<(i64, String, super::network::Network)>> {
        Ok(self.enabled_rows()?.into_iter().filter(|(_, c)| !c.network.is_empty()).map(|(m, c)| (m.id, m.name, c.network)).collect())
    }
    /// v0.9.4 5766b05 mitmModuleNetwork.
    pub fn network(&self) -> Result<super::network::Network> {
        let contents = self.enabled_contents()?;
        Ok(super::network::Network::merge(contents.iter().map(|c| &c.network)))
    }
    /// Call only at an idle worker boundary. Files prepared by an in-flight
    /// save/download are passed in `held`, matching the upstream held-file set.
    pub fn clean(&mut self, held: &BTreeSet<String>) -> Result<usize> {
        let rows = self.list()?;
        let mut removed = 0;
        for (directory, used) in [
            (
                self.directory.join("modules"),
                rows.iter().map(Module::filename).collect::<BTreeSet<_>>(),
            ),
            (
                self.directory.join("resources"),
                rows.iter()
                    .flat_map(|m| m.resources.values().cloned())
                    .collect::<BTreeSet<_>>(),
            ),
        ] {
            let resolved = directory.canonicalize()?;
            for entry in fs::read_dir(&directory)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if !kind.is_file() || kind.is_symlink() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let managed = if directory.ends_with("modules") {
                    name.strip_suffix(".txt")
                        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                } else {
                    valid_resource_name(&name)
                };
                if !managed || used.contains(&name) || held.contains(&name) {
                    continue;
                }
                let path = entry.path().canonicalize()?;
                if path.parent() != Some(resolved.as_path()) {
                    bail!("MITM 清理路径越界");
                }
                fs::remove_file(path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}
fn empty(c: &Content) -> bool {
    if let Some(core) = &c.core {
        return core.empty;
    }
    c.inserted_hostname.is_empty()
        && c.mitm == super::MitmRules::default()
        && c.rules.is_empty()
        && c.resource_urls.is_empty()
        && c.inline_resources.is_empty()
        && c.skipped.is_empty()
        && !c.asks_consent()
}
fn apply_metadata(row: &mut Module, content: &Content) {
    if let Some(name) = &content.name {
        row.name = name.clone();
    }
    row.description = content.description.clone().unwrap_or_default();
    row.system = content.system.clone();
    row.scripts = content.declared_script_lines.len();
    row.last_update_time = chrono::Utc::now().to_rfc3339();
}
fn resource_url(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    s.starts_with("http://") || s.starts_with("https://")
}
fn valid_resource_name(name: &str) -> bool {
    let mut parts = name.split('.');
    let hash = parts.next().unwrap_or("");
    if hash.len() != 32
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return false;
    }
    if let Some(ext) = parts.next() {
        if ext.is_empty() || ext.len() > 8 || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return false;
        }
    }
    parts.next().is_none()
}
fn validate_resources(resources: &BTreeMap<String, String>) -> Result<()> {
    if resources.values().any(|s| !valid_resource_name(s)) {
        bail!("MITM 资源缓存文件名无效");
    }
    Ok(())
}
pub(super) fn validate(module: &Module) -> Result<()> {
    if module.id <= 0 {
        bail!("无效的 MITM 模块 ID");
    }
    if let Some(url) = &module.url {
        crate::configuration::validate_url(url)?;
    }
    validate_resources(&module.resources)
}
pub fn resource_name(source: &str, bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let hash = digest.as_ref()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let path = url::Url::parse(source)
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| {
            source
                .split(['?', '#'])
                .next()
                .unwrap_or(source)
                .to_string()
        });
    let suffix = path
        .rsplit('/')
        .next()
        .unwrap_or("")
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, s)| s)
        .filter(|s| !s.is_empty() && s.len() <= 8 && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    match suffix {
        Some(s) => format!("{hash}.{}", s.to_ascii_lowercase()),
        None => hash,
    }
}

/// Bounded transport for module resources. No ambient system proxy is inherited;
/// the worker supplies its explicit managed route when needed.
pub fn fetch_resource(url: &str, proxy: Option<&str>) -> Result<Vec<u8>> {
    crate::configuration::validate_url(url)?;
    let mut builder = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs());
    if let Some(proxy) = proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = builder
        .build()?
        .get(url)
        .header("User-Agent", crate::http_prefs::user_agent())
        .send()
        .map_err(|_| anyhow::anyhow!("MITM 资源下载失败，请检查网络或证书"))?;
    if !response.status().is_success() {
        bail!("MITM 资源下载失败：HTTP {}", response.status().as_u16());
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_RESOURCE_SIZE as u64)
    {
        bail!("MITM 资源超过 16 MiB");
    }
    let encoding = response
        .headers()
        .get(reqwest::header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let wire = bounded(response)?;
    match encoding.trim() {
        "" | "identity" => Ok(wire),
        "gzip" => bounded(flate2::read::GzDecoder::new(wire.as_slice())),
        "deflate" => bounded(flate2::read::ZlibDecoder::new(wire.as_slice())),
        _ => bail!("MITM 资源使用不支持的响应压缩"),
    }
}
fn bounded(reader: impl std::io::Read) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    reader
        .take(MAX_RESOURCE_SIZE as u64 + 1)
        .read_to_end(&mut bytes)
        .context("读取 MITM 资源失败")?;
    if bytes.len() > MAX_RESOURCE_SIZE {
        bail!("MITM 资源超过 16 MiB");
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "flclash-mitm-modules-{}",
                crate::configuration::fresh_id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn repo(&self) -> Repository {
            Repository::new(&self.0).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            if self.0.parent() == Some(std::env::temp_dir().as_path())
                && self
                    .0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("flclash-mitm-modules-")
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }
    fn item(id: i64) -> Module {
        Module {
            id,
            name: format!("module-{id}"),
            ..Default::default()
        }
    }
    const SCRIPT:&str="[Script]\nad = type=http-response,pattern=^https://example.com,script-path=https://cdn.example.com/a.js";
    #[test]
    fn consent_follows_upstream_and_agreed_modules_keep_their_updates() {
        let f = Fixture::new();
        let mut repo = f.repo();
        let hash = repo.store_resource("a.js", b"v1").unwrap();
        let resources = BTreeMap::from([("https://cdn.example.com/a.js".into(), hash)]);
        let saved = repo
            .create(item(1), SCRIPT, resources.clone(), false, false)
            .unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.scripts, 1);
        assert!(saved.awaits_consent());
        assert_eq!(repo.set_enabled(1, true, false).unwrap(), EnableResult::RequiresConsent);
        assert!(!repo.list().unwrap()[0].enabled);
        repo.set_enabled(1, true, true).unwrap();
        assert_eq!(repo.list().unwrap()[0].accepted, Some(true));
        repo.set_arguments(
            1,
            BTreeMap::from([("custom".into(), "edited while fetching".into())]),
        )
        .unwrap();
        // An agreed module takes changed code without asking (a0eda19).
        let hash = repo.store_resource("a.js", b"v2").unwrap();
        let changed = repo
            .update(
                &saved,
                SCRIPT,
                BTreeMap::from([("https://cdn.example.com/a.js".into(), hash)]),
                false,
            )
            .unwrap();
        assert!(changed.enabled);
        assert_eq!(changed.arguments["custom"], "edited while fetching");
        assert_eq!(f.repo().list().unwrap()[0], changed);
        // Turning it off counts as declining until it is turned on again.
        repo.set_enabled(1, false, false).unwrap();
        assert_eq!(repo.list().unwrap()[0].accepted, Some(true));
        repo.delete(1).unwrap();
        assert!(repo.update(&saved, SCRIPT, BTreeMap::new(), false).is_err());
        assert!(repo.list().unwrap().is_empty());

        // A module with nothing to ask about turns on by itself; an update
        // that brings network changes turns it off to await an answer.
        let plain = repo.create(item(2), "[Rule]\nDOMAIN,a.example,REJECT", BTreeMap::new(), false, false).unwrap();
        assert!(plain.enabled && plain.accepted.is_none());
        let network = repo.update(&plain, "[Rule]\nDOMAIN,a.example,REJECT\n[Host]\na.example = 0.0.0.0", BTreeMap::new(), false).unwrap();
        assert!(!network.enabled && network.asks_consent && network.awaits_consent());
        assert_eq!(repo.awaiting().unwrap().len(), 1);
        // An explicit cancel records a decline; it no longer awaits.
        repo.decline(2).unwrap();
        let declined = &repo.list().unwrap()[0];
        assert_eq!(declined.accepted, Some(false));
        assert!(!declined.awaits_consent());
        // A declined module that is updated with more to ask stays off.
        assert_eq!(repo.set_enabled(2, true, false).unwrap(), EnableResult::RequiresConsent);
    }
    #[test]
    fn rows_from_before_the_consent_record_settle_once() {
        let f = Fixture::new();
        let mut repo = f.repo();
        repo.create(item(1), SCRIPT, BTreeMap::new(), false, false).unwrap();
        repo.create(item(2), "[General]\nskip-proxy = %APPEND% *.corp", BTreeMap::new(), false, false).unwrap();
        repo.create(item(3), "[Rule]\nDOMAIN,a.example,REJECT", BTreeMap::new(), false, false).unwrap();
        repo.create(item(4), "[Rule]\nDOMAIN,b.example,REJECT", BTreeMap::new(), false, false).unwrap();
        // As an older build saved them: scripts confirmed, network lines
        // never asked about, one plain module on and one off.
        let mut rows = repo.list().unwrap();
        for row in rows.iter_mut() {
            row.consent_settled = false;
            row.accepted = None;
            row.asks_consent = false;
            row.enabled = row.id != 4;
        }
        repo.index(&rows).unwrap();
        assert_eq!(repo.migrate_consent().unwrap(), 4);
        let rows = repo.list().unwrap();
        let by = |id: i64| rows.iter().find(|m| m.id == id).unwrap();
        assert!(by(1).enabled && by(1).accepted == Some(true));
        assert!(!by(2).enabled && by(2).awaits_consent());
        assert!(by(3).enabled && by(3).accepted.is_none());
        assert!(!by(4).enabled && by(4).accepted == Some(false));
        assert_eq!(repo.migrate_consent().unwrap(), 0);
    }
    #[test]
    fn resource_failure_retains_old_copy_and_cleanup_respects_references_and_holds() {
        let f = Fixture::new();
        let mut repo = f.repo();
        let source = "https://cdn.example.com/a.js";
        let old = repo.store_resource(source, b"old").unwrap();
        let previous = BTreeMap::from([(source.into(), old.clone())]);
        let (files, failed) = repo
            .fetch_resources(&BTreeSet::from([source.into()]), &previous, |_| {
                bail!("offline")
            })
            .unwrap();
        assert_eq!(files, previous);
        assert_eq!(failed.len(), 1);
        repo.create(item(1), SCRIPT, files, false, false).unwrap();
        let orphan = repo.store_resource("orphan.json", b"orphan").unwrap();
        let held = repo.store_resource("held.txt", b"held").unwrap();
        let protected = f.0.join("mitm/resources/readme.txt");
        fs::write(&protected, b"unmanaged file").unwrap();
        assert_eq!(repo.clean(&BTreeSet::from([held.clone()])).unwrap(), 1);
        assert!(!f.0.join("mitm/resources").join(orphan).exists());
        assert!(f.0.join("mitm/resources").join(&old).exists());
        assert!(protected.exists());
        assert_eq!(repo.clean(&BTreeSet::new()).unwrap(), 1);
        assert!(!f.0.join("mitm/resources").join(held).exists());
        repo.delete(1).unwrap();
        assert_eq!(repo.clean(&BTreeSet::new()).unwrap(), 1);
    }
    #[test]
    fn attachments_ordering_compilation_and_failed_index_write_preserve_old_source() {
        let f = Fixture::new();
        let mut repo = f.repo();
        let saved = repo
            .create(
                item(1),
                "[MITM]\nhostname = *.a",
                BTreeMap::new(),
                false,
                false,
            )
            .unwrap();
        repo.create(
            item(2),
            "[MITM]\nhostname = %INSERT% -safe.a",
            BTreeMap::new(),
            false,
            true,
        )
        .unwrap();
        assert_eq!(
            repo.list()
                .unwrap()
                .iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
            [2, 1]
        );
        repo.reorder(&[1, 2]).unwrap();
        assert!(repo.reorder(&[1, 1]).is_err());
        repo.attach(1, "reply.json", b"{}").unwrap();
        let row = repo.list().unwrap()[0].clone();
        assert!(row.attachments().contains_key("reply.json"));
        let compiled = repo.compiled(&["-user.a".into()]).unwrap().0;
        assert_eq!(compiled.hostname, ["-user.a", "-safe.a", "*.a"]);
        let index = f.0.join("mitm/modules.json");
        fs::remove_file(&index).unwrap();
        fs::create_dir(&index).unwrap();
        // save's source rollback is exercised directly after staging a valid row.
        assert!(repo
            .save(&[saved.clone()], &saved, "[MITM]\nhostname=changed")
            .is_err());
        assert_eq!(repo.read(1).unwrap(), "[MITM]\nhostname = *.a");
        assert!(repo
            .create(
                Module { id: -1, ..item(3) },
                "",
                BTreeMap::new(),
                true,
                false
            )
            .is_err());
        assert!(
            validate_resources(&BTreeMap::from([("x".into(), "../../outside".into())])).is_err()
        );
    }
    #[test]
    fn content_names_and_resource_limits_match_upstream() {
        let name = resource_name("https://cdn.example.com/A.JS?token=ignored", b"hello");
        assert_eq!(name, "2cf24dba5fb0a30e26e83b2ac5b9e29e.js");
        assert_eq!(
            resource_name(".js", b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e"
        );
        assert!(bounded(std::io::repeat(1).take(MAX_RESOURCE_SIZE as u64 + 1)).is_err());
        let f = Fixture::new();
        assert!(f
            .repo()
            .store_resource("x", &vec![0; MAX_RESOURCE_SIZE + 1])
            .is_err());
        let m: Module = serde_json::from_value(
            serde_json::json!({"id":1,"name":"test","lastUpdateTime":"now"}),
        )
        .unwrap();
        assert!(m.enabled);
        assert!(m.arguments.is_empty());
        assert_eq!(m.filename(), "1.txt");
    }
    #[test]
    fn resource_http_transport_decodes_gzip_and_reports_status_and_declared_limit() {
        use std::{io::Write, net::TcpListener, sync::mpsc, time::Duration};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (ack, wait_ack) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gzip.write_all(b"console.log('fixture')").unwrap();
            let gzip = gzip.finish().unwrap();
            for index in 0..3 {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") {
                    socket.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                    assert!(request.len() < 8192);
                }
                match index {
                    0 => {
                        write!(socket,"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",gzip.len()).unwrap();
                        socket.write_all(&gzip).unwrap();
                    }
                    1 => {
                        socket
                            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                            .unwrap();
                    }
                    _ => {
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                            MAX_RESOURCE_SIZE + 1
                        )
                        .unwrap();
                    }
                }
                socket.flush().unwrap();
                wait_ack.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        });
        assert_eq!(
            fetch_resource(&format!("http://{address}/script?private=fixture"), None).unwrap(),
            b"console.log('fixture')"
        );
        ack.send(()).unwrap();
        let forbidden =
            fetch_resource(&format!("http://{address}/forbidden?private=fixture"), None)
                .unwrap_err()
                .to_string();
        ack.send(()).unwrap();
        assert!(forbidden.contains("403"));
        assert!(!forbidden.contains("private"));
        let oversized = fetch_resource(&format!("http://{address}/large"), None)
            .unwrap_err()
            .to_string();
        ack.send(()).unwrap();
        assert!(oversized.contains("16 MiB"));
        server.join().unwrap();
    }
}
