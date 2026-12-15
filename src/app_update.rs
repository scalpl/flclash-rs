//! FlClash common/request.dart checkForUpdate, common/release_version.dart,
//! common/package.dart parseReleaseBody and common/changelog.dart, asking
//! this project's Gitea instead of GitHub; and common/app_update.dart,
//! common/release_asset.dart and request.dart downloadVerifiedRelease, which
//! replace a build the installer put in place. A release without a checksums
//! file still counts here: a portable build only opens its page.
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value as Json;
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as Order};
use std::time::Duration;

pub const SITE: &str = "https://git.eula.uk";
pub const REPOSITORY: &str = "scalp/flclash-rs";
/// Gitea answers at most MAX_RESPONSE_ITEMS (50 by default) a page.
const PER_PAGE: usize = 50;
const PAGES: usize = 10;

/// `+M` rebuilds a prerelease: it only breaks a precedence tie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<String>,
    pub build: u64,
}

impl ReleaseVersion {
    pub fn parse(tag: &str) -> Option<Self> {
        let text = tag.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (text, build) = match text.split_once('+') {
            Some((rest, build)) if !build.is_empty() && build.bytes().all(|b| b.is_ascii_digit()) => (rest, build.parse().ok()?),
            Some(_) => return None,
            None => (text, 0),
        };
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let numbers: Vec<_> = core.split('.').collect();
        if numbers.len() != 3 || numbers.iter().any(|n| n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let prerelease = match pre {
            Some(pre) => {
                let ids: Vec<String> = pre.split('.').map(str::to_string).collect();
                if ids.iter().any(|id| id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
                    return None;
                }
                ids
            }
            None => Vec::new(),
        };
        Some(Self { major: numbers[0].parse().ok()?, minor: numbers[1].parse().ok()?, patch: numbers[2].parse().ok()?, prerelease, build })
    }

    /// release_asset.dart ReleaseLine: an `-rs` prerelease belongs to upstream's
    /// other line; this program follows the main one.
    fn main_line(&self) -> bool {
        self.prerelease.first().map(String::as_str) != Some("rs")
    }

    fn precedence(&self, other: &Self) -> Ordering {
        let core = (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != Ordering::Equal {
            return core;
        }
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        for (a, b) in self.prerelease.iter().zip(&other.prerelease) {
            let order = match (a.parse::<u128>(), b.parse::<u128>()) {
                (Ok(x), Ok(y)) if a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()) => x.cmp(&y),
                _ if a.bytes().all(|c| c.is_ascii_digit()) => Ordering::Less,
                _ if b.bytes().all(|c| c.is_ascii_digit()) => Ordering::Greater,
                _ => a.cmp(b),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        self.prerelease.len().cmp(&other.prerelease.len())
    }
}

impl PartialOrd for ReleaseVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ReleaseVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.precedence(other).then(self.build.cmp(&other.build))
    }
}

/// app_update.dart installedReleaseVersion: the tag a release build was
/// made from, else the package version.
pub fn installed() -> ReleaseVersion {
    option_env!("RELEASE_TAG")
        .and_then(ReleaseVersion::parse)
        .or_else(|| ReleaseVersion::parse(env!("CARGO_PKG_VERSION")))
        .unwrap_or(ReleaseVersion { major: 0, minor: 0, patch: 0, prerelease: Vec::new(), build: 0 })
}

/// release_version.dart releaseTagsNewestFirst for the main line.
pub fn tags_newest_first<'a>(tags: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut versions: Vec<_> = tags
        .into_iter()
        .filter_map(|tag| ReleaseVersion::parse(tag).filter(ReleaseVersion::main_line).map(|v| (tag.to_string(), v)))
        .collect();
    versions.sort_by(|a, b| b.1.cmp(&a.1));
    versions.into_iter().map(|(tag, _)| tag).collect()
}

/// request.dart releaseTagsOfFeed: the tag after `/tag/` in each link.
pub fn feed_tags(feed: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let mut rest = feed;
    while let Some(at) = rest.find("<link") {
        rest = &rest[at + 5..];
        let element = &rest[..rest.find('>').unwrap_or(rest.len())];
        let Some(start) = element.find("href=\"") else { continue };
        let href = &element[start + 6..];
        let href = &href[..href.find('"').unwrap_or(href.len())];
        if let Some(tag) = tag_of(href) {
            tags.push(tag);
        }
    }
    tags
}

