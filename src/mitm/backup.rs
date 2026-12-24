//! BackupEntries / BackupAction port at the pinned reference. The RS manifest
//! remains distinct from upstream SQLite. Only local source and attachments are
//! portable; downloaded caches, the CA, capture bodies and keys are excluded.
use super::{
    base64,
    modules::{self, Module, Repository, MAX_RESOURCE_SIZE},
};
#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
pub struct Saved {
    pub modules: Vec<Module>,
    pub bodies: BTreeMap<String, String>,
    pub attachments: BTreeMap<String, String>,
}

/// applyRestore's recheckConsent judges the module by its text; one that
/// cannot be read asks.
fn recheck(repo: &Repository, row: &mut Module, text: &str) {
    match repo.parse(text, &row.arguments, &row.resources) {
        Ok(content) => {
            row.scripts = content.declared_script_lines.len();
            row.asks_consent = content.asks_consent();
        }
        Err(_) => row.asks_consent = true,
    }
}

fn read_local(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    if path.canonicalize()?.parent()
        != Some(
            path.parent()
                .context("模块文件目录无效")?
                .canonicalize()?
                .as_path(),
        )
    {
        bail!("MITM 备份文件越界");
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        bail!("MITM 备份内容超过大小限制");
    }
    Ok(Some(bytes))
}

pub fn capture(data: &Path, limit: usize) -> Result<Option<Saved>> {
    if !data.join("mitm/modules.json").is_file() {
        return Ok(None);
    }
    let repo = Repository::new(data)?;
    let mut saved = Saved {
        modules: repo.list()?,
        ..Default::default()
    };
    let mut total = 0usize;
    for row in &saved.modules {
        if row.url.is_some() {
            continue;
        }
        if let Some(bytes) = read_local(
            &data.join("mitm/modules").join(row.filename()),
            MAX_RESOURCE_SIZE.min(limit.saturating_sub(total)),
        )? {
            total += bytes.len();
            saved.bodies.insert(
                row.id.to_string(),
                String::from_utf8(bytes).context("本地模块不是 UTF-8")?,
            );
        }
        for name in row.attachments().into_values() {
            if saved.attachments.contains_key(&name) {
                continue;
            }
            if let Some(bytes) = read_local(
                &data.join("mitm/resources").join(&name),
                MAX_RESOURCE_SIZE.min(limit.saturating_sub(total)),
            )? {
                // Refuse corrupt caches instead of exporting them under a valid hash.
                if modules::resource_name(&name, &bytes) != name {
                    bail!("MITM 附件内容与哈希不符");
                }
                let encoded = base64::encode(&bytes);
                total = total
                    .checked_add(encoded.len())
                    .context("MITM 备份大小溢出")?;
                if total > limit {
                    bail!("MITM 备份内容超过大小限制");
                }
                saved.attachments.insert(name, encoded);
            }
        }
    }
    saved.validate()?;
    Ok(Some(saved))
}

impl Saved {
    pub fn validate(&self) -> Result<()> {
        if self.modules.len() > 1000 {
            bail!("MITM 备份模块数量超过 1000");
        }
        let mut ids = BTreeSet::new();
        let mut local_ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for row in &self.modules {
            modules::validate(row)?;
            if !ids.insert(row.id) {
                bail!("MITM 备份模块 ID 重复");
            }
            if row.url.is_none() {
                local_ids.insert(row.id.to_string());
                names.extend(row.attachments().into_values());
            }
        }
        for (id, text) in &self.bodies {
            if !local_ids.contains(id) || text.len() > MAX_RESOURCE_SIZE {
                bail!("MITM 备份正文无效");
            }
        }
        for (name, encoded) in &self.attachments {
            if !names.contains(name) || encoded.len() > MAX_RESOURCE_SIZE.div_ceil(3) * 4 {
                bail!("MITM 备份附件无效");
            }
            let bytes = base64::decode(encoded);
            if bytes.len() > MAX_RESOURCE_SIZE
                || base64::encode(&bytes) != *encoded
                || modules::resource_name(name, &bytes) != *name
            {
                bail!("MITM 备份附件编码或哈希无效");
            }
        }
        Ok(())
    }

