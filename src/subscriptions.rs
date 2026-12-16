//! Upstream: profiles.dart autoUpdateProfiles + application.dart's 20-minute task.
use crate::store::{Profile, Settings, Store, SubscriptionInfo};
use anyhow::{bail, Context, Result};
use std::{
    collections::VecDeque,
    future::Future,
    io::Read,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const CHECK_INTERVAL: Duration = Duration::from_secs(20 * 60);
const MAX_BYTES: usize = 4 * 1024 * 1024;
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn parse_info(value: &str) -> SubscriptionInfo {
    let mut info = SubscriptionInfo::default();
    for part in value.split(';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let count = value.trim().parse::<u64>().ok().or_else(|| {
            value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| n as u64)
        });
        let Some(count) = count else { continue };
        match key.trim().to_ascii_lowercase().as_str() {
            "upload" => info.upload = count,
            "download" => info.download = count,
            "total" => info.total = count,
            "expire" => info.expire = count,
            _ => {}
        }
    }
    info
}
/// Port of common/request.dart:getFileNameForDisposition. Labels only;
/// never used as profile file paths (those remain numeric IDs).
pub fn disposition_name(value: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quoted = false;
    let mut escape = false;
    for c in value.chars() {
        if escape {
            part.push(c);
            escape = false;
            continue;
        }
        if c == '\\' && quoted {
            escape = true;
            continue;
        }
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if c == ';' && !quoted {
            parts.push(std::mem::take(&mut part));
        } else {
            part.push(c);
        }
    }
    parts.push(part);
    let mut plain = None;
    let mut extended = None;
    for part in parts.into_iter().skip(1) {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("filename") {
            plain = Some(value.trim().to_owned());
        }
        if key.trim().eq_ignore_ascii_case("filename*") {
            if let Some((_, encoded)) = value.trim().split_once("''") {
                let raw = encoded.as_bytes();
                let mut bytes = Vec::new();
                let mut i = 0;
                let mut valid = true;
                while i < raw.len() {
                    if raw[i] == b'%' {
                        if i + 2 >= raw.len() {
                            valid = false;
                            break;
                        }
                        let hex = std::str::from_utf8(&raw[i + 1..i + 3])
                            .ok()
                            .and_then(|s| u8::from_str_radix(s, 16).ok());
                        if let Some(b) = hex {
                            bytes.push(b);
                            i += 3;
                        } else {
                            valid = false;
                            break;
                        }
                    } else {
                        bytes.push(raw[i]);
                        i += 1;
                    }
                }
                if valid {
                    extended = String::from_utf8(bytes).ok();
                }
            }
        }
    }
    extended
        .filter(|s| !s.trim().is_empty())
        .or_else(|| plain.filter(|s| !s.trim().is_empty()))
}
fn wait<T>(
    runtime: &tokio::runtime::Runtime,
    cancel: &AtomicBool,
    future: impl Future<Output = std::result::Result<T, reqwest::Error>>,
) -> Result<T> {
    let mut future = Box::pin(future);
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("更新已取消");
        }
        if let Ok(result) = runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), future.as_mut()).await
        }) {
            return result.map_err(crate::network_error::transport);
        }
    }
}
fn decode(bytes: Vec<u8>) -> Result<Vec<u8>> {
    let gzip = bytes.starts_with(&[0x1f, 0x8b]);
    let zlib = bytes.len() > 1
        && bytes[0] == 0x78
        && ((bytes[0] as u16) * 256 + bytes[1] as u16) % 31 == 0;
    if !gzip && !zlib {
        return Ok(bytes);
    }
    let reader: Box<dyn Read> = if gzip {
        Box::new(flate2::read::GzDecoder::new(bytes.as_slice()))
    } else {
        Box::new(flate2::read::ZlibDecoder::new(bytes.as_slice()))
    };
    let mut result = Vec::new();
    reader
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut result)
        .context("压缩订阅内容无效")?;
    if result.len() > MAX_BYTES {
        bail!("解压后的订阅内容超过 4 MiB");
    }
    Ok(result)
}
pub struct Download {
    pub suggested_name: Option<String>,
    pub bytes: Vec<u8>,
    pub info: Option<SubscriptionInfo>,
    pub runtime: Vec<u8>,
}
#[derive(Clone)]
pub struct Request {
    pub profile: Profile,
    pub new: bool,
    pub automatic: bool,
    /// Share links the profile is made of, instead of a source to read.
    pub links: Vec<String>,
}
pub struct Completed {
    pub request: Request,
    pub result: Result<Download>,
    /// A save of the profile's file ended it while it downloaded
    /// (v0.9.6 saveContent): it must not land on the newer content.
    pub superseded: bool,
}
struct Running {
    request: Request,
    receive: mpsc::Receiver<Completed>,
    thread: JoinHandle<()>,
    superseded: bool,
}
/// constant.dart.
const MAX_CONCURRENT_IMPORTS: usize = 4;
pub struct Jobs {
    queue: VecDeque<Request>,
    running: Vec<Running>,
    checked: Option<Instant>,
    auto_batch: bool,
    cancel: Arc<AtomicBool>,
}
impl Jobs {
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        Self {
            queue: VecDeque::new(),
            running: Vec::new(),
            checked: None,
            auto_batch: false,
            cancel,
        }
    }
    pub fn needs_check(&self, clock: Instant) -> bool {
        !self.active()
            && self
                .checked
                .is_none_or(|last| clock.saturating_duration_since(last) >= CHECK_INTERVAL)
    }
    pub fn scan(&mut self, profiles: Vec<Profile>, now: u64, clock: Instant) {
        self.checked = Some(clock);
        for profile in profiles {
            if profile.due(now) {
                let _ = self.enqueue(Request {
                    profile,
                    new: false,
                    automatic: true,
                    links: Vec::new(),
                });
            }
        }
        self.auto_batch = self.active();
    }
    pub fn enqueue(&mut self, request: Request) -> Result<bool> {
        if self.running.iter().any(|running| {
            running.request.profile.id == request.profile.id
                && running.request.profile.source == request.profile.source
        }) {
            return Ok(false);
        }
        if let Some(index) = self
            .queue
            .iter()
            .position(|job| job.profile.id == request.profile.id)
        {
            self.queue[index] = request;
            return Ok(false);
        }
        if self.queue.len() >= 1000 {
            bail!("等待更新的配置过多，请稍后重试");
        }
        self.queue.push_back(request);
        Ok(true)
    }
    /// profiles.dart saveContent: a saved file ends the update of `id` under
    /// way or waiting, so a late download cannot replace the newer edit.
    pub fn supersede(&mut self, id: &str) {
        self.queue.retain(|job| job.new || job.profile.id != id);
        for job in self.running.iter_mut().filter(|job| !job.request.new && job.request.profile.id == id) {
            job.superseded = true;
        }
    }
    pub fn state(&self, id: &str) -> &'static str {
        if self
            .running
            .iter()
            .any(|job| job.request.profile.id == id)
        {
            "更新中"
        } else if self.queue.iter().any(|job| job.profile.id == id) {
            "等待更新"
        } else {
            ""
        }
    }
    pub fn importing(&self) -> bool {
        self.running.iter().any(|j| j.request.new) || self.queue.iter().any(|j| j.new)
    }
    pub fn active(&self) -> bool {
        !self.running.is_empty() || !self.queue.is_empty()
    }
    pub fn take(&mut self) -> Option<Completed> {
        let (index, mut completed) = self.running.iter().enumerate().find_map(|(i, job)| match job.receive.try_recv() {
            Ok(result) => Some((i, result)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some((
                i,
                Completed {
                    request: job.request.clone(),
                    result: Err(anyhow::anyhow!("后台更新任务异常结束")),
                    superseded: false,
                },
            )),
        })?;
        let job = self.running.remove(index);
        completed.superseded |= job.superseded;
        let _ = job.thread.join();
        if self.running.is_empty() && self.queue.is_empty() && self.auto_batch {
            self.checked = Some(Instant::now());
            self.auto_batch = false;
        }
        Some(completed)
    }
    pub fn start(
        &mut self,
        home: PathBuf,
        settings: Settings,
        proxy: Option<String>,
    ) -> Result<bool> {
        // batchRun: maxConcurrentImports new profiles at once; v0.9.6
        // updateProfiles starts every update at once, bounded the same way.
        let room = self.running.len() < MAX_CONCURRENT_IMPORTS;
        if !room {
            return Ok(false);
        }
        let mut discarded = false;
        let request = loop {
            let Some(mut request) = self.queue.pop_front() else {
                if discarded && self.auto_batch {
                    self.checked = Some(Instant::now());
                    self.auto_batch = false;
                }
                return Ok(discarded);
            };
            if !request.new {
                let current = Store { dir: home.clone() }
                    .profiles()?
                    .into_iter()
                    .find(|p| p.id == request.profile.id);
                let Some(current) = current else {
                    discarded = true;
                    continue;
                };
                if request.automatic && !current.due(unix_now()) {
                    discarded = true;
                    continue;
                }
                request.profile = current;
            }
            break request;
        };
        let (send, receive) = mpsc::channel();
        let cancel = self.cancel.clone();
        let task = request.clone();
        let thread = std::thread::Builder::new()
            .name("subscription-update".into())
            .spawn(move || {
                let result = fetch(&home, &settings, &task, proxy, cancel.as_ref());
                let _ = send.send(Completed {
                    request: task,
                    result,
                    superseded: false,
                });
            })?;
        self.running.push(Running {
            request,
            receive,
            thread,
            superseded: false,
        });
        Ok(true)
    }
    pub fn shutdown(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.queue.clear();
        for task in self.running.drain(..) {
            let _ = task.thread.join();
        }
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// custom.dart _handleImportFromUrl: request.getFileResponseForUrl then
/// decompressUnlabeled, bounded like a subscription download.
pub fn download_import(url: &str, proxy: Option<&str>) -> Result<Vec<u8>> {
    let parsed = url::Url::parse(url.trim()).context("URL 无效")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        bail!("请输入 http 或 https 地址");
    }
    let mut builder = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs());
    if let Some(proxy) = proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = builder
        .build()?
        .get(parsed)
        .header("User-Agent", crate::http_prefs::user_agent())
        .send()
        .map_err(crate::network_error::transport)?;
    if !response.status().is_success() {
        return Err(crate::network_error::status(response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    response
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .context("读取响应失败")?;
    if bytes.len() > MAX_BYTES {
        bail!("内容超过 4 MiB");
    }
    decode(bytes)
}
/// lib/common/file.dart `_ageArmorHeader`.
pub const AGE_ARMOR_HEADER: &[u8] = b"-----BEGIN AGE ENCRYPTED FILE-----";
/// common/exception.dart AgeSecretKeyRequiredException: the download is an
/// age-encrypted config and the profile holds no key yet.
#[derive(Debug)]
pub struct AgeSecretKeyRequired;
impl std::fmt::Display for AgeSecretKeyRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "该配置已用 age 加密，需要填写 age 私钥")
    }
}
impl std::error::Error for AgeSecretKeyRequired {}
/// core/controller.dart validateProfile: the plaintext replaces the download,
/// decrypted by a short-lived bundled event core in a scratch home.
fn decrypt_age(home: &std::path::Path, profile: &Profile, bytes: &[u8]) -> Result<Vec<u8>> {
    let key = profile.age_secret_key.trim();
    if key.is_empty() {
        return Err(AgeSecretKeyRequired.into());
    }
    let core = crate::event_core::bundled().context("缺少用于解密的原版事件内核")?;
    let scratch = home.join(format!("updates/age-{}", profile.id));
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _scratch = Scratch(scratch.clone());
    std::fs::create_dir_all(&scratch)?;
    let path = scratch.join("encrypted.yaml");
    std::fs::write(&path, bytes)?;
    let plain = crate::event_core::decrypt_config(&core, &scratch, &path, key)
        .map_err(|error| anyhow::anyhow!("age 解密失败：{}", error.message))?;
    if plain.len() > MAX_BYTES {
        bail!("解密后的订阅内容超过 4 MiB");
    }
    Ok(plain.into_bytes())
}
/// The proxies the bundled core reads from a share-link list, as
/// `{proxies: [...]}`; `None` when it finds none or cannot read it, so the
/// original validation error stands, as upstream returns its first issue.
/// controller.dart validateProfile before the core check: decrypt an age
/// file with the profile's key, then turn a share-link list into a config.
/// A non-config that converts to nothing is returned as it is, for the
/// caller's own validation to report.
pub fn plaintext_config(home: &std::path::Path, profile: &Profile, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let bytes = if bytes.starts_with(AGE_ARMOR_HEADER) {
        decrypt_age(home, profile, &bytes)?
    } else {
        bytes
    };
    if crate::store::validate_profile(&bytes).is_ok() {
        return Ok(bytes);
    }
    Ok(convert_links(home, profile, &bytes)?.unwrap_or(bytes))
}
fn convert_links(home: &std::path::Path, profile: &Profile, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(core) = crate::event_core::bundled() else {
        return Ok(None);
    };
    let scratch = home.join(format!("updates/links-{}", profile.id));
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _scratch = Scratch(scratch.clone());
    std::fs::create_dir_all(&scratch)?;
    let path = scratch.join("links.txt");
    std::fs::write(&path, bytes)?;
    let proxies = match crate::event_core::convert_proxies(&core, &scratch, &path) {
        Ok(proxies) if !proxies.is_empty() => proxies,
        _ => return Ok(None),
    };
    let mut config = serde_yaml::Mapping::new();
    config.insert("proxies".into(), serde_yaml::to_value(proxies)?);
    let text = serde_yaml::to_string(&config)?;
    if text.len() > MAX_BYTES {
        bail!("转换后的订阅内容超过 4 MiB");
    }
    Ok(Some(text.into_bytes()))
}
fn fetch(
    home: &std::path::Path,
    settings: &Settings,
    request: &Request,
    proxy: Option<String>,
    cancel: &AtomicBool,
) -> Result<Download> {
    let profile = &request.profile;
    if profile.id.is_empty() || !profile.id.chars().all(|c| c.is_ascii_digit()) {
        bail!("无效配置 ID");
    }
    let (bytes, info, suggested_name) = if !request.links.is_empty() {
        let core = crate::event_core::bundled().context("缺少原版事件内核")?;
        let scratch = home.join(format!("updates/links-core-{}", profile.id));
        std::fs::create_dir_all(&scratch)?;
        let reply = crate::event_core::Helper::start(&core, &scratch)
            .and_then(|mut helper| helper.call("shareLink.decode", serde_json::json!({"lines": request.links})))
            .map_err(|e| anyhow::anyhow!(e.message))?;
        let (bytes, name) = crate::link_import::profile(&reply, request.links.len())?;
        let _ = std::fs::remove_dir_all(&scratch);
        (bytes, None, Some(name))
    } else if profile.remote() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // reqwest constructs timers when send() is called, before first poll.
        let _runtime_context = runtime.enter();
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(20))
            .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs());
        if let Some(proxy) = proxy {
            builder = builder.proxy(reqwest::Proxy::custom(move |url| {
                if url
                    .host_str()
                    .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "::1")
                {
                    None
                } else {
                    Some(proxy.clone())
                }
            }));
        }
        let client = runtime
            .block_on(async { builder.build() })
            .map_err(crate::network_error::transport)?;
        let mut response = wait(
            &runtime,
            cancel,
            client
                .get(&profile.source)
                .header("User-Agent", crate::http_prefs::user_agent())
                .send(),
        )?;
        if !response.status().is_success() {
            return Err(crate::network_error::status(response.status().as_u16()));
        }
        let suggested_name = response
            .headers()
            .get("content-disposition")
            .and_then(|h| h.to_str().ok())
            .and_then(disposition_name);
        let info = response
            .headers()
            .get("subscription-userinfo")
            .and_then(|h| h.to_str().ok())
            .map(parse_info);
        let mut bytes = Vec::new();
        while let Some(chunk) = wait(&runtime, cancel, response.chunk())? {
            if bytes.len().saturating_add(chunk.len()) > MAX_BYTES {
                bail!("订阅内容超过 4 MiB");
            }
            bytes.extend_from_slice(&chunk);
        }
        (decode(bytes)?, info, suggested_name)
    } else {
        let path = std::path::Path::new(profile.source.trim_matches('"'));
        if std::fs::metadata(path)?.len() > MAX_BYTES as u64 {
            bail!("配置文件超过 4 MiB");
        }
        (
            std::fs::read(path).context("无法读取本地配置文件")?,
            None,
            path.file_name().map(|n| n.to_string_lossy().into_owned()),
        )
    };
    if cancel.load(Ordering::Relaxed) {
        bail!("更新已取消");
    }
    let bytes = plaintext_config(home, profile, bytes)?;
    crate::store::validate_profile(&bytes)?;
    let store = Store { dir: home.into() };
    let mut candidate = settings.clone();
    candidate.active_profile = profile.id.clone();
    let runtime = store.runtime_content(&candidate, &bytes)?;
    std::fs::create_dir_all(home.join("updates"))?;
    let staging = home.join(format!("updates/candidate-{}.yaml", profile.id));
    struct Staging(PathBuf);
    impl Drop for Staging {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _staging = Staging(staging.clone());
    std::fs::write(&staging, &runtime)?;
    let core = crate::bootstrap::bundled_core().context("缺少用于校验订阅的 mihomo 内核")?;
    crate::bootstrap::validate_cancellable(
        &core,
        home,
        &staging,
        &home.join(format!("updates/validation-{}.log", profile.id)),
        cancel,
    )?;
    Ok(Download {
        suggested_name,
        bytes,
        info,
        runtime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn asked(profile: &Profile) -> Request {
        Request { profile: profile.clone(), new: false, automatic: false, links: Vec::new() }
    }
    #[test]
    fn four_downloads_run_at_once_and_a_save_supersedes_an_update() {
        let f = Fixture::new();
        let mut jobs = Jobs::new(Arc::new(AtomicBool::new(false)));
        let ask = |id: usize, new| Request {
            profile: Profile { id: id.to_string(), source: "missing.yaml".into(), ..Default::default() },
            new,
            automatic: false,
            links: Vec::new(),
        };
        for id in 1..=5 {
            jobs.enqueue(ask(id, true)).unwrap();
        }
        for _ in 0..6 {
            jobs.start(f.0.clone(), Settings::default(), None).unwrap();
        }
        assert_eq!((jobs.running.len(), jobs.queue.len()), (4, 1));
        let mut done = 0;
        while done < 4 {
            match jobs.take() {
                Some(completed) => {
                    assert!(completed.result.is_err());
                    done += 1;
                }
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        // profiles.dart saveContent: a save drops the update waiting for its
        // profile, never an import, and marks the one under way.
        jobs.enqueue(ask(6, false)).unwrap();
        jobs.supersede("6");
        jobs.supersede("5");
        assert_eq!(jobs.queue.iter().map(|r| r.profile.id.as_str()).collect::<Vec<_>>(), ["5"]);
        jobs.queue.clear();
        let (send, receive) = mpsc::channel();
        jobs.running.push(Running { request: ask(7, false), receive, thread: std::thread::spawn(|| {}), superseded: false });
        jobs.supersede("7");
        send.send(Completed { request: ask(7, false), result: Err(anyhow::anyhow!("late")), superseded: false }).unwrap();
        let completed = jobs.take().expect("the late download");
        assert!(completed.superseded, "it must not land on the saved file");
    }
    #[test]
    fn disposition_names_preserve_quotes_unicode_and_precedence() {
        assert_eq!(
            disposition_name(
                "attachment; filename=plain.yaml; filename*=UTF-8''%E8%AE%A2%E9%98%85%2B.yaml"
            )
            .as_deref(),
            Some("订阅+.yaml")
        );
        assert_eq!(
            disposition_name(r#"attachment; filename="a;b.yaml""#).as_deref(),
            Some("a;b.yaml")
        );
        assert_eq!(
            disposition_name("attachment; filename*=UTF-8''a+b.yaml").as_deref(),
            Some("a+b.yaml")
        );
        assert_eq!(
            disposition_name("attachment; filename=plain.yaml; filename*=UTF-8''%ZZ").as_deref(),
            Some("plain.yaml")
        );
        assert!(disposition_name("attachment").is_none());
    }

    use std::io::Write;

    #[test]
    fn upstream_defaults_due_dates_and_local_exclusion() {
        let mut p: Profile = serde_json::from_str(
            r#"{"id":"1","name":"legacy","source":"https://example.invalid/sub"}"#,
        )
        .unwrap();
        assert!(p.auto_update);
        assert_eq!(p.update_minutes, 1440);
        assert!(p.due(100));
        p.last_update = Some(100);
        assert!(!p.due(86499));
        assert!(p.due(86500));
        assert!(!p.due(99));
        p.auto_update = false;
        assert!(!p.due(u64::MAX));
        p.auto_update = true;
        p.source = "C:/fixture.yaml".into();
        assert!(!p.due(u64::MAX));
    }

    #[test]
    fn scheduler_retries_next_scan_and_replaces_queued_edits() {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut jobs = Jobs::new(cancel);
        let clock = Instant::now();
        let p = Profile {
            id: "1".into(),
            source: "https://example.invalid/sub".into(),
            ..Default::default()
        };
        assert!(jobs.needs_check(clock));
        jobs.scan(vec![p.clone()], 100, clock);
        assert_eq!(jobs.queue.len(), 1);
        assert_eq!(jobs.state("1"), "等待更新");
        let edited = Profile {
            source: "https://example.invalid/new".into(),
            ..p.clone()
        };
        jobs.enqueue(Request {
            profile: edited,
            new: false,
            automatic: false,
            links: Vec::new(),
        })
        .unwrap();
        assert_eq!(jobs.queue.len(), 1);
        assert!(jobs.queue[0].profile.source.ends_with("/new"));
        // A failed attempt must leave last_update unchanged and retry next scan.
        jobs.queue.clear();
        jobs.auto_batch = false;
        assert!(!jobs.needs_check(clock + CHECK_INTERVAL - Duration::from_secs(1)));
        assert!(jobs.needs_check(clock + CHECK_INTERVAL));
        jobs.scan(vec![p], 100, clock + CHECK_INTERVAL);
        assert_eq!(jobs.queue.len(), 1);
    }

    #[test]
    fn headers_and_unlabelled_compression_are_parsed_and_bounded() {
        let info =
            parse_info("upload=12.9; download=23; total=100; expire=999; unknown=2; total=NaN");
        assert_eq!(
            (info.upload, info.download, info.total, info.expire),
            (12, 23, 100, 999)
        );
        let payload = b"proxies: []\nrules: [MATCH,DIRECT]\n";
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(payload).unwrap();
        assert_eq!(decode(gz.finish().unwrap()).unwrap(), payload);
        let mut zl = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        zl.write_all(payload).unwrap();
        assert_eq!(decode(zl.finish().unwrap()).unwrap(), payload);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&vec![b' '; MAX_BYTES + 1]).unwrap();
        assert!(decode(gz.finish().unwrap()).is_err());
    }

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "flclash-sub-test-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(p.join("profiles")).unwrap();
            Self(p)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            assert_eq!(
                self.0.canonicalize().unwrap().parent().unwrap(),
                std::env::temp_dir().canonicalize().unwrap()
            );
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn edited_preferences_survive_updates_and_invalid_edits_do_not_write() {
        let f = Fixture::new();
        let store = Store { dir: f.0.clone() };
        let mut p = Profile {
            id: "1".into(),
            name: "old".into(),
            source: "https://example.invalid/old".into(),
            last_update: Some(123),
            ..Default::default()
        };
        store.commit_profile(&p, b"proxies: []\n", None).unwrap();
        let before = std::fs::read(f.0.join("profiles.json")).unwrap();
        assert!(store
            .configure_profile("1", "new", &p.source, true, "0")
            .is_err());
        assert_eq!(std::fs::read(f.0.join("profiles.json")).unwrap(), before);
        p = store
            .configure_profile("1", "edited", "https://example.invalid/new", false, "")
            .unwrap();
        assert_eq!(p.last_update, None);
        assert_eq!(p.update_minutes, 1440);
        assert!(!p.auto_update);
        p.last_update = Some(456);
        store
            .commit_profile(&p, b"proxies: []\nrules: []\n", None)
            .unwrap();
        let restored = store.profiles().unwrap().remove(0);
        assert_eq!(restored.name, "edited");
        assert!(!restored.auto_update);
        assert_eq!(restored.last_update, Some(456));
    }

    #[test]
    #[cfg(windows)]
    fn metadata_lock_rolls_back_profile_and_retains_runtime() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fixture::new();
        let store = Store { dir: f.0.clone() };
        let p = Profile {
            id: "1".into(),
            ..Default::default()
        };
        store
            .commit_profile(&p, b"proxies: []\n", Some(b"old runtime"))
            .unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(f.0.join("profiles.json"))
            .unwrap();
        assert!(store
            .commit_profile(&p, b"proxies: []\nrules: []\n", Some(b"new runtime"))
            .is_err());
        assert_eq!(
            std::fs::read(f.0.join("profiles/1.yaml")).unwrap(),
            b"proxies: []\n"
        );
        assert_eq!(
            std::fs::read(f.0.join("runtime.yaml")).unwrap(),
            b"old runtime"
        );
        drop(lock);
    }

    #[test]
    #[ignore = "bundled FlClash event core proxy.convert + real mihomo validation"]
    fn share_link_lists_become_configs_of_their_proxies() {
        // controller.dart validateProfile -> convertProxies; test-only links.
        let f = Fixture::new();
        let settings = Settings::default();
        let cancel = AtomicBool::new(false);
        let links = "ss://YWVzLTEyOC1nY206Zml4dHVyZQ@example.invalid:443#SS%20A
trojan://fixture@example.invalid:443?sni=example.invalid#Trojan%20B
";
        let base64 = {
            const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for chunk in links.as_bytes().chunks(3) {
                let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
                for i in 0..4 {
                    out.push(if i <= chunk.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
                }
            }
            out
        };
        for (name, body) in [("plain.txt", links.to_string()), ("base64.txt", base64)] {
            let source = f.0.join(name);
            std::fs::write(&source, body).unwrap();
            let p = Profile {
                id: "8".into(),
                source: source.to_string_lossy().into_owned(),
                ..Default::default()
            };
            let downloaded = fetch(&f.0, &settings, &asked(&p), None, &cancel).unwrap();
            let y: serde_yaml::Value = serde_yaml::from_slice(&downloaded.bytes).unwrap();
            let names: Vec<_> = y["proxies"].as_sequence().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
            assert_eq!(names, ["SS A", "Trojan B"], "{name}");
            assert_eq!(y["proxies"][0]["type"], "ss");
            assert!(!f.0.join("updates/links-8").exists());
        }
        let junk = f.0.join("junk.txt");
        std::fs::write(&junk, "not a config and not links
").unwrap();
        let p = Profile { id: "9".into(), source: junk.to_string_lossy().into_owned(), ..Default::default() };
        let error = format!("{:#}", fetch(&f.0, &settings, &asked(&p), None, &cancel).err().unwrap());
        assert!(error.contains("YAML") || error.contains("proxies"), "{error}");
    }
    #[test]
    #[ignore = "bundled FlClash event core decrypt + real mihomo validation"]
    fn age_encrypted_configs_need_their_key_and_store_plaintext() {
        // controller.dart validateProfile; fixture from scripts/diagnostics/age_fixture.py.
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/age");
        let f = Fixture::new();
        let settings = Settings::default();
        let cancel = AtomicBool::new(false);
        let mut p = Profile {
            id: "7".into(),
            source: fixtures.join("encrypted.yaml").to_string_lossy().into_owned(),
            ..Default::default()
        };
        let error = fetch(&f.0, &settings, &asked(&p), None, &cancel).err().unwrap();
        assert!(error.downcast_ref::<AgeSecretKeyRequired>().is_some(), "{error:#}");
        let other = std::fs::read_to_string(fixtures.join("other-identity.txt")).unwrap();
        p.age_secret_key = other.trim().into();
        let error = format!("{:#}", fetch(&f.0, &settings, &asked(&p), None, &cancel).err().unwrap());
        assert!(error.contains("age 解密失败") && !error.contains(other.trim()), "{error}");
        p.age_secret_key = std::fs::read_to_string(fixtures.join("test-identity.txt"))
            .unwrap()
            .trim()
            .into();
        let downloaded = fetch(&f.0, &settings, &asked(&p), None, &cancel).unwrap();
        assert_eq!(downloaded.bytes, std::fs::read(fixtures.join("plain.yaml")).unwrap());
        assert!(!f.0.join("updates/age-7").exists(), "scratch core home is removed");
        // profiles.json keeps only a DPAPI blob; it reads back to the same key.
        let text = serde_json::to_string(&p).unwrap();
        assert!(!text.contains(&p.age_secret_key) && text.contains("age_secret_key_dpapi"));
        let read: Profile = serde_json::from_str(&text).unwrap();
        assert_eq!(read.age_secret_key, p.age_secret_key);
        let foreign: Profile =
            serde_json::from_str(r#"{"id":"7","name":"","source":"","age_secret_key_dpapi":"00ff"}"#).unwrap();
        assert!(foreign.age_secret_key.is_empty());
    }
    #[test]
    #[ignore = "loopback HTTP + bundled real mihomo validation"]
    fn downloads_validate_metadata_and_failures_preserve_saved_profile() {
        use std::net::TcpListener;
        let f = Fixture::new();
        let store = Store { dir: f.0.clone() };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for (status, body) in [
                ("200 OK", "proxies: []\nrules: [\"MATCH,DIRECT\"]\n"),
                ("403 Forbidden", "denied"),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 512];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 8192 {
                    let count = socket.read(&mut chunk).unwrap();
                    if count == 0 {
                        break;
                    }
                    request.extend_from_slice(&chunk[..count]);
                }
                let response=format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nSubscription-Userinfo: upload=12; download=34; total=100\r\nContent-Disposition: attachment; filename*=UTF-8''server%2Bname.yaml\r\nConnection: close\r\n\r\n{body}",body.len());
                socket.write_all(response.as_bytes()).unwrap();
                // Content-Length completes the response. Let the client close
                // before dropping the socket; avoid Windows half-close resets.
                let mut tail = Vec::new();
                let _ = socket.read_to_end(&mut tail);
                eprintln!(
                    "fixture completed {status}, request bytes {}",
                    request.len()
                );
            }
        });
        let p = Profile {
            id: "1".into(),
            source: format!("http://{address}/sub?token=never-show-this"),
            ..Default::default()
        };
        let settings = Settings {
            managed_port: Some(17890),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let result = fetch(&f.0, &settings, &asked(&p), None, &cancel).unwrap();
        assert_eq!(result.info.as_ref().unwrap().download, 34);
        assert_eq!(result.suggested_name.as_deref(), Some("server+name.yaml"));
        store.commit_profile(&p, &result.bytes, None).unwrap();
        let old = std::fs::read(f.0.join("profiles/1.yaml")).unwrap();
        let error = fetch(&f.0, &settings, &asked(&p), None, &cancel)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("403"));
        assert!(!error.contains("token"));
        assert_eq!(std::fs::read(f.0.join("profiles/1.yaml")).unwrap(), old);
        assert!(!f.0.join("updates/candidate-1.yaml").exists());
        server.join().unwrap();
    }

    #[test]
    #[ignore = "loopback stall and cancellation"]
    fn stalled_download_cancels_without_waiting_for_network_timeout() {
        use std::net::TcpListener;
        let f = Fixture::new();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (accepted, receive) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            accepted.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(5));
            drop(socket);
        });
        let mut jobs = Jobs::new(Arc::new(AtomicBool::new(false)));
        jobs.enqueue(Request {
            profile: Profile {
                id: "1".into(),
                source: format!("http://{address}/stall"),
                ..Default::default()
            },
            new: true,
            automatic: false,
            links: Vec::new(),
        })
        .unwrap();
        jobs.start(f.0.clone(), Settings::default(), None).unwrap();
        receive.recv_timeout(Duration::from_secs(5)).unwrap();
        let clock = Instant::now();
        jobs.shutdown();
        assert!(clock.elapsed() < Duration::from_secs(2));
        release.send(()).unwrap();
        server.join().unwrap();
    }
}
