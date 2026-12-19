//! Icon sets and recent icons, ported from FlClash be847366
//! `lib/models/common.dart` (IconSet, IconSetIcon, parseIconSet,
//! matchIconNames, rankIconMatches), `lib/providers/actions/icon_sets.dart`
//! (importUrl / importContent / sync / _nameOf), `lib/database/icons.dart`
//! (IconRecordsDao: 1000 most recent group icons) and
//! `lib/views/profiles/custom/icon.dart` (the picker's sources).
//!
//! Adaptation: upstream keeps both tables in SQLite; here they live in
//! `icon-sets.json` beside the settings, so the large icon lists are not
//! rewritten with every settings save.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

pub const FILE: &str = "icon-sets.json";
/// IconRecordsDao.maxCapacity.
pub const MAX_RECORDS: usize = 1000;
/// rankIconMatches' limit.
pub const RECOMMENDED: usize = 24;
/// An icon set document is JSON text; anything larger is not one.
pub const MAX_DOCUMENT: usize = 8 << 20;
/// TextInputLimits.name.
pub const NAME_LIMIT: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Icon {
    pub name: String,
    pub url: String,
}

impl Icon {
    /// IconSetIconExt.label: the stem with underscores as spaces.
    pub fn label(&self) -> String {
        crate::rule_sets::file_stem(&self.name).replace('_', " ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IconSet {
    pub id: String,
    pub name: String,
    /// Empty for a set imported from a file.
    pub url: String,
    pub icons: Arc<Vec<Icon>>,
    pub last_update: u64,
}

impl IconSet {
    pub fn is_remote(&self) -> bool {
        !self.url.is_empty()
    }
    pub fn cover(&self) -> &str {
        self.icons.first().map(|i| i.url.as_str()).unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub url: String,
    pub last_accessed: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IconSets {
    pub sets: Vec<IconSet>,
    /// Most recent first.
    pub records: Vec<Record>,
}

fn http_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty()))
}

/// string.dart urlFileName: the last non-empty path segment, decoded.
pub fn url_file_name(url: &str) -> String {
    let segment = url::Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().and_then(|s| s.filter(|s| !s.is_empty()).last().map(str::to_owned)))
        .unwrap_or_default();
    percent_encoding::percent_decode_str(&segment).decode_utf8_lossy().into_owned()
}

/// parseIconSet: the gallery format Quantumult X and Loon subscribe to,
/// `{"name": ..., "icons": [{"name": ..., "url": ...}]}`. Items without an
/// http(s) url, and repeated urls, are skipped.
pub fn parse(content: &str) -> Result<(String, Vec<Icon>)> {
    let invalid = || anyhow::anyhow!("不是有效的图标集");
    let document: serde_json::Value = serde_json::from_str(content.trim_start_matches('\u{feff}')).map_err(|_| invalid())?;
    let items = document.get("icons").and_then(|i| i.as_array()).ok_or_else(invalid)?;
    let mut seen = std::collections::HashSet::new();
    let mut icons = Vec::new();
    for item in items {
        let Some(url) = item.get("url").and_then(|u| u.as_str()) else { continue };
        if !http_url(url) || !seen.insert(url.to_string()) {
            continue;
        }
        let name = item.get("name").and_then(|n| n.as_str()).map(str::trim).filter(|n| !n.is_empty());
        icons.push(Icon { name: name.map(str::to_owned).unwrap_or_else(|| url_file_name(url)), url: url.into() });
    }
    if icons.is_empty() {
        return Err(invalid());
    }
    let name = document.get("name").and_then(|n| n.as_str()).unwrap_or("").trim().to_string();
    Ok((name, icons))
}

/// IconSetsAction._nameOf.
pub fn name_of(name: &str, parsed: &str, fallback: &str) -> String {
    [name, parsed, fallback]
        .iter()
        .map(|c| c.trim())
        .find(|c| !c.is_empty())
        .unwrap_or("图标集")
        .to_string()
}

fn compact(value: &str) -> String {
    value.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
}

/// matchIconNames: (index, score, compact length). English only: a name
/// with no Latin letters or digits matches nothing.
pub fn match_names<'a>(names: impl IntoIterator<Item = &'a str>, target: &str) -> Vec<(usize, u8, usize)> {
    let target = compact(target);
    if target.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let name = compact(crate::rule_sets::file_stem(name));
        if name.is_empty() {
            continue;
        }
        let score = if name == target {
            3
        } else if name.len() >= 3 && target.contains(&name) {
            2
        } else if target.len() >= 3 && name.contains(&target) {
            1
        } else {
            0
        };
        if score > 0 {
            matches.push((index, score, name.len()));
        }
    }
    matches
}

