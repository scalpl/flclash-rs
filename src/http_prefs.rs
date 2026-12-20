//! general.dart's 请求 section: UaItem / views/config/user_agents.dart
//! (patchClashConfig.globalUa, appSetting.userAgents) and
//! appSetting.checkCertificate (common/http.dart:allowBadCertificate).
//!
//! Upstream's `_clashDio` sends `globalState.ua` with every subscription and
//! resource download, and its HttpOverrides let any app request through a bad
//! certificate when checking is off. The app's downloads read both through
//! [`user_agent`] and [`accept_invalid_certs`], which the store installs
//! whenever settings are loaded or saved.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::sync::RwLock;

/// input_limits.dart: TextInputLimits.userAgent.
pub const MAX_LENGTH: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Requests {
    /// patchClashConfig.globalUa; None is 默认 (packageInfo.ua).
    pub global_ua: Option<String>,
    /// appSetting.userAgents.
    pub user_agents: Vec<String>,
    /// appSetting.checkCertificate, default true.
    pub check_certificate: bool,
}

impl Default for Requests {
    fn default() -> Self {
        Self {
            global_ua: None,
            // v0.9.6 lib/models/config.dart defaultUserAgents.
            user_agents: vec!["clash-verge/v2.4.2".into(), "ClashforWindows/0.19.23".into()],
            check_certificate: true,
        }
    }
}

/// common/package.dart:PackageInfoExtension.ua, with this app's name.
pub fn default_ua() -> String {
    format!("flclash-rs/v{} clash-verge Platform/windows", env!("CARGO_PKG_VERSION"))
}

impl Requests {
    /// state.dart:ua — globalUa.takeFirstValid([packageInfo.ua]).
    pub fn ua(&self) -> String {
        self.global_ua.clone().filter(|ua| !ua.trim().is_empty()).unwrap_or_else(default_ua)
    }

    /// _visibleUserAgents: the saved list plus a selected one it lacks.
    pub fn entries(&self) -> Vec<String> {
        let mut entries: Vec<String> = Vec::new();
        for ua in self.user_agents.iter().chain(self.global_ua.iter()) {
            if !entries.contains(ua) {
                entries.push(ua.clone());
            }
        }
        entries
    }

    /// The InputDialog validator: trimmed, not empty, not already listed.
    pub fn checked(&self, value: &str, editing: Option<&str>) -> Result<String> {
        let next = value.trim();
        if next.is_empty() {
            bail!("用户代理不能为空");
        }
        if next.contains(['\r', '\n']) || next.chars().count() > MAX_LENGTH {
            bail!("用户代理须为一行，最多 {MAX_LENGTH} 个字符");
        }
        if Some(next) != editing && self.entries().iter().any(|e| e == next) {
            bail!("用户代理当前已存在");
        }
        Ok(next.to_string())
    }

    pub fn edit(&self, key: &str, value: &str) -> Result<Self> {
        let mut next = self.clone();
        match key {
            "select" => {
                if value.is_empty() {
                    next.global_ua = None;
                } else if self.entries().iter().any(|e| e == value) {
                    next.global_ua = Some(value.to_string());
                } else {
                    bail!("用户代理不存在");
                }
            }
            "add" => {
                let ua = self.checked(value, None)?;
                next.user_agents = self.entries();
                next.user_agents.push(ua);
            }
            "edit" => {
                let (old, new) = value.split_once('\n').unwrap_or((value, ""));
                if !self.entries().iter().any(|e| e == old) {
                    bail!("用户代理不存在");
                }
                let new = self.checked(new, Some(old))?;
                if new == old {
                    return Ok(next);
                }
                next.user_agents = self.entries().into_iter().map(|e| if e == old { new.clone() } else { e }).collect();
                if self.global_ua.as_deref() == Some(old) {
                    next.global_ua = Some(new);
                }
            }
            "delete" => {
                next.user_agents = self.entries().into_iter().filter(|e| e != value).collect();
                if self.global_ua.as_deref() == Some(value) {
                    next.global_ua = None;
                }
            }
            "move" => {
                let (from, to) = value.split_once(' ').unwrap_or((value, ""));
                let (from, to): (usize, usize) = (from.parse()?, to.parse()?);
                let mut entries = self.entries();
                if from >= entries.len() || to >= entries.len() {
                    bail!("无效的位置");
                }
                let item = entries.remove(from);
                entries.insert(to, item);
                next.user_agents = entries;
            }
            "check-certificate" => {
                next.check_certificate = match value {
                    "true" => true,
                    "false" => false,
                    _ => bail!("无效的证书校验设置"),
                };
            }
            _ => bail!("未知的请求设置"),
        }
        Ok(next)
    }

