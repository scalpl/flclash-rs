//! views/resources.dart and providers/actions/geo_resource.dart: what is
//! downloaded and kept up to date: geo files, icon sets, rule sets, scripts.
use crate::ResourceRow;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

/// GeoResource with its file name (constant.dart) and defaultGeoXUrl.
pub struct Geo {
    pub name: &'static str,
    pub key: &'static str,
    pub file: &'static str,
    pub url: &'static str,
}
pub const GEO: [Geo; 4] = [
    Geo {
        name: "MMDB",
        key: "mmdb",
        file: "GEOIP.metadb",
        url: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
    },
    Geo {
        name: "ASN",
        key: "asn",
        file: "ASN.mmdb",
        url: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/GeoLite2-ASN.mmdb",
    },
    Geo {
        name: "GEOIP",
        key: "geoip",
        file: "GEOIP.dat",
        url: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.dat",
    },
    Geo {
        name: "GEOSITE",
        key: "geosite",
        file: "GEOSITE.dat",
        url: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat",
    },
];

pub fn geo(name: &str) -> Option<&'static Geo> {
    files().find(|g| g.name.eq_ignore_ascii_case(name))
}

/// The geo files the core reads: v0.9.6 (enum.dart GeoResource) dropped
/// GEOIP.dat with the Go core, so a Concord core lists MMDB, ASN and GEOSITE.
pub fn files() -> impl Iterator<Item = &'static Geo> {
    let concord = crate::concord_host::executable().is_some();
    GEO.iter().filter(move |geo| !(concord && geo.name == "GEOIP"))
}

/// PatchClashConfig.geoXUrl, kept as the overrides' `geox-url`.
pub fn geo_url(overrides: &serde_yaml::Value, geo: &Geo) -> String {
    overrides["geox-url"][geo.key].as_str().filter(|u| !u.is_empty()).unwrap_or(geo.url).into()
}

/// UpdateGeoUrlFormDialog's validator.
pub fn geo_url_issue(url: &str) -> Option<&'static str> {
    if url.trim().is_empty() {
        return Some("不能为空");
    }
    crate::configuration::validate_url(url.trim()).is_err().then_some("必须为URL")
}

/// TextInputLimits.geoUpdateInterval (six decimal digits).
pub const MAX_GEO_HOURS: u64 = 999_999;

/// _updateInterval's validator.
pub fn interval_issue(hours: &str) -> Option<&'static str> {
    let hours = hours.trim();
    if hours.is_empty() {
        return Some("自动更新间隔不能为空");
    }
    if !hours.bytes().all(|c| c.is_ascii_digit()) {
        return Some("自动更新间隔必须为数字");
    }
    if hours.len() > 6 {
        return Some("自动更新间隔过长");
    }
    match hours.parse::<u64>() {
        Err(_) => Some("自动更新间隔必须为数字"),
        Ok(0) => Some("自动更新间隔必须大于0"),
        Ok(n) if n > MAX_GEO_HOURS => Some("自动更新间隔过长"),
        Ok(_) => None,
    }
}

/// What a finished geo update has to say.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Silent,
    Done(String),
    Failed(crate::banners::Failure),
}

/// GeoResourceAction: the core reports progress by event; only an update the
/// user asked for is announced.
#[derive(Default)]
pub struct GeoUpdates {
    running: HashSet<&'static str>,
    manual: HashMap<&'static str, bool>,
}
impl GeoUpdates {
    pub fn updating(&self, name: &str) -> bool {
        self.running.contains(name)
    }
    pub fn begin(&mut self, geo: &'static Geo, announce: bool) {
        self.manual.insert(geo.name, announce);
        self.running.insert(geo.name);
    }
    /// The core turned the request down.
    pub fn refused(&mut self, geo: &'static Geo) {
        self.manual.remove(geo.name);
        self.running.remove(geo.name);
    }
    pub fn handle(&mut self, data: &Value) -> Outcome {
        let Some(geo) = data["type"].as_str().map(|t| t.replace('-', "")).and_then(|t| geo(&t)) else {
            return Outcome::Silent;
        };
        if data["updating"] == true {
            self.running.insert(geo.name);
            return Outcome::Silent;
        }
        self.running.remove(geo.name);
        let announce = self.manual.remove(geo.name);
        match (announce, data["error"].as_str().filter(|e| !e.is_empty())) {
            (Some(_), Some(error)) => Outcome::Failed(crate::banners::Failure { label: geo.name.into(), message: error.into() }),
            (Some(true), None) if data["skipped"] == true => Outcome::Done(format!("{} 已是最新版本", geo.name)),
            (Some(true), None) => Outcome::Done(format!("{} 已更新", geo.name)),
            _ => Outcome::Silent,
        }
    }
    /// UpdatingScope.core: nothing outlives the core.
    pub fn clear(&mut self) -> bool {
        self.manual.clear();
        !std::mem::take(&mut self.running).is_empty()
    }
}

fn info(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((meta.len(), time))
}

fn row(id: String, title: &str, url: &str, chip: String, time: Option<u64>, updating: bool) -> ResourceRow {
    ResourceRow {
        editable: id.starts_with("geo:"),
        id: id.into(),
        section: "".into(),
        title: title.into(),
        url: url.into(),
        chip: chip.into(),
        detail: time.filter(|t| *t > 0).map_or("未知".into(), crate::rule_sets::ago).into(),
        updating,
    }
}

