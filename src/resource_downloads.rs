//! Automatic resource refresh and background script downloads. Each result retains its source/version guard.
use crate::configuration::Script;
use anyhow::{bail, Context, Result};
use std::{collections::VecDeque, io::Read, sync::mpsc, time::Duration};
// v0.9.6 providers/actions/resources.dart _due. Only remember IDs: an earlier
// job may take minutes and the next resource can change or disappear meanwhile.
#[derive(Default)]
pub struct AutoUpdates {
    pending: VecDeque<Pending>,
}

enum Pending {
    Icons(String),
    Script(String),
    Rules(String),
}

pub enum Refresh {
    Icons(crate::icon_sets::IconSet),
    Script(Script),
    Rules(String),
}

impl AutoUpdates {
    pub fn active(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn scan(&mut self, icons: &crate::icon_sets::IconSets, resources: &crate::configuration::Resources) {
        self.pending.clear();
        self.pending.extend(icons.sets.iter().filter(|s| s.is_remote()).map(|s| Pending::Icons(s.id.clone())));
        self.pending.extend(resources.scripts.iter().filter(|s| !s.url.is_empty()).map(|s| Pending::Script(s.id.clone())));
        self.pending.extend(resources.rule_providers.iter().filter(|p| p.is_remote()).map(|p| Pending::Rules(p.id.clone())));
    }

    pub fn next(
        &mut self,
        icons: &crate::icon_sets::IconSets,
        resources: &crate::configuration::Resources,
        home: &std::path::Path,
        connected: bool,
        config: &serde_yaml::Value,
        now: u64,
    ) -> Option<Refresh> {
        let (enabled, hours) = crate::tools::geo_update(config);
        if !enabled {
            self.pending.clear();
            return None;
        }
        let due = |last: u64| last == 0 || last.saturating_add(hours * 3600) < now;
        while let Some(item) = self.pending.pop_front() {
            match item {
                Pending::Icons(id) => {
                    if let Some(set) = icons.sets.iter().find(|s| s.id == id && s.is_remote() && due(s.last_update)) {
                        return Some(Refresh::Icons(set.clone()));
                    }
                }
                Pending::Script(id) => {
                    if let Some(script) = resources.scripts.iter().find(|s| s.id == id && !s.url.is_empty() && due(s.last_update)) {
                        return Some(Refresh::Script(script.clone()));
                    }
                }
                Pending::Rules(id) => {
                    if !connected {
                        // Rule providers are the final group. Never start an offline helper for a scheduled refresh.
                        self.pending.clear();
                        return None;
                    }
                    if let Some(provider) = resources.rule_providers.iter().find(|p| p.id == id && p.is_remote()) {
                        if due(crate::rule_sets::updated(provider, home).unwrap_or_default()) {
                            return Some(Refresh::Rules(id));
                        }
                    }
                }
            }
        }
        None
    }
}

enum Source {
    Update,
    ImportUrl,
    ImportFile(std::path::PathBuf),
}

struct Job {
    script: Script,
    source: Source,
}

pub struct Completed {
    pub original: Script,
    pub importing: bool,
    pub result: Result<String>,
}
#[derive(Default)]
pub struct Downloads {
    queued: VecDeque<Job>,
    running: Option<(Job, mpsc::Receiver<Result<String>>)>,
}
impl Downloads {
    pub fn active(&self) -> bool {
        self.running.is_some() || !self.queued.is_empty()
    }
    pub fn ids(&self) -> Vec<String> {
        self.queued
            .iter()
            .map(|s| s.script.id.clone())
            .chain(self.running.iter().map(|(s, _)| s.script.id.clone()))
            .collect()
    }
    /// scripts.dart runs only an import from a URL under LoadingTag.scripts.
    pub fn importing(&self) -> bool {
        self.queued.iter().chain(self.running.iter().map(|(job, _)| job)).any(|job| matches!(job.source, Source::ImportUrl))
    }
    pub fn enqueue(&mut self, script: Script) -> Result<()> {
        if script.url.is_empty() {
            bail!("本地脚本没有同步地址");
        }
        crate::configuration::validate_url(&script.url)?;
        if !self.ids().contains(&script.id) {
            self.queued.push_back(Job { script, source: Source::Update });
        }
        Ok(())
    }
    pub fn import(&mut self, location: &str, remote: bool) -> Result<()> {
        let (name, url, source) = if remote {
            let url = location.trim();
            if url.is_empty() {
                bail!("资源 URL 无效");
            }
            crate::configuration::validate_url(url)?;
            (crate::rule_sets::url_stem(url), url.to_owned(), Source::ImportUrl)
        } else {
            let path = std::path::PathBuf::from(location);
            let file = path.file_name().and_then(|s| s.to_str()).context("读取脚本失败")?;
            (crate::rule_sets::file_stem(file).to_owned(), String::new(), Source::ImportFile(path))
        };
        let script = Script {
            id: crate::configuration::fresh_id(),
            name: if name.trim().is_empty() { crate::i18n::t("脚本").into_owned() } else { name },
            url,
            ..Default::default()
        };
        self.queued.push_back(Job { script, source });
        Ok(())
    }
    pub fn tick(&mut self, proxy: Option<String>) -> Option<Completed> {
        let done = self
            .running
            .as_ref()
            .and_then(|(_, rx)| match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("脚本下载任务中断")))
                }
                _ => None,
            });
        let completed = done.map(|result| {
            let job = self.running.take().unwrap().0;
            Completed {
                original: job.script,
                importing: !matches!(job.source, Source::Update),
                result,
            }
        });
        if self.running.is_none() {
            if let Some(job) = self.queued.pop_front() {
                let (tx, rx) = mpsc::channel();
                let url = job.script.url.clone();
                let file = match &job.source {
                    Source::ImportFile(path) => Some(path.clone()),
                    _ => None,
                };
                std::thread::spawn(move || {
                    let _ = tx.send(match file {
                        Some(path) => std::fs::File::open(path)
                            .context("读取脚本失败")
                            .and_then(read_script),
                        None => fetch(&url, proxy.as_deref()),
                    });
                });
                self.running = Some((job, rx));
            }
        }
        completed
    }
}
pub fn fetch(url: &str, proxy: Option<&str>) -> Result<String> {
    crate::configuration::validate_url(url)?;
    let mut client = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs());
    if let Some(proxy) = proxy {
        client = client.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = client
        .build()?
        .get(url)
        .header("User-Agent", crate::http_prefs::user_agent())
        .send()
        .map_err(crate::network_error::transport)?;
    if !response.status().is_success() {
        return Err(crate::network_error::status(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|n| n > 4 * 1024 * 1024)
    {
        bail!("脚本超过 4 MiB");
    }
    read_script(response)
}

fn read_script(reader: impl Read) -> Result<String> {
    let mut bytes = Vec::new();
    reader
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .context("读取脚本响应失败")?;
    if bytes.len() > 4 * 1024 * 1024 {
        bail!("脚本超过 4 MiB");
    }
    let text = String::from_utf8(bytes).context("脚本不是 UTF-8 文本")?;
    Ok(match text.strip_prefix('\u{feff}') {
        Some(body) => body.to_owned(),
        None => text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_refresh_rechecks_each_resource_before_dispatch() {
        use crate::icon_sets::{IconSet, IconSets};
        let mut auto = AutoUpdates::default();
        let mut resources = crate::configuration::Resources::default();
        let icons = IconSets {
            sets: vec![IconSet { id: "i".into(), url: "https://example.invalid/icons".into(), ..Default::default() }],
            ..Default::default()
        };
        let config = serde_yaml::from_str("geo-update-interval: 1").unwrap();
        let home = std::path::Path::new(".");
        for id in ["deleted", "refreshed", "changed", "boundary", "local"] {
            resources.scripts.push(Script {
                id: id.into(), url: "https://example.invalid/old".into(), last_update: 100, ..Default::default()
            });
        }
        auto.scan(&icons, &resources);
        assert!(matches!(auto.next(&icons, &resources, home, true, &config, 5000), Some(Refresh::Icons(_))));
        resources.scripts.remove(0);
        resources.scripts[0].last_update = 5000;
        resources.scripts[1].url = "https://example.invalid/new".into();
        resources.scripts[2].last_update = 1400;
        resources.scripts[3].url.clear();
        let Some(Refresh::Script(s)) = auto.next(&icons, &resources, home, true, &config, 5000) else { panic!() };
        assert_eq!(s.url, "https://example.invalid/new");
        let mut downloads = Downloads::default();
        downloads.enqueue(s.clone()).unwrap();
        downloads.enqueue(s).unwrap();
        assert_eq!(downloads.ids(), ["changed"]);
        assert!(auto.next(&icons, &resources, home, true, &config, 5000).is_none());
        auto.scan(&icons, &resources);
        let off = serde_yaml::from_str("geo-auto-update: false").unwrap();
        assert!(auto.next(&icons, &resources, home, true, &off, 5000).is_none());
        assert!(!auto.active());
    }

    #[test]
    fn rule_refresh_requires_connection_and_checks_the_source_file_age() {
        let mut auto = AutoUpdates::default();
        let icons = crate::icon_sets::IconSets::default();
        let mut resources = crate::configuration::Resources::default();
        let config = serde_yaml::from_str("geo-update-interval: 1").unwrap();
        let home = std::env::temp_dir().join(format!("flclash-due-{}", crate::configuration::fresh_id()));
        resources.rule_providers.push(crate::rule_sets::RuleProvider {
            id: "remote".into(), url: "https://example.invalid/rules".into(), ..Default::default()
        });
        let provider = &resources.rule_providers[0];
        let path = provider.path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for connected in [false, true] {
            auto.scan(&icons, &resources);
            let job = auto.next(&icons, &resources, &home, connected, &config, 5000);
            assert_eq!(matches!(job, Some(Refresh::Rules(id)) if id == "remote"), connected);
        }
        auto.scan(&icons, &resources);
        std::fs::write(path, "payload: []").unwrap();
        let modified = crate::rule_sets::updated(provider, &home).unwrap();
        assert!(auto.next(&icons, &resources, &home, true, &config, modified + 3600).is_none());
        auto.scan(&icons, &resources);
        assert!(matches!(auto.next(&icons, &resources, &home, true, &config, modified + 3601), Some(Refresh::Rules(_))));
        std::fs::remove_dir_all(home).unwrap();
    }
}