    pub fn validate(&self) -> Result<()> {
        for ua in self.user_agents.iter().chain(self.global_ua.iter()) {
            if ua.trim().is_empty() || ua.contains(['\r', '\n']) || ua.chars().count() > MAX_LENGTH {
                bail!("用户代理无效");
            }
        }
        Ok(())
    }
}

static CURRENT: RwLock<Option<(String, bool)>> = RwLock::new(None);

pub fn install(requests: &Requests) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some((requests.ua(), requests.check_certificate));
    }
}

/// The User-Agent of subscription and resource downloads.
pub fn user_agent() -> String {
    CURRENT.read().ok().and_then(|c| c.as_ref().map(|c| c.0.clone())).unwrap_or_else(default_ua)
}

/// allowBadCertificate: true when 校验 TLS 证书 is off.
pub fn accept_invalid_certs() -> bool {
    CURRENT.read().ok().and_then(|c| c.as_ref().map(|c| !c.1)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selected_agent_is_listed_edited_and_deleted_as_upstream() {
        let r = Requests::default();
        assert_eq!(r.ua(), default_ua());
        assert!(r.ua().contains("clash-verge"));
        assert_eq!(r.user_agents, ["clash-verge/v2.4.2", "ClashforWindows/0.19.23"]);
        assert_eq!(serde_json::from_str::<Requests>("{}").unwrap(), r);
        let r = r.edit("delete", "clash-verge/v2.4.2").unwrap().edit("delete", "ClashforWindows/0.19.23").unwrap();
        let r: Requests = serde_json::from_slice(&serde_json::to_vec(&r).unwrap()).unwrap();
        assert!(r.user_agents.is_empty());
        let r = r.edit("add", "  clash.meta  ").unwrap().edit("add", "mihomo").unwrap();
        assert_eq!(r.user_agents, ["clash.meta", "mihomo"]);
        assert!(r.edit("add", "mihomo").is_err());
        assert!(r.edit("add", " ").is_err());
        let r = r.edit("select", "mihomo").unwrap();
        assert_eq!(r.ua(), "mihomo");
        // Editing the selected one keeps it selected under its new text.
        let r = r.edit("edit", "mihomo\nmihomo/1.19").unwrap();
        assert_eq!(r.global_ua.as_deref(), Some("mihomo/1.19"));
        assert_eq!(r.user_agents, ["clash.meta", "mihomo/1.19"]);
        assert!(r.edit("edit", "clash.meta\nmihomo/1.19").is_err());
        let r = r.edit("move", "1 0").unwrap();
        assert_eq!(r.user_agents, ["mihomo/1.19", "clash.meta"]);
        // Deleting the selected one falls back to 默认.
        let r = r.edit("delete", "mihomo/1.19").unwrap();
        assert_eq!(r.global_ua, None);
        assert_eq!(r.user_agents, ["clash.meta"]);
        assert!(r.edit("select", "missing").is_err());
    }

    #[test]
    fn a_selected_agent_missing_from_the_list_is_still_shown() {
        let r = Requests { global_ua: Some("x".into()), user_agents: vec!["a".into()], check_certificate: true };
        assert_eq!(r.entries(), ["a", "x"]);
        let r: Requests = serde_json::from_str("{}").unwrap();
        assert!(r.check_certificate);
        assert!(!Requests::default().edit("check-certificate", "false").unwrap().check_certificate);
    }
}