pub struct Updating<'a> {
    pub geo: &'a GeoUpdates,
    pub icon_sets: Vec<String>,
    pub rule_sets: Vec<String>,
    pub scripts: Vec<String>,
}

/// The page's sections in order; the first row of each names it.
pub fn rows(
    home: &Path,
    overrides: &serde_yaml::Value,
    resources: &crate::configuration::Resources,
    icon_sets: &[crate::icon_sets::IconSet],
    modules: &crate::mitm::manager::View,
    updating: Updating,
) -> Vec<ResourceRow> {
    let sized = |path: &Path| {
        let info = info(path);
        (info.map_or(String::new(), |i| crate::api::bytes(i.0)), info.map(|i| i.1))
    };
    let mut out: Vec<ResourceRow> = Vec::new();
    let mut section = |title: &str, mut rows: Vec<ResourceRow>| {
        if let Some(first) = rows.first_mut() {
            first.section = title.into();
        }
        out.append(&mut rows);
    };
    section(
        "Geo",
        files()
            .map(|geo| {
                let (chip, time) = sized(&home.join(geo.file));
                row(format!("geo:{}", geo.name), geo.name, &geo_url(overrides, geo), chip, time, updating.geo.updating(geo.name))
            })
            .collect(),
    );
    section(
        "图标集",
        icon_sets
            .iter()
            .filter(|s| s.is_remote())
            .map(|s| row(format!("icon-set:{}", s.id), &s.name, &s.url, s.icons.len().to_string(), Some(s.last_update), updating.icon_sets.contains(&s.id)))
            .collect(),
    );
    section(
        "规则集",
        resources
            .rule_providers
            .iter()
            .filter(|p| p.is_remote())
            .map(|p| {
                let (chip, time) = sized(&p.path(home));
                row(format!("app-rules:{}", p.id), &p.label, &p.url, chip, time, updating.rule_sets.contains(&p.id))
            })
            .collect(),
    );
    section(
        "脚本",
        resources
            .scripts
            .iter()
            .filter(|s| !s.url.is_empty())
            .map(|s| row(format!("script:{}", s.id), &s.name, &s.url, crate::api::bytes(s.content.len() as u64), Some(s.last_update), updating.scripts.contains(&s.id)))
            .collect(),
    );
    section(
        "模块",
        modules.modules.iter().filter_map(|module| {
            let url = module.url.as_deref().filter(|url| !url.is_empty())?;
            let last = chrono::DateTime::parse_from_rfc3339(&module.last_update_time)
                .ok().map(|date| date.timestamp().max(0) as u64);
            Some(row(format!("module:{}", module.id), &module.name, url, String::new(), last,
                modules.updating.contains(&module.id)))
        }).collect(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn geo_updates_announce_only_what_was_asked_for() {
        let mut updates = GeoUpdates::default();
        assert_eq!(updates.handle(&json!({"type": "GEOSITE", "updating": true})), Outcome::Silent);
        assert!(updates.updating("GEOSITE"));
        assert_eq!(updates.handle(&json!({"type": "GeoSite", "updating": false, "error": "x"})), Outcome::Silent);
        assert!(!updates.updating("GEOSITE"));
        let mmdb = geo("mmdb").unwrap();
        updates.begin(mmdb, true);
        assert_eq!(updates.handle(&json!({"type": "MMDB", "updating": false})), Outcome::Done("MMDB 已更新".into()));
        updates.begin(mmdb, true);
        assert_eq!(updates.handle(&json!({"type": "MMDB", "updating": false, "skipped": true})), Outcome::Done("MMDB 已是最新版本".into()));
        // updateAll does not announce success, a failure still shows.
        updates.begin(mmdb, false);
        assert_eq!(updates.handle(&json!({"type": "MMDB", "updating": false})), Outcome::Silent);
        updates.begin(mmdb, false);
        assert_eq!(updates.handle(&json!({"type": "MMDB", "updating": false, "error": "404"})), Outcome::Failed(crate::banners::Failure { label: "MMDB".into(), message: "404".into() }));
        updates.begin(mmdb, true);
        assert!(updates.clear() && !updates.updating("MMDB"));
    }

    #[test]
    fn urls_and_intervals_validate_as_the_dialogs() {
        assert_eq!(geo_url_issue(" "), Some("不能为空"));
        assert_eq!(geo_url_issue("geoip.dat"), Some("必须为URL"));
        assert_eq!(geo_url_issue("https://example.invalid/geoip.dat"), None);
        assert_eq!(interval_issue(""), Some("自动更新间隔不能为空"));
        assert_eq!(interval_issue("x"), Some("自动更新间隔必须为数字"));
        assert_eq!(interval_issue("0"), Some("自动更新间隔必须大于0"));
        assert_eq!(interval_issue("12"), None);
        assert_eq!(interval_issue("+1"), Some("自动更新间隔必须为数字"));
        assert_eq!(interval_issue("0000001"), Some("自动更新间隔过长"));
        assert_eq!(interval_issue("999999"), None);
        let saved = serde_yaml::from_str("geox-url: {asn: 'https://example.invalid/asn'}").unwrap();
        assert_eq!(geo_url(&saved, &GEO[1]), "https://example.invalid/asn");
        assert_eq!(geo_url(&saved, &GEO[0]), GEO[0].url);
    }
}