/// rankIconMatches: the first match of each url in the order given, then
/// higher score and shorter name first (a stable sort).
pub fn rank(matches: Vec<(Icon, u8, usize)>, limit: usize) -> Vec<Icon> {
    let mut seen = std::collections::HashSet::new();
    let mut scored: Vec<_> = matches.into_iter().filter(|m| seen.insert(m.0.url.clone())).collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    scored.into_iter().take(limit).map(|m| m.0).collect()
}

/// `_recordIcon`: a recent icon is named by its url's file name.
pub fn record_icon(url: &str) -> Icon {
    Icon { name: if url.starts_with("data:") { String::new() } else { url_file_name(url) }, url: url.into() }
}

/// One source of the picker: the recommended icons, or a set.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// "recommended" or a set id.
    pub key: String,
    pub label: String,
    pub icons: Vec<Icon>,
    pub recommended: bool,
}

pub const RECOMMENDED_KEY: &str = "recommended";

fn scored(icons: &[Icon], group: &str) -> Vec<(Icon, u8, usize)> {
    match_names(icons.iter().map(|i| i.name.as_str()), group)
        .into_iter()
        .map(|(i, score, len)| (icons[i].clone(), score, len))
        .collect()
}

impl IconSets {
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let target = dir.join(FILE);
        let tmp = target.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        if let Err(error) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(error.into());
        }
        Ok(())
    }

    pub fn find(&self, id: &str) -> Result<&IconSet> {
        self.sets.iter().find(|s| s.id == id).context("图标集已不存在")
    }

    /// IconSets.put: a known id is replaced in place, a new one goes last.
    pub fn put(&mut self, set: IconSet) {
        match self.sets.iter_mut().find(|s| s.id == set.id) {
            Some(slot) => *slot = set,
            None => self.sets.push(set),
        }
    }

    /// IconRecordsDao.put: most recent first, capped.
    pub fn record(&mut self, url: &str, now: u64) {
        let url = url.trim();
        if url.is_empty() {
            return;
        }
        self.records.retain(|r| r.url != url);
        self.records.insert(0, Record { url: url.into(), last_accessed: now });
        self.records.truncate(MAX_RECORDS);
    }

    /// A restored backup's sets join the held ones: a remote set already
    /// held under its url is kept as is, any other takes a fresh id; recent
    /// icons merge by time.
    pub fn merge(&mut self, restored: IconSets) {
        for mut set in restored.sets {
            if set.is_remote() && self.sets.iter().any(|s| s.url == set.url) {
                continue;
            }
            set.id = crate::configuration::fresh_id();
            self.sets.push(set);
        }
        for record in restored.records {
            if !self.records.iter().any(|r| r.url == record.url) {
                self.records.push(record);
            }
        }
        self.records.sort_by(|a, b| b.last_accessed.cmp(&a.last_accessed));
        self.records.truncate(MAX_RECORDS);
    }

    /// _IconPickerViewState._sourcesOf: the recommended icons (set matches
    /// and recent matches ranked, then the other recent icons), then each
    /// non-empty set.
    pub fn sources(&self, group: &str) -> Vec<Source> {
        let recent: Vec<Icon> = self.records.iter().map(|r| record_icon(&r.url)).collect();
        let mut matches = Vec::new();
        for set in &self.sets {
            matches.extend(scored(&set.icons, group));
        }
        matches.extend(scored(&recent, group));
        let recommended = rank(matches, RECOMMENDED);
        let mut urls: std::collections::HashSet<String> = recommended.iter().map(|i| i.url.clone()).collect();
        let mut suggested = recommended;
        suggested.extend(recent.into_iter().filter(|i| urls.insert(i.url.clone())));
        let mut sources = Vec::new();
        if !suggested.is_empty() {
            sources.push(Source { key: RECOMMENDED_KEY.into(), label: "推荐".into(), icons: suggested, recommended: true });
        }
        for set in self.sets.iter().filter(|s| !s.icons.is_empty()) {
            sources.push(Source { key: set.id.clone(), label: set.name.clone(), icons: set.icons.as_ref().clone(), recommended: false });
        }
        sources
    }

    /// _CurrentIcon._describe: (title, subtitle).
    pub fn describe(&self, src: &str) -> (String, String) {
        for set in &self.sets {
            if let Some(icon) = set.icons.iter().find(|i| i.url == src) {
                return (icon.label(), set.name.clone());
            }
        }
        if src.starts_with("data:") {
            return ("本地图片".into(), String::new());
        }
        let stem = crate::rule_sets::file_stem(&url_file_name(src)).to_string();
        let host = url::Url::parse(src).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
        (if stem.is_empty() { src.to_string() } else { stem }, host)
    }
}

