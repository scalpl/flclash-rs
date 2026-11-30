//! Background script resource updates. Each result retains its source/version guard.
use crate::configuration::Script;
use anyhow::{bail, Context, Result};
use std::{collections::VecDeque, io::Read, sync::mpsc, time::Duration};
pub struct Completed {
    pub original: Script,
    pub result: Result<String>,
}
#[derive(Default)]
pub struct Downloads {
    queued: VecDeque<Script>,
    running: Option<(Script, mpsc::Receiver<Result<String>>)>,
}
impl Downloads {
    /// ResourcesAction.autoUpdate uses the same geo toggle and hour interval.
    pub fn enqueue_due(
        &mut self,
        scripts: &[Script],
        config: &serde_yaml::Value,
        now: u64,
    ) -> Result<()> {
        let (enabled, hours) = crate::tools::geo_update(config);
        if !enabled {
            return Ok(());
        }
        let interval = hours.saturating_mul(3600);
        for script in scripts.iter().filter(|s| {
            !s.url.is_empty()
                && (s.last_update == 0 || s.last_update.saturating_add(interval) < now)
        }) {
            self.enqueue(script.clone())?;
        }
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.running.is_some() || !self.queued.is_empty()
    }
    pub fn ids(&self) -> Vec<String> {
        self.queued
            .iter()
            .map(|s| s.id.clone())
            .chain(self.running.iter().map(|(s, _)| s.id.clone()))
            .collect()
    }
    pub fn enqueue(&mut self, script: Script) -> Result<()> {
        if script.url.is_empty() {
            bail!("本地脚本没有同步地址");
        }
        crate::configuration::validate_url(&script.url)?;
        if !self.ids().contains(&script.id) {
            self.queued.push_back(script);
        }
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
        let completed = done.map(|result| Completed {
            original: self.running.take().unwrap().0,
            result,
        });
        if self.running.is_none() {
            if let Some(script) = self.queued.pop_front() {
                let (tx, rx) = mpsc::channel();
                let url = script.url.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(fetch(&url, proxy.as_deref()));
                });
                self.running = Some((script, rx));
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
        .map_err(|error| {
            // Only test diagnostics: never print the resource URL or query.
            #[cfg(test)]
            eprintln!("script transport: {:?}", error.without_url());
            #[cfg(not(test))]
            let _ = error;
            anyhow::anyhow!("脚本下载失败，请检查网络、证书或地址")
        })?;
    if !response.status().is_success() {
        bail!("脚本下载失败：HTTP {}", response.status().as_u16());
    }
    if response
        .content_length()
        .is_some_and(|n| n > 4 * 1024 * 1024)
    {
        bail!("脚本超过 4 MiB");
    }
    let mut bytes = Vec::new();
    response
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .context("读取脚本响应失败")?;
    if bytes.len() > 4 * 1024 * 1024 {
        bail!("脚本超过 4 MiB");
    }
    String::from_utf8(bytes).context("脚本不是 UTF-8 文本")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_updates_follow_upstream_toggle_interval_and_skip_local_or_queued_scripts() {
        let mut queue = Downloads::default();
        let scripts = vec![
            Script {
                id: "local".into(),
                ..Default::default()
            },
            Script {
                id: "old".into(),
                url: "https://example.invalid/old.js".into(),
                last_update: 100,
                ..Default::default()
            },
            Script {
                id: "fresh".into(),
                url: "https://example.invalid/fresh.js".into(),
                last_update: 4000,
                ..Default::default()
            },
        ];
        queue
            .enqueue_due(&scripts, &serde_yaml::Value::Null, 5000)
            .unwrap();
        assert!(queue.ids().is_empty());
        let config = serde_yaml::from_str("geo-auto-update: true\ngeo-update-interval: 1").unwrap();
        queue.enqueue_due(&scripts, &config, 5000).unwrap();
        assert_eq!(queue.ids(), vec!["old"]);
        queue.enqueue_due(&scripts, &config, 5000).unwrap();
        assert_eq!(queue.ids(), vec!["old"]);
    }
}