    /// Install before the global manifest commit, retaining a rollback guard.
    /// Restore appends under fresh IDs, matching RS profile restore semantics.
    /// `replace` (覆盖): the existing modules go once the restore commits.
    pub fn install(&self, data: &Path, replace: bool) -> Result<Installed> {
        self.validate()?;
        let repo = Repository::new(data)?;
        let mut rows = repo.list()?;
        let replaced: Vec<PathBuf> = if replace {
            rows.drain(..).filter(|r| r.url.is_none()).map(|r| data.join("mitm/modules").join(r.filename())).collect()
        } else {
            Vec::new()
        };
        let root = data.join("mitm").canonicalize()?;
        let index = root.join("modules.json");
        let old_index = if index.try_exists()? {
            Some(fs::read(&index)?)
        } else {
            None
        };
        let mut guard = Installed {
            index,
            old_index,
            replaced,
            overwritten: Vec::new(),
            paths: Vec::new(),
            index_changed: false,
            committed: false,
        };
        // Preserve each restored module's relative order, after existing rows.
        for (position, row) in rows.iter_mut().enumerate() {
            row.order = Some(position as i64);
        }
        let first_order = rows.len() as i64;
        let mut id = chrono::Utc::now().timestamp_millis().max(1);
        let mut incoming = self.modules.clone();
        incoming.sort_by_key(|m| (m.order.is_none(), m.order.unwrap_or(0), m.id));
        let mut added = 0i64;
        for mut row in incoming {
            // RestoreStrategy.compatible writes with insertOnConflictUpdate:
            // a module this device already has under the same id is updated
            // in place, keeping its position.
            if let Some(at) = rows.iter().position(|r| r.id == row.id) {
                let path = root.join("modules").join(row.filename());
                if let Some(text) = self.bodies.get(&row.id.to_string()) {
                    guard.overwrite(&path, text.as_bytes())?;
                    recheck(&repo, &mut row, text);
                } else if row.url.is_some() && rows[at].url == row.url {
                    // A remote module's cached text stays until it updates.
                    row.scripts = rows[at].scripts;
                    row.asks_consent = rows[at].asks_consent;
                } else {
                    row.asks_consent = true;
                }
                row.order = rows[at].order;
                rows[at] = row;
                continue;
            }
            // The backup's own id when it is free, so restoring it again
            // updates these rows instead of adding copies.
            let taken = |id: i64| {
                rows.iter().any(|r| r.id == id)
                    || root.join("modules").join(format!("{id}.txt")).exists()
            };
            let slot = if row.id > 0 && !taken(row.id) {
                row.id
            } else {
                while taken(id) {
                    id = id.checked_add(1).context("MITM 模块 ID 已耗尽")?;
                }
                id
            };
            if let Some(text) = self.bodies.get(&row.id.to_string()) {
                guard.write_new(
                    &root.join("modules").join(format!("{slot}.txt")),
                    text.as_bytes(),
                )?;
                recheck(&repo, &mut row, text);
            } else {
                // recheckConsent: a module whose file cannot be read asks.
                row.asks_consent = true;
            }
            row.id = slot;
            added += 1;
            row.order = Some(first_order.checked_add(added).context("MITM 模块顺序溢出")?);
            rows.push(row);
            id = id.checked_add(1).context("MITM 模块 ID 已耗尽")?;
        }
        for (name, encoded) in &self.attachments {
            let path = root.join("resources").join(name);
            let bytes = base64::decode(encoded);
            match read_local(&path, MAX_RESOURCE_SIZE)? {
                Some(old) if old != bytes => bail!("本机 MITM 附件内容与备份不符"),
                Some(_) => {}
                None => guard.write_new(&path, &bytes)?,
            }
        }
        guard.index_changed = true;
        super::export::save(&guard.index, &serde_json::to_string_pretty(&rows)?)?;
        Ok(guard)
    }
}

pub struct Installed {
    index: PathBuf,
    old_index: Option<Vec<u8>>,
    /// Module files of the rows a replacing restore dropped.
    replaced: Vec<PathBuf>,
    /// Files a compatible restore updated in place, with their old bytes.
    overwritten: Vec<(PathBuf, Option<Vec<u8>>)>,
    paths: Vec<PathBuf>,
    index_changed: bool,
    committed: bool,
}
impl Installed {
    fn write_new(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        self.paths.push(path.into());
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }
    fn overwrite(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        let old = match fs::read(path) {
            Ok(old) => Some(old),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        self.overwritten.push((path.into(), old));
        super::export::save(path, std::str::from_utf8(bytes)?)?;
        Ok(())
    }
    pub fn commit(&mut self) {
        self.committed = true;
        for path in self.replaced.drain(..) {
            if !self.paths.contains(&path) {
                let _ = fs::remove_file(path);
            }
        }
    }
}
impl Drop for Installed {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if self.index_changed {
            let rollback = match &self.old_index {
                Some(bytes) => {
                    super::export::save(&self.index, std::str::from_utf8(bytes).unwrap_or("[]"))
                }
                None => match fs::remove_file(&self.index) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(error.into()),
                },
            };
            if rollback.is_err() {
                // Keep files named by the index if index rollback failed.
                eprintln!("MITM 备份索引回滚失败；保留模块文件供恢复");
                return;
            }
        }
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
        for (path, old) in self.overwritten.iter().rev() {
            let _ = match old {
                Some(bytes) => fs::write(path, bytes),
                None => fs::remove_file(path),
            };
        }
    }
}