fn tag_of(link: &str) -> Option<String> {
    let path = url::Url::parse(link).ok()?;
    let segments: Vec<_> = path.path_segments()?.collect();
    let at = segments.iter().position(|s| *s == "tag")?;
    segments.get(at + 1).filter(|s| !s.is_empty()).map(|s| percent_decode(s))
}

fn percent_decode(text: &str) -> String {
    url::form_urlencoded::parse(format!("t={text}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| text.into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub body: Option<String>,
}

const NOTES_BEGIN: &str = "<!-- flclash:changelog:begin -->";
const NOTES_END: &str = "<!-- flclash:changelog:end -->";
const CHANGELOG_JSON: &str = "<!-- flclash:changelog:json";

/// package.dart parseReleaseBody: the `- ` lines between the markers.
pub fn release_items(body: &str) -> Vec<String> {
    let scoped = match body.find(NOTES_BEGIN) {
        Some(begin) => {
            let start = begin + NOTES_BEGIN.len();
            match body[start..].find(NOTES_END) {
                Some(end) => &body[start..start + end],
                None => &body[start..],
            }
        }
        None => body,
    };
    scoped
        .lines()
        .filter_map(|line| line.trim_start_matches([' ', '\t']).strip_prefix('-'))
        .filter(|rest| rest.starts_with([' ', '\t']))
        .map(|rest| rest.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// changelog.dart parseReleaseChangelog (schema 2): the first version's
/// groups in upstream's order, each with its title.
pub fn changelog_groups(body: &str) -> Option<Vec<(String, Vec<String>)>> {
    let start = body.find(CHANGELOG_JSON)? + CHANGELOG_JSON.len();
    let end = body[start..].find("-->")?;
    let json: Json = serde_json::from_str(&body[start..start + end]).ok()?;
    if json.get("schemaVersion").and_then(Json::as_i64) != Some(2) {
        return None;
    }
    let version = json.get("versions")?.as_array()?.first()?;
    let mut groups = Vec::new();
    for group in version.get("groups").and_then(Json::as_array).into_iter().flatten() {
        let title = match group.get("type").and_then(Json::as_str) {
            Some("breaking") => "重大变更",
            Some("feat") => "新功能",
            Some("fix") => "问题修复",
            Some("perf") => "性能优化",
            Some("revert") => "已回滚",
            _ => continue,
        };
        let entries: Vec<String> = group
            .get("entries")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(|e| e.get("text").and_then(Json::as_str))
            .map(str::to_string)
            .collect();
        if !entries.is_empty() {
            groups.push((title.to_string(), entries));
        }
    }
    Some(groups)
}

/// common.dart _releaseSpan: the tag, then the changelog's groups or the
/// body's list.
pub fn release_text(release: &Release) -> String {
    let body = release.body.as_deref().unwrap_or_default();
    let mut text = release.tag.clone();
    match changelog_groups(body) {
        Some(groups) => {
            for (title, entries) in groups {
                text.push_str(&format!("\n\n{title}"));
                for entry in entries {
                    text.push_str(&format!("\n• {entry}"));
                }
            }
        }
        None => {
            let items = release_items(body);
            if !items.is_empty() {
                text.push('\n');
            }
            for item in items {
                text.push_str(&format!("\n- {item}"));
            }
        }
    }
    text
}

pub fn release_page(site: &str, tag: &str) -> String {
    let mut url = url::Url::parse(site).expect("site URL");
    url.path_segments_mut().expect("site URL").extend(REPOSITORY.split('/')).extend(["releases", "tag", tag]);
    url.to_string()
}

fn client(redirects: bool) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(if redirects { reqwest::redirect::Policy::limited(5) } else { reqwest::redirect::Policy::none() })
        .user_agent(crate::http_prefs::user_agent())
        .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs())
        .build()?)
}

fn api(site: &str, path: &str) -> String {
    format!("{}/api/v1/repos/{REPOSITORY}/{path}", site.trim_end_matches('/'))
}

fn release_of(json: &Json) -> Option<Release> {
    Some(Release {
        tag: json.get("tag_name")?.as_str()?.to_string(),
        body: json.get("body").and_then(Json::as_str).map(str::to_string),
    })
}

/// request.dart latestRelease: the API, else the release page's redirect.
pub fn latest_release(site: &str) -> Result<Release> {
    let api_result = (|| -> Result<Release> {
        let json: Json = client(true)?.get(api(site, "releases/latest")).send()?.error_for_status()?.json()?;
        release_of(&json).context("发布信息没有版本标签")
    })();
    if let Ok(release) = api_result {
        return Ok(release);
    }
    let response = client(false)?
        .get(format!("{}/{REPOSITORY}/releases/latest", site.trim_end_matches('/')))
        .send().map_err(crate::network_error::transport)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("还没有发布版本");
    }
    if response.status().is_client_error() || response.status().is_server_error() {
        return Err(crate::network_error::status(response.status().as_u16()));
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .context("最新发布没有跳转地址")?;
    let location = url::Url::parse(site)?.join(location)?;
    let tag = tag_of(location.as_str()).context("跳转地址中没有版本标签")?;
    Ok(Release { tag, body: None })
}

/// request.dart newestOfAllReleases: the list (prereleases included), else
/// the releases feed.
pub fn newest_of_all(site: &str) -> Result<Release> {
    let listed = (|| -> Result<Option<Release>> {
        let client = client(true)?;
        for page in 1..=PAGES {
            let json: Json = client
                .get(api(site, "releases"))
                .query(&[("limit", PER_PAGE), ("page", page)])
                .send()?
                .error_for_status()?
                .json()?;
            let list = json.as_array().context("发布列表格式无效")?;
            let releases: Vec<Release> = list
                .iter()
                .filter(|r| r.get("draft").and_then(Json::as_bool) == Some(false))
                .filter_map(release_of)
                .collect();
            if let Some(tag) = tags_newest_first(releases.iter().map(|r| r.tag.as_str())).into_iter().next() {
                return Ok(releases.into_iter().find(|r| r.tag == tag));
            }
            if list.len() < PER_PAGE {
                break;
            }
        }
        Ok(None)
    })();
    match listed {
        Ok(Some(release)) => return Ok(release),
        Ok(None) => bail!("还没有发布版本"),
        Err(_) => {}
    }
    let feed = client(true)?
        .get(format!("{}/{REPOSITORY}/releases.atom", site.trim_end_matches('/')))
        .send()
        .and_then(|response| response.error_for_status())
        .and_then(|response| response.text())
        .map_err(crate::network_error::transport)?;
    let tags = feed_tags(&feed);
    let tag = tags_newest_first(tags.iter().map(String::as_str)).into_iter().next().context("还没有发布版本")?;
    Ok(Release { tag, body: None })
}

/// request.dart newestRelease.
pub fn newest(site: &str, channel: &str) -> Result<Release> {
    if channel == "pre" { newest_of_all(site) } else { latest_release(site) }
}

/// request.dart checkForUpdate: None when this build is current.
pub fn check(site: &str, channel: &str, installed: &ReleaseVersion) -> Result<Option<Release>> {
    let release = newest(site, channel)?;
    Ok(ReleaseVersion::parse(&release.tag).filter(|remote| remote > installed).map(|_| release))
}

/// app_update.dart isInstalledWindowsBuild: Inno Setup writes unins000.exe
/// beside the program; the portable zip has none.
pub fn is_installed(executable: &Path) -> bool {
    executable.parent().is_some_and(|dir| dir.join("unins000.exe").is_file())
}

/// app_update.dart selfUpdateAsset: whether the updater can replace this build.
pub fn replaceable() -> bool {
    cfg!(all(windows, target_arch = "x86_64")) && std::env::current_exe().is_ok_and(|exe| is_installed(&exe))
}

const FILE_PREFIX: &str = "FlClash-RS";

/// release_asset.dart releaseVersionOfTag: a `+` does not belong in a name.
fn version_of_tag(tag: &str) -> String {
    tag.strip_prefix('v').unwrap_or(tag).replace('+', ".")
}

/// release_asset.dart updateAssetName. scripts/package.ps1 names the files.
pub fn setup_name(tag: &str) -> String {
    format!("{FILE_PREFIX}-{}-windows-amd64-setup.exe", version_of_tag(tag))
}

/// release_asset.dart releaseChecksumsName.
pub fn checksums_name(tag: &str) -> String {
    format!("{FILE_PREFIX}-{}-SHA256SUMS", version_of_tag(tag))
}

/// release_asset.dart releaseChecksum: the digest `sums` gives for `name`.
pub fn checksum_of(sums: &str, name: &str) -> Option<String> {
    sums.trim_start_matches('\u{feff}').lines().find_map(|line| {
        let line = line.trim();
        let digest = line.get(..64).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let file = line.get(64..)?.strip_prefix(' ')?;
        (file.strip_prefix([' ', '*'])? == name).then(|| digest.to_ascii_lowercase())
    })
}

fn asset_url(site: &str, tag: &str, name: &str) -> Result<url::Url> {
    let mut url = url::Url::parse(site)?;
    url.path_segments_mut()
        .map_err(|_| anyhow!("发布地址无效"))?
        .pop_if_empty()
        .extend(REPOSITORY.split('/'))
        .extend(["releases", "download", tag, name]);
    Ok(url)
}

/// Why a download stopped.
#[derive(Debug)]
pub enum Stopped {
    /// The user's own doing: nothing to tell.
    Cancelled,
    /// exception.dart ReleaseFileMissingException.
    Missing,
    /// ReleaseNotVerifiedException and whatever the network did.
    Failed(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Stopped {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

/// A setup whose digest the release vouches for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub path: PathBuf,
    pub digest: String,
}

fn release_file(site: &str, tag: &str, name: &str) -> std::result::Result<reqwest::blocking::Response, Stopped> {
    // The blocking client's timeout runs anew for every read, so a large file
    // may take its time while a stalled connection may not.
    let response = client(true)?.get(asset_url(site, tag, name)?).send().map_err(crate::network_error::transport)?;
    match response.status() {
        reqwest::StatusCode::NOT_FOUND => Err(Stopped::Missing),
        status if !status.is_success() => Err(crate::network_error::status(status.as_u16()).into()),
        _ => Ok(response),
    }
}

/// A checksums file lists a handful of names.
const SUMS_LIMIT: u64 = 64 * 1024;

/// request.dart downloadVerifiedRelease. `progress` hears the bytes received
/// and the total, zero until the server reports one.
pub fn download(
    site: &str,
    tag: &str,
    directory: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> std::result::Result<Verified, Stopped> {
    // release_asset.dart namesReleaseFiles: no file is named after any other.
    if ReleaseVersion::parse(tag).is_none() {
        return Err(Stopped::Missing);
    }
    let name = setup_name(tag);
    let mut sums = String::new();
    release_file(site, tag, &checksums_name(tag))?.take(SUMS_LIMIT).read_to_string(&mut sums)?;
    let expected = checksum_of(&sums, &name).ok_or(Stopped::Missing)?;
    if cancel.load(Order::Relaxed) {
        return Err(Stopped::Cancelled);
    }
    let mut response = release_file(site, tag, &name)?;
    let total = response.content_length().unwrap_or(0);
    std::fs::create_dir_all(directory)?;
    let path = directory.join(&name);
    let mut file = std::fs::File::create(&path)?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0; 64 * 1024];
    let mut received = 0;
    loop {
        if cancel.load(Order::Relaxed) {
            return Err(Stopped::Cancelled);
        }
        let read = match response.read(&mut buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(anyhow::Error::new(error).context("无法下载更新。").into()),
        };
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        digest.update(&buffer[..read]);
        received += read as u64;
        progress(received, total);
    }
    file.sync_all()?;
    if hex(digest.finish().as_ref()) != expected {
        return Err(anyhow!("下载的更新未通过校验。").into());
    }
    Ok(Verified { path, digest: expected })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// app_update.dart windowsUpdateArguments: the installer waits for this
/// program to exit, then opens the new one.
pub fn setup_arguments(pid: u32) -> String {
    format!("/SILENT /SUPPRESSMSGBOXES /NORESTART /SP- /updatefrom={pid}")
}

/// Starts the installer as administrator; false when the user declined.
/// The file is checked again and held against writing until it has started,
/// since it lies where any of the user's programs could change it.
pub fn install(setup: &Verified) -> Result<bool> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    let mut file = options.open(&setup.path).context("无法读取下载的更新")?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    if hex(digest.finish().as_ref()) != setup.digest {
        bail!("下载的更新未通过校验。");
    }
    crate::platform::start_elevated(&setup.path, &setup_arguments(std::process::id()))
}

/// Opens a page in the default browser.
pub fn open(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("只能打开网页地址");
    }
    std::process::Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .context("无法打开浏览器")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(tag: &str) -> ReleaseVersion {
        ReleaseVersion::parse(tag).unwrap()
    }

    #[test]
    fn versions_order_as_release_version_dart() {
        assert!(v("v0.34.0") > v("0.33.0"));
        assert!(v("v0.34.0") > v("v0.34.0-pre.4"));
        assert!(v("v0.34.0-pre.10") > v("v0.34.0-pre.9"));
        assert!(v("v0.34.0-pre.3+1") > v("v0.34.0-pre.3"));
        assert!(v("v0.34.0-pre.4") > v("v0.34.0-pre.3+1"));
        assert!(v("v1.0.0-alpha.beta") > v("v1.0.0-alpha.1"), "a word ranks above a number");
        assert!(v("v1.0.0-alpha.1") > v("v1.0.0-alpha"));
        for bad in ["dev-20261110", "v1.2", "v1.2.3-", "v1.2.3+x", "v1.2.3-a..b"] {
            assert!(ReleaseVersion::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(
            tags_newest_first(["dev-20261110", "v0.33.0", "v0.34.0-pre.1", "v0.35.0-rs.1", "v0.34.0"]),
            ["v0.34.0", "v0.34.0-pre.1", "v0.33.0"],
            "the rs line and bare tags are left out"
        );
        assert_eq!(installed(), v(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn release_notes_follow_package_and_changelog_dart() {
        let body = "intro\n- outside\n<!-- flclash:changelog:begin -->\n- first\n  -  second \n-not a list\n- \n<!-- flclash:changelog:end -->\n- after";
        assert_eq!(release_items(body), ["first", "second"]);
        assert_eq!(release_items("- a\n* b\n\t- c"), ["a", "c"]);
        let json = r#"<!-- flclash:changelog:json {"schemaVersion":2,"versions":[{"version":"0.34.0","tag":"v0.34.0","groups":[
            {"type":"feat","entries":[{"id":"1","text":"更新检查"}]},{"type":"other","entries":[{"id":"2","text":"x"}]},
            {"type":"fix","entries":[]},{"type":"breaking","entries":[{"id":"3","text":"旧备份"}]}]}]} -->"#;
        let release = Release { tag: "v0.34.0".into(), body: Some(json.into()) };
        assert_eq!(release_text(&release), "v0.34.0\n\n新功能\n• 更新检查\n\n重大变更\n• 旧备份");
        assert!(changelog_groups(&json.replace("\"schemaVersion\":2", "\"schemaVersion\":3")).is_none());
        let listed = Release { tag: "v0.34.0".into(), body: Some("- a\n- b".into()) };
        assert_eq!(release_text(&listed), "v0.34.0\n\n- a\n- b");
        assert_eq!(release_text(&Release { tag: "v1.0.0".into(), body: None }), "v1.0.0");
        let feed = r#"<feed><link href="https://git.eula.uk/scalp/flclash-rs/releases" rel="alternate"></link>
            <entry><link href="https://git.eula.uk/scalp/flclash-rs/releases/tag/v0.34.0" rel="alternate"/></entry>
            <entry><link rel="alternate" href="https://git.eula.uk/scalp/flclash-rs/releases/tag/v0.34.0-pre%2B1"/></entry></feed>"#;
        assert_eq!(feed_tags(feed), ["v0.34.0", "v0.34.0-pre+1"]);
        assert_eq!(release_page("https://git.eula.uk", "v0.34.0"), "https://git.eula.uk/scalp/flclash-rs/releases/tag/v0.34.0");
        assert!(open("file:///C:/Windows").is_err());
    }

    /// A Gitea stand-in: each request is answered from `reply` by its path.
    fn serve(reply: fn(&str) -> (u16, Vec<(&'static str, String)>, String), count: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..count {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut raw = Vec::new();
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut buf = [0; 1024];
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    raw.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&raw).to_string();
                let path = head.split_whitespace().nth(1).unwrap().to_string();
                let (status, headers, body) = reply(&path);
                let mut response = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                for (k, v) in headers {
                    response.push_str(&format!("{k}: {v}\r\n"));
                }
                response.push_str("\r\n");
                response.push_str(&body);
                stream.write_all(response.as_bytes()).unwrap();
                stream.flush().unwrap();
                let _ = stream.read_to_end(&mut Vec::new());
                seen.push(path);
            }
            seen
        });
        (site, handle)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flclash-rs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }
    const SETUP: &str = "FlClash-RS-0.38.0-windows-amd64-setup.exe";

    #[test]
    fn release_files_are_named_as_release_asset_dart() {
        assert_eq!(setup_name("v0.38.0"), SETUP);
        assert_eq!(setup_name("v0.38.0-pre.1+2"), "FlClash-RS-0.38.0-pre.1.2-windows-amd64-setup.exe");
        assert_eq!(checksums_name("v0.38.0"), "FlClash-RS-0.38.0-SHA256SUMS");
        let (a, b) = ("A".repeat(64), "b".repeat(64));
        let sums = format!("\u{feff}{a}  {SETUP}\r\n{b} *other.zip\r\nshort  x\r\n");
        assert_eq!(checksum_of(&sums, SETUP), Some("a".repeat(64)));
        assert_eq!(checksum_of(&sums, "other.zip"), Some(b));
        assert_eq!(checksum_of(&sums, "x"), None);
        assert_eq!(checksum_of("日本語", "x"), None);
        assert_eq!(setup_arguments(7), "/SILENT /SUPPRESSMSGBOXES /NORESTART /SP- /updatefrom=7");
    }

    #[test]
    fn only_a_setup_the_release_vouches_for_is_kept() {
        let dir = scratch("update");
        let go = AtomicBool::new(false);
        // sha256("setup")
        let digest = hex(ring::digest::digest(&ring::digest::SHA256, b"setup").as_ref());
        fn sums(path: &str, body: &str) -> (u16, Vec<(&'static str, String)>, String) {
            if path.ends_with("SHA256SUMS") {
                let digest = hex(ring::digest::digest(&ring::digest::SHA256, b"setup").as_ref());
                (200, vec![], format!("{digest}  {SETUP}\n"))
            } else {
                (200, vec![], body.into())
            }
        }
        let (site, server) = serve(|path| sums(path, "setup"), 2);
        let mut heard = Vec::new();
        let ready = download(&site, "v0.38.0", &dir, &go, |received, total| heard.push((received, total))).unwrap();
        assert_eq!(ready, Verified { path: dir.join(SETUP), digest });
        assert_eq!(std::fs::read(&ready.path).unwrap(), b"setup");
        assert_eq!(heard.last(), Some(&(5, 5)));
        let base = "/scalp/flclash-rs/releases/download/v0.38.0";
        assert_eq!(server.join().unwrap(), [format!("{base}/FlClash-RS-0.38.0-SHA256SUMS"), format!("{base}/{SETUP}")]);

        // Changed on disk after it was checked: never started.
        std::fs::write(&ready.path, "other").unwrap();
        assert!(install(&ready).unwrap_err().to_string().contains("未通过校验"));

        let (site, server) = serve(|path| sums(path, "tampered"), 2);
        let refused = download(&site, "v0.38.0", &dir, &go, |_, _| {});
        assert!(matches!(refused, Err(Stopped::Failed(e)) if e.to_string().contains("未通过校验")));
        server.join().unwrap();

        // No checksums, or none for this file: its page opens instead.
        let (site, server) = serve(|_| (404, vec![], String::new()), 1);
        assert!(matches!(download(&site, "v0.38.0", &dir, &go, |_, _| {}), Err(Stopped::Missing)));
        server.join().unwrap();
        let (site, server) = serve(|_| (200, vec![], "\n".into()), 1);
        assert!(matches!(download(&site, "v0.38.0", &dir, &go, |_, _| {}), Err(Stopped::Missing)));
        server.join().unwrap();
        assert!(matches!(download(&site, "../x", &dir, &go, |_, _| {}), Err(Stopped::Missing)), "a tag that names no file");

        let (site, server) = serve(|path| sums(path, "setup"), 2);
        let stopped = download(&site, "v0.38.0", &dir, &go, |_, _| go.store(true, Order::Relaxed));
        assert!(matches!(stopped, Err(Stopped::Cancelled)));
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn checks_the_gitea_api_and_falls_back_like_request_dart() {
        let old = v("v0.33.0");
        // Stable: releases/latest from the API.
        let (site, server) = serve(|_| (200, vec![("Content-Type", "application/json".into())], r#"{"tag_name":"v0.34.0","body":"- new"}"#.into()), 1);
        let found = check(&site, "stable", &old).unwrap().unwrap();
        assert_eq!(found, Release { tag: "v0.34.0".into(), body: Some("- new".into()) });
        assert_eq!(server.join().unwrap(), ["/api/v1/repos/scalp/flclash-rs/releases/latest"]);
        // Up to date.
        let (site, server) = serve(|_| (200, vec![], r#"{"tag_name":"v0.33.0"}"#.into()), 1);
        assert_eq!(check(&site, "stable", &old).unwrap(), None);
        server.join().unwrap();
        // The API refused: the release page's redirect names the tag.
        let (site, server) = serve(
            |path| match path {
                "/api/v1/repos/scalp/flclash-rs/releases/latest" => (403, vec![], r#"{"message":"no"}"#.into()),
                _ => (303, vec![("Location", "/scalp/flclash-rs/releases/tag/v0.35.0".into())], String::new()),
            },
            2,
        );
        assert_eq!(check(&site, "stable", &old).unwrap().unwrap().tag, "v0.35.0");
        assert_eq!(server.join().unwrap()[1], "/scalp/flclash-rs/releases/latest");
        // No release yet: the API and the page both answer 404.
        let (site, server) = serve(|_| (404, vec![], String::new()), 2);
        assert_eq!(check(&site, "stable", &old).unwrap_err().to_string(), "还没有发布版本");
        server.join().unwrap();
        let (site, server) = serve(|_| (200, vec![], "[]".into()), 1);
        assert_eq!(check(&site, "pre", &old).unwrap_err().to_string(), "还没有发布版本");
        server.join().unwrap();
        // A login redirect carries no tag.
        let (site, server) = serve(
            |path| match path {
                "/api/v1/repos/scalp/flclash-rs/releases/latest" => (403, vec![], String::new()),
                _ => (303, vec![("Location", "/user/login?redirect_to=x".into())], String::new()),
            },
            2,
        );
        assert!(check(&site, "stable", &old).is_err());
        server.join().unwrap();
        // Preview: the newest main-line release of the list, drafts left out.
        let (site, server) = serve(
            |_| (200, vec![], r#"[{"tag_name":"v0.36.0","draft":true},{"tag_name":"v0.35.0-rs.1","draft":false},
                {"tag_name":"v0.34.0","draft":false,"body":"- stable"},{"tag_name":"v0.35.0-pre.2","draft":false,"body":"- pre"}]"#.into()),
            1,
        );
        let found = check(&site, "pre", &old).unwrap().unwrap();
        assert_eq!((found.tag.as_str(), found.body.as_deref()), ("v0.35.0-pre.2", Some("- pre")));
        assert!(server.join().unwrap()[0].starts_with("/api/v1/repos/scalp/flclash-rs/releases?limit=50&page=1"));
        // The list refused: the atom feed.
        let (site, server) = serve(
            |path| match path {
                "/scalp/flclash-rs/releases.atom" => (200, vec![], r#"<feed><entry><link href="http://x/scalp/flclash-rs/releases/tag/v0.34.1"/></entry></feed>"#.into()),
                _ => (403, vec![], String::new()),
            },
            2,
        );
        assert_eq!(check(&site, "pre", &old).unwrap().unwrap().tag, "v0.34.1");
        server.join().unwrap();
    }
}