/// The picker's label for an icon (_iconLabel).
pub fn tile_label(icon: &Icon) -> String {
    if icon.name.is_empty() {
        "本地图片".into()
    } else {
        icon.label()
    }
}

/// search.dart SearchQuery over the label: every whitespace-separated
/// term appears, case-insensitively.
pub fn matches_query(icon: &Icon, query: &str) -> bool {
    let query = query.to_lowercase();
    let label = tile_label(icon).to_lowercase();
    query.split_whitespace().all(|term| label.contains(term))
}

/// The name check of the options dialog.
pub fn name_issue(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some("名称不能为空".into());
    }
    if name.encode_utf16().count() > NAME_LIMIT {
        return Some(format!("名称长度不能超过 {NAME_LIMIT}"));
    }
    None
}

/// Downloads an icon set document through the app's proxy.
pub fn download(url: &str, proxy: Option<&str>) -> Result<String> {
    use std::io::Read;
    let mut client = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs());
    if let Some(proxy) = proxy {
        client = client.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = client.build()?.get(url).send().map_err(crate::network_error::transport)?;
    if !response.status().is_success() {
        return Err(crate::network_error::status(response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    response.take(MAX_DOCUMENT as u64 + 1).read_to_end(&mut bytes).context("读取图标集失败")?;
    if bytes.len() > MAX_DOCUMENT {
        bail!("图标集超过 8 MiB");
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A download in flight: importing a new url, or syncing a held set.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Import { url: String, name: String },
    /// The set as edited (perhaps a new url or name).
    Sync(IconSet),
}

impl Job {
    fn url(&self) -> &str {
        match self {
            Job::Import { url, .. } => url,
            Job::Sync(set) => &set.url,
        }
    }
    /// The id this job updates ("" for a new import).
    pub fn id(&self) -> &str {
        match self {
            Job::Import { .. } => "",
            Job::Sync(set) => &set.id,
        }
    }
}

/// One download at a time, the rest queued (loadingRun per set).
#[derive(Default)]
pub struct Jobs {
    queued: std::collections::VecDeque<Job>,
    running: Option<(Job, std::sync::mpsc::Receiver<Result<String>>)>,
}

impl Jobs {
    pub fn active(&self) -> bool {
        self.running.is_some() || !self.queued.is_empty()
    }
    /// The set ids being synced, for the rows' progress.
    pub fn ids(&self) -> Vec<String> {
        self.queued.iter().chain(self.running.iter().map(|r| &r.0)).map(|j| j.id().to_string()).filter(|i| !i.is_empty()).collect()
    }
    pub fn enqueue(&mut self, job: Job) {
        let same = |j: &Job| j == &job || (!job.id().is_empty() && j.id() == job.id());
        if self.running.as_ref().is_some_and(|(active, _)| active == &job) || self.queued.iter().any(same) {
            return;
        }
        self.queued.push_back(job);
    }
    pub fn tick(&mut self, proxy: Option<String>) -> Option<(Job, Result<String>)> {
        let done = self.running.as_ref().and_then(|(_, rx)| match rx.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("图标集下载中断"))),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
        });
        let completed = done.map(|result| (self.running.take().unwrap().0, result));
        if self.running.is_none() {
            if let Some(job) = self.queued.pop_front() {
                let (tx, rx) = std::sync::mpsc::channel();
                let url = job.url().to_string();
                std::thread::spawn(move || {
                    let _ = tx.send(download(&url, proxy.as_deref()));
                });
                self.running = Some((job, rx));
            }
        }
        completed
    }
}

/// A finished download applied to the held sets (importUrl / sync):
/// returns the name of the set written, or the error to show.
pub fn apply(sets: &mut IconSets, job: Job, content: &str, now: u64) -> Result<String> {
    let (parsed_name, icons) = parse(content)?;
    match job {
        Job::Import { url, name } => {
            if let Some(existing) = sets.sets.iter_mut().find(|s| s.url == url) {
                if !name.trim().is_empty() {
                    existing.name = name.trim().into();
                }
                existing.icons = Arc::new(icons);
                existing.last_update = now;
                return Ok(existing.name.clone());
            }
            let set = IconSet {
                id: crate::configuration::fresh_id(),
                name: name_of(&name, &parsed_name, &crate::rule_sets::url_stem(&url)),
                url,
                icons: Arc::new(icons),
                last_update: now,
            };
            let name = set.name.clone();
            sets.sets.push(set);
            Ok(name)
        }
        // sync: a set deleted or moved to another url meanwhile is left alone.
        Job::Sync(edited) => {
            let Some(held) = sets.sets.iter_mut().find(|s| s.id == edited.id) else {
                bail!("图标集已不存在");
            };
            held.name = edited.name.clone();
            held.url = edited.url.clone();
            held.icons = Arc::new(icons);
            held.last_update = now;
            Ok(held.name.clone())
        }
    }
}

/// importContent: a set read from a file.
pub fn import_content(sets: &mut IconSets, file_name: &str, content: &str, now: u64) -> Result<String> {
    let (parsed_name, icons) = parse(content)?;
    let set = IconSet {
        id: crate::configuration::fresh_id(),
        name: name_of("", &parsed_name, crate::rule_sets::file_stem(file_name)),
        url: String::new(),
        icons: Arc::new(icons),
        last_update: now,
    };
    let name = set.name.clone();
    sets.sets.push(set);
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(name: &str, url: &str) -> Icon {
        Icon { name: name.into(), url: url.into() }
    }

    #[test]
    fn parse_follows_parse_icon_set() {
        let (name, icons) = parse(
            r#"{"name":" Qure ","icons":[
                {"name":"Hong_Kong.png","url":"https://e.test/a/Hong_Kong.png"},
                {"url":"https://e.test/b/Japan%20Flag.png"},
                {"name":"dup","url":"https://e.test/a/Hong_Kong.png"},
                {"name":"ftp","url":"ftp://e.test/x.png"},
                {"name":"bad"},
                "text"
            ]}"#,
        )
        .unwrap();
        assert_eq!(name, "Qure");
        assert_eq!(icons, [icon("Hong_Kong.png", "https://e.test/a/Hong_Kong.png"), icon("Japan Flag.png", "https://e.test/b/Japan%20Flag.png")]);
        assert_eq!(icons[0].label(), "Hong Kong");
        assert!(matches_query(&icons[0], " kong  HONG "));
        assert!(!matches_query(&icons[0], "kong japan"));
        assert!(matches_query(&icons[0], "  "));
        assert!(parse("{}").is_err());
        assert!(parse(r#"{"icons":[{"url":"x"}]}"#).is_err());
        assert!(parse("not json").is_err());
    }

    #[test]
    fn names_fall_back_like_name_of() {
        assert_eq!(name_of(" ", "", "qure"), "qure");
        assert_eq!(name_of("Mine", "Qure", "x"), "Mine");
        assert_eq!(name_of("", "", ""), "图标集");
    }

    #[test]
    fn matching_and_ranking_follow_match_icon_names() {
        let names = ["Hong_Kong.png", "HK.png", "Kong.png", "Netflix.png", "香港.png", "Netflix_Letter.png"];
        let matches = match_names(names, "Hong Kong");
        assert_eq!(matches, [(0, 3, 8), (2, 2, 4)]);
        assert_eq!(match_names(names, "Netflix"), [(3, 3, 7), (5, 1, 13)]);
        assert!(match_names(names, "香港").is_empty());
        let icons: Vec<Icon> = names.iter().map(|n| icon(n, &format!("https://e.test/{n}"))).collect();
        let ranked = rank(scored(&icons, "Netflix").into_iter().chain(scored(&icons, "Netflix")).collect(), 24);
        assert_eq!(ranked.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Netflix.png", "Netflix_Letter.png"]);
    }

    #[test]
    fn sources_put_recommended_first_then_sets() {
        let mut sets = IconSets::default();
        sets.sets.push(IconSet { id: "1".into(), name: "Qure".into(), url: String::new(), icons: Arc::new(vec![icon("Apple.png", "https://e.test/Apple.png"), icon("Netflix.png", "https://e.test/Netflix.png")]), last_update: 0 });
        sets.sets.push(IconSet { id: "2".into(), name: "Empty".into(), ..Default::default() });
        sets.record("https://r.test/old.png", 1);
        sets.record("https://r.test/netflix-red.png", 2);
        let sources = sets.sources("Netflix");
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].key, RECOMMENDED_KEY);
        let urls: Vec<_> = sources[0].icons.iter().map(|i| i.url.as_str()).collect();
        assert_eq!(urls, ["https://e.test/Netflix.png", "https://r.test/netflix-red.png", "https://r.test/old.png"]);
        assert_eq!(sources[1].label, "Qure");
        assert_eq!(sets.describe("https://e.test/Apple.png"), ("Apple".into(), "Qure".into()));
        assert_eq!(sets.describe("https://x.test/p/Cat_Icon.svg"), ("Cat_Icon".into(), "x.test".into()));
        assert_eq!(sets.describe("data:image/png;base64,AA"), ("本地图片".into(), String::new()));
    }

    #[test]
    fn records_keep_the_most_recent_thousand() {
        let mut sets = IconSets::default();
        for i in 0..1005 {
            sets.record(&format!("https://e.test/{i}.png"), i);
        }
        sets.record("https://e.test/3.png", 2000);
        assert_eq!(sets.records.len(), MAX_RECORDS);
        assert_eq!(sets.records[0].url, "https://e.test/3.png");
        assert_eq!(sets.records.iter().filter(|r| r.url == "https://e.test/3.png").count(), 1);
    }

    #[test]
    fn an_active_sync_is_not_queued_again_by_update_all() {
        let set = IconSet { id: "1".into(), url: "https://example.invalid/a".into(), ..Default::default() };
        let mut jobs = Jobs::default();
        let (_send, receive) = std::sync::mpsc::channel();
        jobs.running = Some((Job::Sync(set.clone()), receive));
        jobs.enqueue(Job::Sync(set.clone()));
        assert!(jobs.queued.is_empty());
        jobs.enqueue(Job::Sync(IconSet { url: "https://example.invalid/b".into(), ..set }));
        assert_eq!(jobs.queued.len(), 1);
    }

    #[test]
    fn downloads_import_then_sync_and_reuse_the_url() {
        let mut sets = IconSets::default();
        let doc = r#"{"name":"Remote","icons":[{"name":"A.png","url":"https://e.test/A.png"}]}"#;
        let url = "https://e.test/sets/qure.json".to_string();
        assert_eq!(apply(&mut sets, Job::Import { url: url.clone(), name: String::new() }, doc, 1).unwrap(), "Remote");
        assert_eq!(apply(&mut sets, Job::Import { url: url.clone(), name: "Mine".into() }, doc, 2).unwrap(), "Mine");
        assert_eq!(sets.sets.len(), 1);
        let mut edited = sets.sets[0].clone();
        edited.url = "https://e.test/sets/other.json".into();
        apply(&mut sets, Job::Sync(edited.clone()), r#"{"icons":[{"url":"https://e.test/B.png"},{"url":"https://e.test/C.png"}]}"#, 3).unwrap();
        assert_eq!(sets.sets[0].icons.len(), 2);
        assert_eq!(sets.sets[0].url, edited.url);
        sets.sets.clear();
        assert!(apply(&mut sets, Job::Sync(edited), doc, 4).is_err());
        assert_eq!(import_content(&mut sets, "local.json", r#"{"icons":[{"url":"https://e.test/A.png"}]}"#, 5).unwrap(), "local");
        assert!(!sets.sets[0].is_remote());
    }

    #[test]
    fn a_restore_merges_sets_and_records() {
        let mut held = IconSets::default();
        held.sets.push(IconSet { id: "1".into(), name: "Qure".into(), url: "https://e.test/q.json".into(), ..Default::default() });
        held.record("https://e.test/a.png", 5);
        let mut restored = IconSets::default();
        restored.sets.push(IconSet { id: "1".into(), name: "Qure (old)".into(), url: "https://e.test/q.json".into(), ..Default::default() });
        restored.sets.push(IconSet { id: "1".into(), name: "Local".into(), ..Default::default() });
        restored.record("https://e.test/b.png", 9);
        restored.record("https://e.test/a.png", 1);
        held.merge(restored);
        assert_eq!(held.sets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Qure", "Local"]);
        assert_ne!(held.sets[1].id, "1");
        assert_eq!(held.records.iter().map(|r| r.url.as_str()).collect::<Vec<_>>(), ["https://e.test/b.png", "https://e.test/a.png"]);
    }

    #[test]
    fn the_file_round_trips() {
        let dir = std::env::temp_dir().join(format!("flclash-icon-sets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut sets = IconSets::default();
        import_content(&mut sets, "a.json", r#"{"icons":[{"url":"https://e.test/A.png"}]}"#, 1).unwrap();
        sets.record("https://e.test/A.png", 1);
        sets.save(&dir).unwrap();
        assert_eq!(IconSets::load(&dir), sets);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_loopback_download_reads_the_document() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let body = r#"{"icons":[{"url":"https://e.test/A.png"}]}"#;
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let text = download(&format!("http://127.0.0.1:{port}/set.json"), None).unwrap();
        server.join().unwrap();
        assert_eq!(parse(&text).unwrap().1.len(), 1);
    }
}
