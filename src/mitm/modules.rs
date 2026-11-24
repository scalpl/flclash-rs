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
        }
    }
}
impl Module {
    pub fn filename(&self) -> String {
        format!("{}.txt", self.id)
    }
    pub fn attachments(&self) -> BTreeMap<String, String> {
        if self.url.is_some() {
            BTreeMap::new()
        } else {
            self.resources
                .iter()
                .filter(|(key, _)| !resource_url(key))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum EnableResult {
    Saved,
    RequiresScriptConsent(usize),
}
pub struct Repository {
    directory: PathBuf,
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
        Ok(Self { directory })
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
        let content = module::parse(text, &module.arguments, &resources);
        if !edited && empty(&content) {
            bail!("无效的 MITM 模块");
        }
        apply_metadata(&mut module, &content);
        module.enabled = content.declared_script_lines.is_empty();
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
        let content = module::parse(text, &row.arguments, &resources);
        if !edited && empty(&content) {
            bail!("无效的 MITM 模块");
        }
        let changed = if !edited {
            old_text.as_ref().is_some_and(|old| {
                let before =
                    module::script_scope(&module::parse(old, &row.arguments, &row.resources));
                module::script_scope(&content)
                    .difference(&before)
                    .next()
                    .is_some()
            })
        } else {
            false
        };
        row.enabled = row.enabled && !changed && content.declared_script_lines.len() <= row.scripts;
        apply_metadata(row, &content);
        row.resources = resources;
        let saved = row.clone();
        self.save(&rows, &saved, text)?;
        Ok(saved)
    }
    pub fn set_enabled(
        &mut self,
        id: i64,
        enabled: bool,
        scripts_accepted: bool,
    ) -> Result<EnableResult> {
        let mut rows = self.list()?;
        let row = rows
            .iter_mut()
            .find(|m| m.id == id)
            .context("MITM 模块不存在")?;
        if enabled && row.scripts > 0 && !scripts_accepted {
            return Ok(EnableResult::RequiresScriptConsent(row.scripts));
        }
        row.enabled = enabled;
        self.index(&rows)?;
        Ok(EnableResult::Saved)
    }
    /// Like the upstream argument action: an increased declared script count
    /// turns the module off. Missing resources are returned for the caller to fetch.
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
        let content = module::parse(&self.read(id)?, &arguments, &row.resources);
        row.arguments = arguments;
        if row.enabled && content.declared_script_lines.len() > row.scripts {
            row.enabled = false;
            row.scripts = content.declared_script_lines.len();
        }
        let missing = content
            .resource_urls
            .difference(&row.resources.keys().cloned().collect())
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
    pub fn compiled(&self, hostname: &[String]) -> Result<(super::MitmRules, Vec<String>)> {
        Ok(module::merge(hostname, &self.enabled_contents()?))
    }
    fn enabled_contents(&self) -> Result<Vec<module::Content>> {
        let mut contents = Vec::new();
        for row in self.list()?.iter().filter(|m| m.enabled) {
            match self.read(row.id) {
                Ok(text)=>contents.push(module::parse(&text,&row.arguments,&row.resources)),
                Err(error) if error.downcast_ref::<std::io::Error>().is_some_and(|e|e.kind()==std::io::ErrorKind::NotFound)=>{},
                Err(error)=>return Err(error)
            }
        }
        Ok(contents)
    }
    /// v0.9.4 5766b05 mitmModuleNetwork with the enabled modules'
    /// skip-server-cert-verify hosts and client-source-address.
    pub fn network(&self) -> Result<(super::network::Network, super::proxy::ModuleSettings)> {
        let contents = self.enabled_contents()?;
        let network = super::network::Network::merge(contents.iter().map(|c| &c.network));
        let settings = super::proxy::ModuleSettings {
            skip_verify: contents.iter().flat_map(|c| c.skip_verify_hostname.iter().cloned()).collect(),
            client_source: contents.iter().flat_map(|c| c.client_source_address.iter().cloned()).collect(),
        };
        Ok((network, settings))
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
    c.inserted_hostname.is_empty()
        && c.mitm == super::MitmRules::default()
        && c.rules.is_empty()
        && c.resource_urls.is_empty()
        && c.skipped.is_empty()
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
        .timeout(std::time::Duration::from_secs(30));
    if let Some(proxy) = proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = builder
        .build()?
        .get(url)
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
    fn new_scripts_require_consent_and_updates_keep_user_edits_but_disable_changed_code() {
        let f = Fixture::new();
        let mut repo = f.repo();
        let hash = repo.store_resource("a.js", b"v1").unwrap();
        let resources = BTreeMap::from([("https://cdn.example.com/a.js".into(), hash)]);
        let saved = repo
            .create(item(1), SCRIPT, resources.clone(), false, false)
            .unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.scripts, 1);
        assert_eq!(
            repo.set_enabled(1, true, false).unwrap(),
            EnableResult::RequiresScriptConsent(1)
        );
        assert!(!repo.list().unwrap()[0].enabled);
        repo.set_enabled(1, true, true).unwrap();
        let unchanged = repo.update(&saved, SCRIPT, resources, false).unwrap();
        assert!(unchanged.enabled);
        repo.set_arguments(
            1,
            BTreeMap::from([("custom".into(), "edited while fetching".into())]),
        )
        .unwrap();
        let hash = repo.store_resource("a.js", b"v2").unwrap();
        let changed = repo
            .update(
                &saved,
                SCRIPT,
                BTreeMap::from([("https://cdn.example.com/a.js".into(), hash)]),
                false,
            )
            .unwrap();
        assert!(!changed.enabled);
        assert_eq!(changed.arguments["custom"], "edited while fetching");
        assert_eq!(f.repo().list().unwrap()[0], changed);
        repo.delete(1).unwrap();
        assert!(repo.update(&saved, SCRIPT, BTreeMap::new(), false).is_err());
        assert!(repo.list().unwrap().is_empty());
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
