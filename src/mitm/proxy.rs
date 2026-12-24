//! A local HTTP/1.1 interception proxy. It sits in front of mihomo's mixed port:
//! the browser's proxy points here, decrypted hosts are terminated with a
//! certificate from `ca::Authority`, and every request is forwarded to the
//! upstream through mihomo so routing, rules and DNS stay the core's job.
//!
//! The enabled modules' URL, header and body rewrites, map local, request
//! body mocks and request / response scripts apply here (`rewrite.rs`,
//! `script.rs`); HTTP/2 and WebSocket upgrades are not ported, and such a
//! request is still forwarded as HTTP/1.1.
use super::ca::Authority;
use super::rewrite::{self, Step};
use super::script;
use super::{base64, body, MitmAction, MitmBody, MitmExchange, MitmExchangeSummary};
use anyhow::{bail, Context, Result};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    path::PathBuf,
    str::FromStr,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MAX_HEAD: usize = 64 * 1024;
const MAX_SESSIONS: usize = 256;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How many decrypted upstream connections the request page can still match.
const MAX_LINKS: usize = 4096;

/// A decrypted session's connection to mihomo. mihomo records it as a
/// connection from `127.0.0.1:port`, which is how the request page finds the
/// requests that went over it (upstream's core records them on the
/// connection itself, `mitm.exchanges(connectionId)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The local port of the socket to mihomo.
    pub port: u16,
    pub host: String,
    pub target_port: u16,
    pub at: chrono::DateTime<chrono::Utc>,
    /// The captured request it carried, when capture was on.
    pub exchange: Option<i64>,
}

#[derive(Clone)]
pub struct Config {
    pub data: PathBuf,
    pub listen: SocketAddr,
    /// mihomo's mixed HTTP port; `None` dials the origin directly (tests).
    pub upstream: Option<SocketAddr>,
    /// `user:pass` for the upstream's authentication, when it asks for one.
    pub upstream_auth: Option<String>,
    /// Hostnames to decrypt, with the same leading `-` exclusion and `*` glob as
    /// the upstream list.
    pub decrypt: Vec<String>,
    pub capture: bool,
    pub capture_entries: usize,
    pub capture_bytes: usize,
    pub max_body: usize,
    /// Extra roots for the upstream side, on top of the Windows store.
    pub extra_roots: Vec<CertificateDer<'static>>,
}

pub struct Proxy {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    capture: Arc<Capture>,
    capturing: Arc<AtomicBool>,
    decrypt: Arc<Mutex<Vec<String>>>,
    module: Arc<Mutex<ModuleSettings>>,
    links: Arc<Mutex<VecDeque<Link>>>,
    certificate: super::MitmCertificate,
    scripts: Arc<script::Env>,
    /// Cron and event scripts; dropped before the listener stops.
    tasks: Option<super::tasks::Scheduler>,
}

impl Proxy {
    pub fn start(config: Config) -> Result<Self> {
        let authority = Arc::new(Authority::load_or_create(&config.data)?);
        let certificate = authority.info();
        let roots = Arc::new(root_store(&config.extra_roots)?);
        let capture = Arc::new(Capture::new(config.capture_entries, config.capture_bytes));
        let capturing = Arc::new(AtomicBool::new(config.capture));
        if config.capture {
            capture.restart();
        }
        let links = Arc::new(Mutex::new(VecDeque::new()));
        let decrypt = Arc::new(Mutex::new(config.decrypt.clone()));
        let module = Arc::new(Mutex::new(ModuleSettings::default()));
        let scripts = Arc::new(script::Env::new(config.data.join("mitm/script-store.json"), config.upstream));
        let listener = TcpListener::bind(config.listen)
            .with_context(|| format!("无法监听 MITM 端口 {}", config.listen))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let sessions = Arc::new(AtomicUsize::new(0));
        let shared = Arc::new(Shared {
            authority,
            roots,
            config: config.clone(),
            capture: capture.clone(),
            capturing: capturing.clone(),
            decrypt: decrypt.clone(),
            module: module.clone(),
            scripts: scripts.clone(),
            links: links.clone(),
        });
        let thread_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("mitm-proxy".into())
            .spawn(move || loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        if sessions.load(Ordering::Relaxed) >= MAX_SESSIONS {
                            drop(stream);
                            continue;
                        }
                        sessions.fetch_add(1, Ordering::Relaxed);
                        let shared = shared.clone();
                        let sessions = sessions.clone();
                        let _ = thread::Builder::new()
                            .name("mitm-session".into())
                            .stack_size(512 * 1024)
                            .spawn(move || {
                                let _guard = SessionGuard(sessions);
                                if let Err(error) = serve(stream, &shared) {
                                    #[cfg(test)]
                                    eprintln!("mitm session error: {error:#}");
                                }
                            });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(50)),
                }
            })
            .context("无法启动 MITM 线程")?;
        Ok(Self {
            address,
            stop,
            thread: Some(thread),
            capture,
            capturing,
            decrypt,
            module,
            links,
            certificate,
            scripts,
            tasks: None,
        })
    }

    /// Starts the cron and event scripts of the module settings set from now
    /// on, and fires `engine-started`.
    pub fn start_tasks(&mut self) {
        let module = self.module.clone();
        let source: super::tasks::Source = Arc::new(move || {
            module.lock().map(|m| m.rewrites.tasks().to_vec()).unwrap_or_default()
        });
        let scheduler = super::tasks::Scheduler::start(self.scripts.clone(), source);
        scheduler.event("engine-started");
        self.tasks = Some(scheduler);
    }

    /// Fires an event's scripts, such as `profile-reloaded`.
    pub fn event(&self, name: &str) {
        if let Some(tasks) = &self.tasks {
            tasks.event(name);
        }
    }

    /// mitm.runScript: the enabled modules' cron, event or generic script of
    /// this name, ready to run on another thread.
    pub fn task(&self, name: &str) -> Option<impl FnOnce() -> super::tasks::TaskOutput + Send + 'static> {
        let task = self.module.lock().ok()?.rewrites.tasks().iter().find(|t| t.name == name)?.clone();
        let env = self.scripts.clone();
        Some(move || super::tasks::run(&env, &task, None))
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn certificate(&self) -> super::MitmCertificate {
        self.certificate.clone()
    }

    pub fn capture(&self) -> Arc<Capture> {
        self.capture.clone()
    }

    pub fn set_capture(&self, enabled: bool) {
        // MitmExchangeList.since: turning capture on starts a new window.
        if enabled && !self.capturing.swap(true, Ordering::Relaxed) {
            self.capture.restart();
        }
        self.capturing.store(enabled, Ordering::Relaxed);
    }

    pub fn capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed)
    }

    /// The decrypted connection mihomo lists as opened from loopback
    /// `source_port` to `host:target_port` at `start`: the link of that port
    /// and target dialled nearest before it, within the dial timeout.
    pub fn link(&self, source_port: u16, host: &str, target_port: u16, start: chrono::DateTime<chrono::Utc>) -> Option<Link> {
        let links = self.links.lock().ok()?;
        find_link(links.iter(), source_port, host, target_port, start).cloned()
    }
    pub fn set_decrypt(&self, hosts: Vec<String>) -> Result<()> {
        *self.decrypt.lock().map_err(|_| anyhow::anyhow!("MITM 主机列表状态不可用"))? = hosts;
        Ok(())
    }
    /// The enabled modules' skip-server-cert-verify hosts and
    /// client-source-address (v0.9.4 5766b05).
    pub fn set_module(&self, settings: ModuleSettings) -> Result<()> {
        *self.module.lock().map_err(|_| anyhow::anyhow!("MITM 模块设置状态不可用"))? = settings;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleSettings {
    /// Hosts whose server certificates are not verified.
    pub skip_verify: Vec<String>,
    /// The clients decrypted for; empty decrypts for every client.
    pub client_source: Vec<String>,
    /// Mitm.decryptTls off: the CA is not trusted on this machine and
    /// decrypting regardless is off, so TLS passes through untouched.
    pub pass_tls: bool,
    /// The enabled modules' rewrite lists, compiled.
    pub rewrites: Arc<rewrite::Rules>,
}

/// client-source-address: an address or CIDR; a leading `-` excludes it.
pub fn client_allowed(entries: &[String], ip: std::net::IpAddr) -> bool {
    let matches = |entry: &str| {
        let entry = entry.trim();
        match entry.split_once('/') {
            Some((net, bits)) => match (net.parse::<std::net::IpAddr>(), bits.parse::<u32>()) {
                (Ok(std::net::IpAddr::V4(net)), Ok(bits)) if bits <= 32 => match ip {
                    std::net::IpAddr::V4(ip) => bits == 0 || (u32::from(ip) ^ u32::from(net)) >> (32 - bits) == 0,
                    _ => false,
                },
                (Ok(std::net::IpAddr::V6(net)), Ok(bits)) if bits <= 128 => match ip {
                    std::net::IpAddr::V6(ip) => bits == 0 || (u128::from(ip) ^ u128::from(net)) >> (128 - bits) == 0,
                    _ => false,
                },
                _ => false,
            },
            None => entry.parse::<std::net::IpAddr>().is_ok_and(|e| e == ip),
        }
    };
    let mut includes = false;
    let mut included = false;
    for entry in entries.iter().flat_map(|e| e.split(',')).map(str::trim).filter(|e| !e.is_empty()) {
        match entry.strip_prefix('-') {
            Some(excluded) if matches(excluded) => return false,
            Some(_) => {}
            None => {
                includes = true;
                included |= matches(entry);
            }
        }
    }
    !includes || included
}

/// skip-server-cert-verify: the handshake's signatures are still checked,
/// only the certificate chain and name are not.
#[derive(Debug)]
struct NoVerify(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.tasks = None;
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct SessionGuard(Arc<AtomicUsize>);
impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Shared {
    authority: Arc<Authority>,
    roots: Arc<RootCertStore>,
    config: Config,
    capture: Arc<Capture>,
    capturing: Arc<AtomicBool>,
    decrypt: Arc<Mutex<Vec<String>>>,
    module: Arc<Mutex<ModuleSettings>>,
    scripts: Arc<script::Env>,
    links: Arc<Mutex<VecDeque<Link>>>,
}

impl Shared {
    fn link(&self, link: Link) {
        if let Ok(mut links) = self.links.lock() {
            if links.len() >= MAX_LINKS {
                links.pop_front();
            }
            links.push_back(link);
        }
    }
}

/// [`Proxy::link`]: mihomo opens its connection after reading the CONNECT the
/// link is recorded before, so it starts no earlier than a second before
/// (clock steps) and no later than the dial timeout after.
pub fn find_link<'a>(
    links: impl DoubleEndedIterator<Item = &'a Link>,
    source_port: u16,
    host: &str,
    target_port: u16,
    start: chrono::DateTime<chrono::Utc>,
) -> Option<&'a Link> {
    let early = chrono::Duration::seconds(1);
    let late = chrono::Duration::from_std(CONNECT_TIMEOUT).unwrap_or_default();
    links
        .rev()
        .filter(|l| l.port == source_port && l.target_port == target_port && l.host.eq_ignore_ascii_case(host))
        .filter(|l| start >= l.at - early && start <= l.at + late)
        .min_by_key(|l| (start - l.at).num_milliseconds().abs())
}

fn root_store(extra: &[CertificateDer<'static>]) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for certificate in native.certs {
        let _ = roots.add(certificate);
    }
    for certificate in extra {
        roots.add(certificate.clone())?;
    }
    if roots.is_empty() {
        bail!("没有可用的上游根证书，无法验证目标服务器");
    }
    Ok(roots)
}

fn serve(mut client: TcpStream, shared: &Shared) -> Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(30)))?;
    client.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::with_capacity(1, client.try_clone()?);
    let head = read_head(&mut reader)?.context("客户端未发送请求")?;
    let mut parts = head.line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if !method.eq_ignore_ascii_case("CONNECT") {
        return plain(client, reader, head, shared);
    }
    drop(reader);
    let (host, port) = split_target(target)?;
    let decrypt = shared
        .decrypt
        .lock()
        .map_err(|_| anyhow::anyhow!("MITM 主机列表状态不可用"))?
        .clone();
    let module = shared
        .module
        .lock()
        .map_err(|_| anyhow::anyhow!("MITM 模块设置状态不可用"))?
        .clone();
    let client_ip = client.peer_addr().map(|a| a.ip()).ok();
    if module.pass_tls || !decrypts(&decrypt, &host) || !client_ip.is_none_or(|ip| client_allowed(&module.client_source, ip)) {
        return tunnel(client, target, shared);
    }
    #[cfg(not(test))]
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    #[cfg(test)]
    {
        // Attribute the CONNECT response without recording URLs, bodies or keys.
        eprintln!(
            "native CONNECT accepted: local={:?}, peer={:?}",
            client.local_addr(),
            client.peer_addr()
        );
        client.write_all(
            b"HTTP/1.1 200 Connection Established\r\nX-FlClash-RS-Test-Connect: native\r\n\r\n",
        )?;
    }
    client.flush()?;
    let issued = shared.authority.issue(&host)?;
    let app = shared.capturing.load(Ordering::Relaxed).then(|| super::owner::app_of(&client)).flatten();
    let tls = server_tls(&issued, client)?;
    let mut stream = Buffered::new(tls);
    let request = read_head(&mut stream)?.context("TLS 内没有请求")?;
    let started = Instant::now();
    let start = chrono::Utc::now();
    let mut request_parts = request.line.split_whitespace();
    let method = request_parts.next().unwrap_or("").to_string();
    let target = request_parts.next().unwrap_or("/").to_string();
    let (_, url) = request_path(&target, &host, port);
    let framing = request_framing(&request)?;
    let mut rw = Rewriting::new(module.rewrites.clone(), shared.scripts.clone(), &method, &url, &request.headers);
    let step = rw.request();
    let mut record = ExchangeStart {
        started,
        start: start.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        method: method.clone(),
        url: rw.request.url.clone(),
        original_url: rw.original_url(&url),
        request_header: header_map(&rw.request.headers),
        request: Vec::new(),
        actions: Vec::new(),
        app,
    };
    let live = shared
        .capturing
        .load(Ordering::Relaxed)
        .then(|| shared.capture.begin(&record, shared.config.max_body));
    let outcome = match step {
        Step::Respond(reply) => local_reply(&mut stream, &request, framing, &method, reply, shared.config.max_body),
        Step::Forward => forward(&request, framing, shared, &mut stream, live.as_ref(), &mut rw),
    };
    record.actions = std::mem::take(&mut rw.actions);
    match outcome {
        Ok(response) => {
            record.request = response.request_body.clone();
            write_response(&mut stream, &response)?;
            if let Some(live) = live {
                live.finish(record.finish_transfer(
                    response.request_total,
                    response.status,
                    &response.headers,
                    response.body,
                    response.total,
                ));
            }
        }
        Err(error) => {
            if error.downcast_ref::<ResponseStarted>().is_some() {
                return Err(error);
            }
            let message = format!("MITM 转发失败：{error}");
            if let Some(live) = live {
                let summary = record.finish(0, &[], Vec::new(), &message);
                live.finish(summary);
            }
            respond_error(&mut stream, 502, &message)?;
        }
    }
    stream.get_mut().conn.send_close_notify();
    let _ = stream.flush();
    // Drain the client's close_notify so Windows does not reset the socket for
    // unread data after a clean TLS shutdown.
    let _ = stream
        .get_mut()
        .sock
        .set_read_timeout(Some(Duration::from_millis(250)));
    let mut sink = [0u8; 1024];
    loop {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}
fn plain(
    client: TcpStream,
    reader: BufReader<TcpStream>,
    request: Head,
    shared: &Shared,
) -> Result<()> {
    let result = plain_inner(client, reader, request, shared);
    #[cfg(test)]
    if let Err(error) = &result {
        eprintln!("plain error: {error:#}");
    }
    result
}

fn plain_inner(
    mut client: TcpStream,
    mut reader: BufReader<TcpStream>,
    request: Head,
    shared: &Shared,
) -> Result<()> {
    let target = request
        .line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let url = match url::Url::parse(&target) {
        Ok(url) => url,
        Err(error) => {
            respond_error(&mut client, 400, &format!("HTTP 代理请求目标无效：{error}"))?;
            return Ok(());
        }
    };
    if url.scheme() != "http" {
        respond_error(&mut client, 400, "非 CONNECT 的 HTTPS 请求不受支持")?;
        return Ok(());
    }
    let framing = request_framing(&request)?;
    let method = request.line.split_whitespace().next().unwrap_or("GET");
    let started = Instant::now();
    let start = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let rules = shared.module.lock().map(|m| m.rewrites.clone()).unwrap_or_default();
    let mut rw = Rewriting::new(rules, shared.scripts.clone(), method, &target, &request.headers);
    let step = rw.request();
    let mut record = ExchangeStart {
        started,
        start,
        method: method.to_string(),
        url: rw.request.url.clone(),
        original_url: rw.original_url(&target),
        request_header: header_map(&rw.request.headers),
        request: Vec::new(),
        actions: Vec::new(),
        app: shared.capturing.load(Ordering::Relaxed).then(|| super::owner::app_of(&client)).flatten(),
    };
    let live = shared
        .capturing
        .load(Ordering::Relaxed)
        .then(|| shared.capture.begin(&record, shared.config.max_body));
    let outcome: Result<Response> = match step {
        Step::Respond(reply) => local_reply(&mut reader, &request, framing, method, reply, shared.config.max_body),
        Step::Forward => (|| {
        let mut buffered = rw.buffer_request(&mut Duplex(&mut reader, &mut client), &request, framing, shared.config.max_body)?;
        if let Some(reply) = rw.request_scripts(&mut buffered) {
            return match buffered {
                Some(body) => Ok(reply_response(reply, body, method)),
                None => local_reply(&mut reader, &request, framing, method, reply, shared.config.max_body),
            };
        }
        let next = url::Url::parse(&rw.request.url)?;
        if next.scheme() != "http" {
            bail!("改写后的 URL 不是 HTTP，无法在明文连接上转发");
        }
        let target = rw.request.url.clone();
        let host = next.host_str().unwrap_or("").to_string();
        let port = next.port_or_known_default().unwrap_or(80);
        let path = origin_form(&next);
        let framing = match &buffered {
            Some(body) if !body.is_empty() || !matches!(framing, RequestFraming::Empty) => RequestFraming::Fixed(body.len()),
            _ => framing,
        };
        let mut lines = vec![if shared.config.upstream.is_some() {
            format!("{method} {target} HTTP/1.1")
        } else {
            format!("{method} {path} HTTP/1.1")
        }];
        let mut has_host = false;
        for (name, value) in forwarded_headers(&rw.request.headers) {
            if name.eq_ignore_ascii_case("content-length")
                || name.eq_ignore_ascii_case("expect")
            {
                continue;
            }
            if name.eq_ignore_ascii_case("host") {
                has_host = true;
            }
            lines.push(format!("{name}: {value}"));
        }
        if !has_host {
            lines.push(format!("Host: {host}"));
        }
        lines.push("Connection: close".into());
        lines.extend(framing.headers());
        let mut upstream = match shared.config.upstream {
            Some(proxy) => TcpStream::connect_timeout(&proxy, CONNECT_TIMEOUT)
                .with_context(|| format!("无法连接上游代理 {proxy}"))?,
            None => TcpStream::connect_timeout(
                &(host.as_str(), port)
                    .to_socket_addrs()?
                    .next()
                    .context("无法解析上游主机")?,
                CONNECT_TIMEOUT,
            )?,
        };
        upstream.set_read_timeout(Some(Duration::from_secs(30)))?;
        upstream.set_write_timeout(Some(Duration::from_secs(30)))?;
        upstream.write_all(lines.join("\r\n").as_bytes())?;
        upstream.write_all(b"\r\n\r\n")?;
        let (request_body, request_total) = match buffered {
            Some(body) => {
                upstream.write_all(&body)?;
                let total = body.len();
                (body, total)
            }
            None => transfer_request(&mut reader, &mut upstream, &mut client, &request, framing, shared.config.max_body)?,
        };
        upstream.flush()?;
        let mut upstream = BufReader::new(upstream);
        let first_byte = response_first_byte(&mut upstream)?;
        let received = receive(&mut upstream, &mut client, method, shared.config.max_body, live.as_ref(), first_byte, &mut rw)?;
        Ok(Response {
            status: received.status,
            reason: received.reason,
            headers: received.headers,
            body: received.body,
            request_body,
            request_total,
            bodyless: method.eq_ignore_ascii_case("HEAD") || received.status == 204 || received.status == 304,
            streamed: received.streamed,
            total: received.total,
        })
    })(),
    };
    record.actions = std::mem::take(&mut rw.actions);
    let response = match outcome {
        Ok(response) => response,
        Err(error) => {
            if error.downcast_ref::<ResponseStarted>().is_some() {
                return Err(error);
            }
            #[cfg(test)]
            eprintln!("plain upstream error: {error:#}");
            if let Some(live) = live {
                live.finish(record.finish(0, &[], Vec::new(), "上游转发失败"));
            }
            respond_error(&mut client, 502, &format!("MITM 转发失败：{error}"))?;
            return Ok(());
        }
    };
    write_response(&mut client, &response)?;
    if let Some(live) = live {
        record.request = response.request_body.clone();
        live.finish(record.finish_transfer(
            response.request_total,
            response.status,
            &response.headers,
            response.body,
            response.total,
        ));
    }
    // A plain HTTP proxy connection is closed after one request. Send FIN
    // before dropping and drain what the client already queued, so Windows does
    // not turn the close into a reset.
    let _ = client.flush();
    let _ = client.shutdown(std::net::Shutdown::Write);
    let _ = client.set_read_timeout(Some(Duration::from_millis(100)));
    let mut sink = [0u8; 512];
    loop {
        match reader.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}
fn tunnel(mut client: TcpStream, target: &str, shared: &Shared) -> Result<()> {
    let (host, port) = split_target(target)?;
    let mut upstream = connect_target(shared.config.upstream, shared.config.upstream_auth.as_deref(), &host, port)?;
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    client.flush()?;
    client.set_read_timeout(None)?;
    client.set_write_timeout(None)?;
    upstream.set_read_timeout(None)?;
    upstream.set_write_timeout(None)?;
    let mut client_read = client.try_clone()?;
    let mut upstream_write = upstream.try_clone()?;
    let relay = thread::spawn(move || {
        let _ = std::io::copy(&mut client_read, &mut upstream_write);
        let _ = upstream_write.shutdown(std::net::Shutdown::Write);
    });
    let mut upstream_read = upstream;
    let _ = std::io::copy(&mut upstream_read, &mut client);
    let _ = client.shutdown(std::net::Shutdown::Write);
    let _ = relay.join();
    Ok(())
}

fn server_tls(
    issued: &super::ca::Issued,
    stream: TcpStream,
) -> Result<StreamOwned<ServerConnection, TcpStream>> {
    let certs = vec![CertificateDer::from(pem_der(&issued.cert_pem))];
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pem_der(&issued.key_pem)));
    let mut config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(StreamOwned::new(
        ServerConnection::new(Arc::new(config))?,
        stream,
    ))
}

fn client_tls(
    host: &str,
    port: u16,
    shared: &Shared,
    exchange: Option<i64>,
) -> Result<StreamOwned<ClientConnection, TcpStream>> {
    let stream = connect_target_with(shared.config.upstream, shared.config.upstream_auth.as_deref(), host, port, |local| {
        shared.link(Link { port: local, host: host.to_string(), target_port: port, at: chrono::Utc::now(), exchange });
    })?;
    let _ = stream.set_nodelay(true);
    let skip_verify = shared.module.lock().is_ok_and(|m| decrypts(&m.skip_verify, host));
    let mut config = if skip_verify {
        ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify(Arc::new(rustls::crypto::ring::default_provider()))))
            .with_no_client_auth()
    } else {
        ClientConfig::builder()
            .with_root_certificates(shared.roots.as_ref().clone())
            .with_no_client_auth()
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = match IpAddr::from_str(host) {
        Ok(ip) => ServerName::IpAddress(ip.into()),
        Err(_) => ServerName::try_from(host.to_string()).context("无效的上游主机名")?,
    };
    let mut stream = StreamOwned::new(ClientConnection::new(Arc::new(config), name)?, stream);
    while stream.conn.is_handshaking() {
        stream
            .conn
            .complete_io(&mut stream.sock)
            .context("上游 TLS 握手失败")?;
    }
    Ok(stream)
}

struct Response {
    status: u16,
    reason: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    streamed: bool,
    total: usize,
    request_body: Vec<u8>,
    request_total: usize,
    bodyless: bool,
}

fn response_first_byte<R: BufRead>(reader: &mut R) -> Result<Instant> {
    anyhow::ensure!(!reader.fill_buf()?.is_empty(), "上游未返回响应");
    Ok(Instant::now())
}
fn forward<W: Read + Write>(
    request: &Head,
    framing: RequestFraming,
    shared: &Shared,
    client: &mut W,
    live: Option<&LiveCapture<'_>>,
    rw: &mut Rewriting,
) -> Result<Response> {
    let method = request.line.split_whitespace().next().unwrap_or("GET");
    let mut buffered = rw.buffer_request(client, request, framing, shared.config.max_body)?;
    if let Some(reply) = rw.request_scripts(&mut buffered) {
        return match buffered {
            Some(body) => Ok(reply_response(reply, body, method)),
            None => local_reply(client, request, framing, method, reply, shared.config.max_body),
        };
    }
    let next = url::Url::parse(&rw.request.url)?;
    if next.scheme() != "https" {
        bail!("改写后的 URL 不是 HTTPS，无法在解密的连接上转发");
    }
    let host = next.host_str().unwrap_or("").to_string();
    let port = next.port_or_known_default().unwrap_or(443);
    let path = origin_form(&next);
    let (host, port, path) = (host.as_str(), port, path.as_str());
    let framing = match &buffered {
        Some(body) if !body.is_empty() || !matches!(framing, RequestFraming::Empty) => RequestFraming::Fixed(body.len()),
        _ => framing,
    };
    let tls = client_tls(host, port, shared, live.and_then(|l| l.id))?;
    let mut upstream = Buffered::new(tls);
    let mut lines = Vec::new();
    lines.push(format!("{method} {path} HTTP/1.1"));
    let mut has_host = false;
    for (name, value) in forwarded_headers(&rw.request.headers) {
        if name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("expect")
        {
            continue;
        }
        if name.eq_ignore_ascii_case("host") {
            has_host = true;
        }
        lines.push(format!("{name}: {value}"));
    }
    if !has_host {
        lines.push(format!("Host: {host}"));
    }
    let connection = request
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("connection"))
        .map(|(_, value)| value.to_ascii_lowercase())
        .unwrap_or_default();
    lines.push("Connection: close".into());
    lines.extend(framing.headers());
    let head = lines.join("\r\n") + "\r\n\r\n";
    upstream.write_all(head.as_bytes())?;
    let (request_body, request_total) = match buffered {
        Some(body) => {
            upstream.write_all(&body)?;
            let total = body.len();
            (body, total)
        }
        None => transfer_request_same(client, &mut upstream, request, framing, shared.config.max_body)?,
    };
    upstream.flush()?;
    let first_byte = response_first_byte(&mut upstream)?;
    let received = receive(&mut upstream, client, method, shared.config.max_body, live, first_byte, rw)?;
    let mut headers = received.headers;
    if connection.contains("close") {
        headers.push(("Connection".into(), "close".into()));
    }
    Ok(Response {
        status: received.status,
        reason: received.reason,
        headers,
        body: received.body,
        request_body,
        request_total,
        bodyless: method.eq_ignore_ascii_case("HEAD") || received.status == 204 || received.status == 304,
        streamed: received.streamed,
        total: received.total,
    })
}

/// The rewrites one request goes through, and what matched.
struct Rewriting {
    rules: Arc<rewrite::Rules>,
    env: Arc<script::Env>,
    request: rewrite::Request,
    actions: Vec<MitmAction>,
}

impl Rewriting {
    fn new(rules: Arc<rewrite::Rules>, env: Arc<script::Env>, method: &str, url: &str, headers: &[(String, String)]) -> Self {
        Self {
            rules,
            env,
            request: rewrite::Request { method: method.into(), url: url.into(), headers: headers.to_vec() },
            actions: Vec::new(),
        }
    }

    /// Runs one script and records it on the exchange.
    fn run_script(
        &mut self,
        rule: &rewrite::ScriptRule,
        request_body: Option<&[u8]>,
        response: Option<script::Response<'_>>,
    ) -> Option<script::Done> {
        let phase = if rule.response { "response" } else { "request" };
        let source = match std::fs::read_to_string(&rule.path) {
            Ok(source) => source,
            Err(_) => {
                self.actions.push(MitmAction { kind: "script".into(), phase: phase.into(), detail: format!("{}：无法读取脚本文件", rule.name), module: String::new() });
                return None;
            }
        };
        let output = script::run(
            &self.env,
            &script::Input {
                name: &rule.name,
                kind: if rule.response { "http-response" } else { "http-request" },
                source: &source,
                argument: &rule.argument,
                timeout: rule.timeout,
                binary: rule.binary,
                method: &self.request.method,
                url: &self.request.url,
                request_headers: &self.request.headers,
                request_body,
                response,
                event: None,
            },
        );
        let detail = match &output.error {
            Some(error) => format!("{}：{}", rule.name, error.lines().next().unwrap_or("")),
            None => rule.name.clone(),
        };
        self.actions.push(MitmAction { kind: "script".into(), phase: phase.into(), detail, module: String::new() });
        output.done
    }

    /// The request scripts in order; a script's own response ends the
    /// request. A script that needs the body runs only when it was held.
    fn request_scripts(&mut self, body: &mut Option<Vec<u8>>) -> Option<rewrite::Reply> {
        let rules = self.rules.clone();
        for rule in rules.request_scripts(&self.request) {
            let held = body.as_deref().filter(|b| rule.max_size.is_none_or(|limit| b.len() <= limit));
            if rule.requires_body && held.is_none() {
                continue;
            }
            let passed = held.filter(|_| rule.requires_body).map(<[u8]>::to_vec);
            let Some(done) = self.run_script(rule, passed.as_deref(), None) else { continue };
            if let Some(response) = done.response {
                // The script answered: its record says so, as upstream's answer does.
                if let Some(last) = self.actions.last_mut() {
                    last.phase = "answer".into();
                }
                return Some(rewrite::Reply {
                    status: response.status.unwrap_or(200),
                    headers: response.headers.unwrap_or_default(),
                    body: response.body.unwrap_or_default(),
                });
            }
            if let Some(url) = done.url.filter(|u| url::Url::parse(u).is_ok()) {
                self.request.url = url;
            }
            if let Some(headers) = done.headers {
                self.request.headers = headers;
            }
            if let (Some(next), Some(held)) = (done.body, body.as_mut()) {
                *held = next;
            }
        }
        None
    }

    /// The response scripts in order, over the head and, when it was held,
    /// the decoded body; true when a script replaced the body.
    fn response_scripts(&mut self, head: &mut Head, mut body: Option<&mut Vec<u8>>) -> bool {
        let rules = self.rules.clone();
        let mut changed = false;
        for rule in rules.response_scripts(&self.request, &head.line, &head.headers) {
            let held = body.as_deref().filter(|b| rule.max_size.is_none_or(|limit| b.len() <= limit));
            if rule.requires_body && held.is_none() {
                continue;
            }
            let passed = held.filter(|_| rule.requires_body).cloned();
            let status = head.line.split_whitespace().nth(1).and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
            let headers = head.headers.clone();
            let Some(done) = self.run_script(rule, None, Some((status, &headers, passed.as_deref()))) else { continue };
            if let Some(status) = done.status {
                head.line = format!("HTTP/1.1 {status} {}", reason_phrase(status));
            }
            if let Some(mut next) = done.headers {
                // The framing stays the origin's, which the body still follows.
                next.retain(|(n, _)| !n.eq_ignore_ascii_case("content-length") && !n.eq_ignore_ascii_case("transfer-encoding"));
                next.extend(headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("content-length") || n.eq_ignore_ascii_case("transfer-encoding")).cloned());
                head.headers = next;
            }
            if let (Some(next), Some(held)) = (done.body, body.as_mut()) {
                **held = next;
                changed = true;
            }
        }
        changed
    }
    fn request(&mut self) -> Step {
        if self.rules.is_empty() {
            return Step::Forward;
        }
        self.rules.request(&mut self.request, &mut self.actions)
    }
    fn original_url(&self, url: &str) -> String {
        if self.request.url == url { String::new() } else { url.into() }
    }
    /// The whole request body when a mock or body rewrite applies and it
    /// fits the limit, rewritten; `None` streams it as it is.
    fn buffer_request<S: Read + Write>(
        &mut self,
        client: &mut S,
        head: &Head,
        framing: RequestFraming,
        limit: usize,
    ) -> Result<Option<Vec<u8>>> {
        if self.rules.is_empty() || !self.rules.wants_request_body(&self.request) {
            return Ok(None);
        }
        if matches!(framing, RequestFraming::Fixed(n) if n > limit) {
            return Ok(None);
        }
        if expects_continue(head) {
            client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
            client.flush()?;
        }
        let mut body = match framing {
            RequestFraming::Empty => Vec::new(),
            RequestFraming::Fixed(n) => {
                let mut body = vec![0; n];
                client.read_exact(&mut body)?;
                body
            }
            RequestFraming::Chunked => read_chunked(client, limit)?,
        };
        self.rules.request_body(&mut self.request, &mut body, &mut self.actions);
        Ok(Some(body))
    }
}

/// A reader and a writer as one stream, for the plain path's split socket.
struct Duplex<'a, R, W>(&'a mut R, &'a mut W);
impl<R: Read, W> Read for Duplex<'_, R, W> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}
impl<R, W: Write> Write for Duplex<'_, R, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.1.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.1.flush()
    }
}

fn origin_form(url: &url::Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "",
    }
}

/// A rewrite's own reply. The request body is read and dropped first, unless
/// the client is still waiting for 100 Continue.
fn local_reply<R: Read>(
    reader: &mut R,
    request: &Head,
    framing: RequestFraming,
    method: &str,
    reply: rewrite::Reply,
    limit: usize,
) -> Result<Response> {
    let (request_body, request_total) = if expects_continue(request) {
        (Vec::new(), 0)
    } else {
        upload_body(reader, &mut std::io::sink(), framing, limit)?
    };
    let mut response = reply_response(reply, request_body, method);
    response.request_total = request_total;
    Ok(response)
}

fn reply_response(reply: rewrite::Reply, request_body: Vec<u8>, method: &str) -> Response {
    let total = reply.body.len();
    let request_total = request_body.len();
    Response {
        status: reply.status,
        reason: reason_phrase(reply.status).into(),
        headers: reply.headers,
        body: reply.body,
        request_body,
        request_total,
        bodyless: method.eq_ignore_ascii_case("HEAD") || reply.status == 204 || reply.status == 304,
        streamed: false,
        total,
    }
}

struct Received {
    status: u16,
    reason: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    streamed: bool,
    total: usize,
}

/// The origin's response: its head after the response header rewrites, and
/// its body streamed, or held and rewritten when a body rewrite applies.
fn receive<R: BufRead, W: Write>(
    upstream: &mut R,
    client: &mut W,
    method: &str,
    limit: usize,
    live: Option<&LiveCapture<'_>>,
    first_byte: Instant,
    rw: &mut Rewriting,
) -> Result<Received> {
    let mut response = read_final_head(upstream)?;
    let rewriting = !rw.rules.is_empty();
    if rewriting {
        rw.rules.response_head(&rw.request, &response.line, &mut response.headers, &mut rw.actions);
    }
    let buffer = rewriting && rw.rules.wants_response_body(&rw.request, &response.line, &response.headers);
    if rewriting && !buffer {
        rw.response_scripts(&mut response, None);
    }
    let status_of = |line: &str| -> (u16, String) {
        let mut parts = line.splitn(3, ' ');
        let _version = parts.next();
        let status = parts.next().and_then(|value| value.parse().ok()).unwrap_or(0);
        (status, parts.next().unwrap_or("").to_string())
    };
    if let Some(live) = live {
        live.response(status_of(&response.line).0, &response.headers, first_byte);
    }
    let (body, streamed, total) = if buffer {
        rewrite_response_body(upstream, client, &mut response, method, limit, rw)?
    } else {
        response_body(upstream, client, &response, method, limit)?
    };
    let (status, reason) = status_of(&response.line);
    Ok(Received { status, reason, headers: response.headers, body, streamed, total })
}

/// Holds a body up to the limit to rewrite it; a larger one is sent on as
/// it arrives, unchanged.
fn rewrite_response_body<R: Read, W: Write>(
    reader: &mut R,
    client: &mut W,
    head: &mut Head,
    method: &str,
    limit: usize,
    rw: &mut Rewriting,
) -> Result<(Vec<u8>, bool, usize)> {
    let status = head.line.split_whitespace().nth(1).and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    let chunked = head.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding"));
    let length = head
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok());
    let bodyless = method.eq_ignore_ascii_case("HEAD") || status == 204 || status == 304 || (100..200).contains(&status);
    if bodyless || (!chunked && length.is_some_and(|n| n > limit)) {
        rw.response_scripts(head, None);
        return response_body(reader, client, head, method, limit);
    }
    let mut source: Box<dyn Read + '_> = if chunked {
        Box::new(Dechunk { inner: &mut *reader, left: 0, done: false })
    } else if let Some(length) = length {
        Box::new((&mut *reader).take(length as u64))
    } else {
        Box::new(&mut *reader)
    };
    let mut body = Vec::new();
    (&mut source).take(limit as u64 + 1).read_to_end(&mut body).context("读取响应 body 失败")?;
    if let Some(length) = length.filter(|_| !chunked) {
        anyhow::ensure!(body.len() == length, "上游响应 body 提前结束");
    }
    if body.len() > limit {
        rw.response_scripts(head, None);
        let mut wire = format!("{}\r\n", head.line);
        for (name, value) in forwarded_headers(&head.headers) {
            if !name.eq_ignore_ascii_case("content-length") {
                wire.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        wire.push_str("Connection: close\r\n\r\n");
        let total = (|| -> Result<usize> {
            client.write_all(wire.as_bytes())?;
            client.write_all(&body)?;
            let rest = std::io::copy(&mut source, client)? as usize;
            client.flush()?;
            Ok(body.len() + rest)
        })()
        .map_err(ResponseStarted)?;
        body.truncate(limit + 1);
        return Ok((body, true, total));
    }
    drop(source);
    let encoding = head
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-encoding"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    match rewrite::decode(&encoding, &body) {
        Some(mut decoded) => {
            let rewritten = rw.rules.response_body(&rw.request, &head.line, &head.headers, &mut decoded, &mut rw.actions);
            let scripted = rw.response_scripts(head, Some(&mut decoded));
            if rewritten || scripted {
                body = decoded;
                head.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("content-encoding"));
            }
        }
        None => {
            rw.response_scripts(head, None);
        }
    }
    let total = body.len();
    Ok((body, false, total))
}

/// A chunked body, decoded as it is read.
struct Dechunk<R> {
    inner: R,
    left: usize,
    done: bool,
}
impl<R: Read> Read for Dechunk<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let invalid = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut line = String::new();
            read_line_bytes(&mut self.inner, &mut line).map_err(|e| invalid(&e.to_string()))?;
            if !line.ends_with("\r\n") {
                return Err(invalid("chunk 长度行提前结束"));
            }
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| invalid("无效的 chunk 长度"))?;
            if size == 0 {
                loop {
                    let mut trailer = String::new();
                    if read_line_bytes(&mut self.inner, &mut trailer).map_err(|e| invalid(&e.to_string()))? == 0
                        || trailer == "\r\n"
                    {
                        break;
                    }
                }
                self.done = true;
                return Ok(0);
            }
            self.left = size;
        }
        let want = buf.len().min(self.left);
        let n = self.inner.read(&mut buf[..want])?;
        if n == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "chunk body 提前结束"));
        }
        self.left -= n;
        if self.left == 0 {
            let mut crlf = [0; 2];
            self.inner.read_exact(&mut crlf)?;
            if crlf != *b"\r\n" {
                return Err(invalid("chunk 结束符无效"));
            }
        }
        Ok(n)
    }
}
#[derive(Clone, Copy)]
enum RequestFraming {
    Empty,
    Fixed(usize),
    Chunked,
}
impl RequestFraming {
    fn headers(self) -> Vec<String> {
        match self {
            Self::Empty => vec![],
            Self::Fixed(n) => vec![format!("Content-Length: {n}")],
            Self::Chunked => vec!["Transfer-Encoding: chunked".into()],
        }
    }
}
fn request_framing(head: &Head) -> Result<RequestFraming> {
    let lengths: Vec<_> = head
        .headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .collect();
    let encodings: Vec<_> = head
        .headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding"))
        .collect();
    if !encodings.is_empty() {
        if !lengths.is_empty()
            || encodings.len() != 1
            || !encodings[0].1.eq_ignore_ascii_case("chunked")
        {
            bail!("请求传输编码冲突或不受支持");
        }
        return Ok(RequestFraming::Chunked);
    }
    if lengths.len() > 1 {
        bail!("重复的 Content-Length");
    }
    if let Some((_, v)) = lengths.first() {
        if v.is_empty() || !v.bytes().all(|c| c.is_ascii_digit()) {
            bail!("无效的 Content-Length");
        }
        return Ok(RequestFraming::Fixed(v.parse()?));
    }
    Ok(RequestFraming::Empty)
}
fn expects_continue(head: &Head) -> bool {
    head.headers
        .iter()
        .any(|(n, v)| n.eq_ignore_ascii_case("expect") && v.eq_ignore_ascii_case("100-continue"))
}
fn transfer_request<R: Read, W: Write, C: Write>(
    reader: &mut R,
    upstream: &mut W,
    client: &mut C,
    head: &Head,
    framing: RequestFraming,
    limit: usize,
) -> Result<(Vec<u8>, usize)> {
    upstream.flush()?;
    if expects_continue(head) {
        client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        client.flush()?;
    }
    upload_body(reader, upstream, framing, limit)
}
fn transfer_request_same<C: Read + Write, W: Write>(
    client: &mut C,
    upstream: &mut W,
    head: &Head,
    framing: RequestFraming,
    limit: usize,
) -> Result<(Vec<u8>, usize)> {
    upstream.flush()?;
    if expects_continue(head) {
        client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        client.flush()?;
    }
    upload_body(client, upstream, framing, limit)
}
fn upload_body<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    framing: RequestFraming,
    limit: usize,
) -> Result<(Vec<u8>, usize)> {
    match framing {
        RequestFraming::Empty => Ok((Vec::new(), 0)),
        RequestFraming::Fixed(n) => Ok((copy_prefix(reader, writer, n, limit)?, n)),
        RequestFraming::Chunked => {
            let mut prefix = Vec::new();
            let mut total = 0usize;
            loop {
                let mut line = String::new();
                read_line_bytes(reader, &mut line)?;
                if !line.ends_with("\r\n") {
                    bail!("上传 chunk 长度行提前结束");
                }
                let n = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)?;
                writer.write_all(line.as_bytes())?;
                if n == 0 {
                    let mut count = 0usize;
                    loop {
                        let mut trailer = String::new();
                        read_line_bytes(reader, &mut trailer)?;
                        count += trailer.len();
                        if count > MAX_HEAD || !trailer.ends_with("\r\n") {
                            bail!("上传 trailers 无效");
                        }
                        writer.write_all(trailer.as_bytes())?;
                        if trailer == "\r\n" {
                            break;
                        }
                    }
                    writer.flush()?;
                    break;
                }
                let room = limit.saturating_add(1).saturating_sub(prefix.len());
                let captured = copy_prefix(reader, writer, n, room.saturating_sub(1))?;
                prefix.extend_from_slice(&captured[..captured.len().min(room)]);
                total = total.checked_add(n).context("上传大小溢出")?;
                let mut end = [0; 2];
                reader.read_exact(&mut end)?;
                if end != *b"\r\n" {
                    bail!("上传 chunk 结束符无效");
                }
                writer.write_all(&end)?;
            }
            Ok((prefix, total))
        }
    }
}

// Fixed-length large responses are forwarded incrementally; the extra retained
// byte lets capture_body mark truncation without retaining the entire payload.
fn copy_prefix<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    length: usize,
    limit: usize,
) -> Result<Vec<u8>> {
    let mut remaining = length;
    let mut capture = Vec::new();
    let mut buffer = [0u8; 32 * 1024];
    while remaining > 0 {
        let want = remaining.min(buffer.len());
        let n = reader.read(&mut buffer[..want])?;
        if n == 0 {
            bail!("上游响应 body 提前结束");
        }
        writer.write_all(&buffer[..n])?;
        let keep = n.min(limit.saturating_add(1).saturating_sub(capture.len()));
        capture.extend_from_slice(&buffer[..keep]);
        remaining -= n;
    }
    writer.flush()?;
    Ok(capture)
}

// Stream decoded chunks or an EOF-delimited response, retaining only a prefix.
fn stream_unbounded<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    chunked: bool,
    limit: usize,
) -> Result<(Vec<u8>, usize)> {
    let mut prefix = Vec::new();
    let mut total = 0usize;
    let mut buffer = [0u8; 32768];
    loop {
        let mut remaining = if chunked {
            let mut line = String::new();
            read_line_bytes(reader, &mut line)?;
            if !line.ends_with("\r\n") {
                bail!("chunk 长度行提前结束");
            }
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)?;
            if size == 0 {
                let mut trailers = 0;
                loop {
                    let mut line = String::new();
                    read_line_bytes(reader, &mut line)?;
                    trailers += line.len();
                    if trailers > MAX_HEAD {
                        bail!("trailers 过长");
                    }
                    if !line.ends_with("\r\n") {
                        bail!("trailers 提前结束");
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                break;
            }
            size
        } else {
            usize::MAX
        };
        while remaining > 0 {
            let want = remaining.min(buffer.len());
            let n = reader.read(&mut buffer[..want])?;
            if n == 0 {
                if chunked {
                    bail!("chunk body 提前结束");
                }
                writer.flush()?;
                return Ok((prefix, total));
            }
            writer.write_all(&buffer[..n])?;
            total = total.checked_add(n).context("响应长度溢出")?;
            let keep = n.min(limit.saturating_add(1).saturating_sub(prefix.len()));
            prefix.extend_from_slice(&buffer[..keep]);
            remaining -= n;
        }
        let mut crlf = [0; 2];
        reader.read_exact(&mut crlf)?;
        if crlf != *b"\r\n" {
            bail!("chunk 结束符无效");
        }
    }
    writer.flush()?;
    Ok((prefix, total))
}

#[derive(Debug)]
struct ResponseStarted(anyhow::Error);
impl std::fmt::Display for ResponseStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "响应转发中断：{}", self.0)
    }
}
impl std::error::Error for ResponseStarted {}

fn response_body<R: Read, W: Write>(
    reader: &mut R,
    client: &mut W,
    head: &Head,
    method: &str,
    limit: usize,
) -> Result<(Vec<u8>, bool, usize)> {
    let status = head
        .line
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(0);
    if method.eq_ignore_ascii_case("HEAD")
        || status == 204
        || status == 304
        || (100..200).contains(&status)
    {
        return Ok((Vec::new(), false, 0));
    }
    let chunked = head
        .headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding"));
    let length = head
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok());
    if chunked || length.is_none() {
        let mut wire = format!("{}\r\n", head.line);
        for (name, value) in forwarded_headers(&head.headers) {
            if !name.eq_ignore_ascii_case("content-length") {
                wire.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        wire.push_str("Connection: close\r\n\r\n");
        client
            .write_all(wire.as_bytes())
            .map_err(|e| ResponseStarted(e.into()))?;
        let (prefix, total) =
            stream_unbounded(reader, client, chunked, limit).map_err(ResponseStarted)?;
        return Ok((prefix, true, total));
    }
    if !chunked {
        if let Some(length) = length.filter(|n| *n > limit) {
            let mut wire = format!("{}\r\n", head.line);
            for (name, value) in forwarded_headers(&head.headers) {
                if !name.eq_ignore_ascii_case("content-length") {
                    wire.push_str(&format!("{name}: {value}\r\n"));
                }
            }
            wire.push_str(&format!(
                "Content-Length: {length}\r\nConnection: close\r\n\r\n"
            ));
            client
                .write_all(wire.as_bytes())
                .map_err(|e| ResponseStarted(e.into()))?;
            return Ok((
                copy_prefix(reader, client, length, limit).map_err(ResponseStarted)?,
                true,
                length,
            ));
        }
    }
    let body = read_body(reader, head, limit, true)?;
    let total = body.len();
    Ok((body, false, total))
}

fn write_response<W: Write>(stream: &mut W, response: &Response) -> Result<()> {
    if response.streamed {
        return Ok(());
    }
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, response.reason);
    for (name, value) in forwarded_headers(&response.headers) {
        if name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("expect")
        {
            continue;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !response.bodyless {
        head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    } else if response.status != 204 {
        // HEAD / 304 may describe the selected representation without sending it.
        if let Some((_, length)) = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        {
            head.push_str(&format!("Content-Length: {length}\r\n"));
        }
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    if !response.bodyless {
        stream.write_all(&response.body)?;
    }
    stream.flush()?;
    Ok(())
}

fn respond_error<W: Write>(stream: &mut W, status: u16, message: &str) -> Result<()> {
    let body = message.as_bytes();
    let head = format!(
        "HTTP/1.1 {status} Error\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn connect_target(proxy: Option<SocketAddr>, auth: Option<&str>, host: &str, port: u16) -> Result<TcpStream> {
    connect_target_with(proxy, auth, host, port, |_| {})
}

/// `opened` gets the socket's local port once connected and before the
/// CONNECT is sent, so it runs before mihomo knows of the connection.
fn connect_target_with(
    proxy: Option<SocketAddr>,
    auth: Option<&str>,
    host: &str,
    port: u16,
    opened: impl FnOnce(u16),
) -> Result<TcpStream> {
    let mut stream = match proxy {
        Some(proxy) => {
            let mut stream = TcpStream::connect_timeout(&proxy, CONNECT_TIMEOUT)
                .with_context(|| format!("无法连接上游代理 {proxy}"))?;
            if let Ok(local) = stream.local_addr() {
                opened(local.port());
            }
            stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
            stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
            // inboundConfigOf's authentication: Basic over user:pass.
            let authorization = auth
                .map(|auth| format!("Proxy-Authorization: Basic {}\r\n", super::base64::encode(auth.as_bytes())))
                .unwrap_or_default();
            write!(
                stream,
                "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{authorization}\r\n"
            )?;
            stream.flush()?;
            let response = {
                let mut reader = BufReader::with_capacity(1, stream.try_clone()?);
                read_head(&mut reader)?.context("上游代理没有响应")?
            };
            let status = response
                .line
                .split_whitespace()
                .nth(1)
                .and_then(|value| value.parse::<u16>().ok())
                .unwrap_or(0);
            if status != 200 {
                bail!("上游代理拒绝 CONNECT {host}:{port}：{}", response.line);
            }
            stream
        }
        None => {
            let address = (host, port)
                .to_socket_addrs()?
                .next()
                .context("无法解析上游主机")?;
            let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
            if let Ok(local) = stream.local_addr() {
                opened(local.port());
            }
            stream
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    Ok(stream)
}

struct Head {
    line: String,
    headers: Vec<(String, String)>,
}

// Informational responses precede the actual response to this one request.
fn read_final_head<R: BufRead>(reader: &mut R) -> Result<Head> {
    for _ in 0..16 {
        let head = read_head(reader)?.context("上游没有最终响应")?;
        let code = head
            .line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .context("上游状态行无效")?;
        if code == 101 {
            bail!("当前 MITM 不支持连接升级");
        }
        if (200..600).contains(&code) {
            return Ok(head);
        }
        if !(100..200).contains(&code) {
            bail!("上游状态码无效");
        }
    }
    bail!("上游中间响应过多")
}

fn read_head<R: BufRead>(reader: &mut R) -> Result<Option<Head>> {
    let mut line = String::new();
    let mut total = 0usize;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        total += line.len();
        if total > MAX_HEAD {
            bail!("请求头超过 64 KiB");
        }
        if !line.trim().is_empty() {
            break;
        }
    }
    let line = line.trim_end_matches(['\r', '\n']).to_string();
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            bail!("请求头意外结束");
        }
        total += header.len();
        if total > MAX_HEAD {
            bail!("请求头超过 64 KiB");
        }
        let header = header.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    Ok(Some(Head { line, headers }))
}

fn read_body<R: Read>(
    reader: &mut R,
    head: &Head,
    limit: usize,
    eof_delimited: bool,
) -> Result<Vec<u8>> {
    if head.headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("transfer-encoding") && value.contains("chunked")
    }) {
        return read_chunked(reader, limit);
    }
    let length = head
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok());
    if let Some(length) = length {
        if length > limit {
            bail!("body 超过 {limit} 字节上限");
        }
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body)?;
        return Ok(body);
    }
    if eof_delimited {
        let mut body = Vec::new();
        reader
            .take(limit as u64 + 1)
            .read_to_end(&mut body)
            .context("读取响应 body 失败")?;
        if body.len() > limit {
            bail!("body 超过 {limit} 字节上限");
        }
        return Ok(body);
    }
    Ok(Vec::new())
}

fn read_chunked<R: Read>(reader: &mut R, limit: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut line = String::new();
        let mut bytes = [0u8; 1];
        loop {
            reader.read_exact(&mut bytes)?;
            line.push(bytes[0] as char);
            if line.ends_with("\r\n") {
                break;
            }
            if line.len() > 128 {
                bail!("chunk 长度行过长");
            }
        }
        let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or("").trim(), 16)
            .context("无效的 chunk 长度")?;
        if size == 0 {
            loop {
                let mut trailer = String::new();
                if read_line_bytes(reader, &mut trailer)? == 0 || trailer.trim().is_empty() {
                    break;
                }
            }
            break;
        }
        if body.len() + size > limit {
            bail!("body 超过 {limit} 字节上限");
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..])?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
    }
    Ok(body)
}

fn read_line_bytes<R: Read>(reader: &mut R, out: &mut String) -> Result<usize> {
    let mut total = 0usize;
    loop {
        let mut byte = [0u8; 1];
        if reader.read(&mut byte)? == 0 {
            return Ok(total);
        }
        total += 1;
        out.push(byte[0] as char);
        if out.ends_with("\r\n") {
            return Ok(total);
        }
        if total > MAX_HEAD {
            bail!("行超过 64 KiB");
        }
    }
}

fn header_map(headers: &[(String, String)]) -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    for (name, value) in headers {
        map.entry(name.clone())
            .or_insert_with(Vec::new)
            .push(value.clone());
    }
    map
}

// RFC 9110 section 7.6.1: Connection options name additional fields that
// belong to this hop. Scan all Connection lines before forwarding any field;
// retain the original header list separately for capture and export.
fn forwarded_headers(headers: &[(String, String)]) -> impl Iterator<Item = &(String, String)> {
    let options: HashSet<String> = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("connection"))
        .flat_map(|(_, value)| value.split(','))
        .map(|token| token.trim().to_ascii_lowercase())
        .filter(|token| !token.is_empty())
        .collect();
    headers.iter().filter(move |(name, _)| {
        !hop_by_hop(name) && !options.contains(&name.to_ascii_lowercase())
    })
}

fn hop_by_hop(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "proxy-connection"
            | "keep-alive"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "proxy-authorization"
    )
}

fn split_target(target: &str) -> Result<(String, u16)> {
    match target.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => Ok((
            host.trim_matches(['[', ']']).to_string(),
            port.parse().unwrap_or(443),
        )),
        _ => Ok((target.to_string(), 443)),
    }
}

fn request_path(target: &str, host: &str, port: u16) -> (String, String) {
    if let Ok(url) = url::Url::parse(target) {
        let path = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_string(),
        };
        return (path, target.to_string());
    }
    let url = if port == 443 {
        format!("https://{host}{target}")
    } else {
        format!("https://{host}:{port}{target}")
    };
    (target.to_string(), url)
}

/// The upstream list semantics: first match wins, `-host` excludes, `*` is a
/// glob. An empty list decrypts nothing.
pub fn decrypts(patterns: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    for pattern in patterns {
        let pattern = pattern.trim();
        if pattern.is_empty() || pattern.starts_with('#') {
            continue;
        }
        let (excluded, pattern) = match pattern.strip_prefix('-') {
            Some(rest) => (true, rest.trim()),
            None => (false, pattern),
        };
        if glob(pattern, &host) {
            return !excluded;
        }
    }
    false
}

fn glob(pattern: &str, host: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    if !pattern.contains('*') {
        return pattern == host;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = host;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if index == 0 {
            if !rest.starts_with(part) {
                return false;
            }
            rest = &rest[part.len()..];
        } else if index == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(position) => rest = &rest[position + part.len()..],
                None => return false,
            }
        }
    }
    true
}

fn pem_der(pem: &str) -> Vec<u8> {
    let encoded: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    base64::decode(&encoded)
}

/// A read-ahead wrapper that leaves buffered bytes for the body after a header.
struct Buffered<S> {
    inner: S,
    buffer: Vec<u8>,
    start: usize,
}

impl<S: Read> Buffered<S> {
    fn new(inner: S) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
            start: 0,
        }
    }
    fn fill(&mut self) -> std::io::Result<usize> {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        let mut chunk = [0u8; 8192];
        let read = self.inner.read(&mut chunk)?;
        self.buffer.extend_from_slice(&chunk[..read]);
        Ok(read)
    }
    fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }
}

impl<S: Read> Read for Buffered<S> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.start < self.buffer.len() {
            let available = &self.buffer[self.start..];
            let take = available.len().min(out.len());
            out[..take].copy_from_slice(&available[..take]);
            self.start += take;
            return Ok(take);
        }
        self.inner.read(out)
    }
}

impl<S: Write> Write for Buffered<S> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.inner.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<S: Read> BufRead for Buffered<S> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.start >= self.buffer.len() {
            let read = self.fill()?;
            if read == 0 {
                return Ok(&[]);
            }
        }
        Ok(&self.buffer[self.start..])
    }
    fn consume(&mut self, amount: usize) {
        self.start = (self.start + amount).min(self.buffer.len());
    }
}

#[derive(Clone)]
struct ExchangeStart {
    started: Instant,
    start: String,
    method: String,
    url: String,
    /// The URL before a `header` URL rewrite; empty when unchanged.
    original_url: String,
    request_header: BTreeMap<String, Vec<String>>,
    request: Vec<u8>,
    actions: Vec<MitmAction>,
    app: Option<super::MitmApp>,
}

struct Finished {
    detail: MitmExchange,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
}
impl ExchangeStart {
    fn finish_transfer(
        self,
        request_total: usize,
        status: u16,
        headers: &[(String, String)],
        body: Vec<u8>,
        total: usize,
    ) -> Finished {
        let mut record = self.finish_sized(status, headers, body, total);
        record.detail.request_size = request_total.min(i64::MAX as usize) as i64;
        record
    }
    fn finish_sized(
        self,
        status: u16,
        headers: &[(String, String)],
        body: Vec<u8>,
        total: usize,
    ) -> Finished {
        let mut record = self.finish(status, headers, body, "");
        record.detail.response_size = total.min(i64::MAX as usize) as i64;
        record
    }
    fn finish(
        self,
        status: u16,
        headers: &[(String, String)],
        response_body: Vec<u8>,
        error: &str,
    ) -> Finished {
        let duration = self.started.elapsed().as_millis() as i64;
        let request_size = self.request.len() as i64;
        let response_size = response_body.len() as i64;
        Finished {
            detail: MitmExchange {
                id: 0,
                start: self.start,
                pending: false,
                duration,
                ttfb: 0,
                method: self.method,
                url: self.url,
                original_url: self.original_url,
                proto: "HTTP/1.1".into(),
                status: status as i64,
                reason: String::new(),
                request_size,
                response_size,
                error: error.to_string(),
                connection: String::new(),
                connection_id: None,
                request_header: self.request_header,
                response_header: header_map(headers),
                actions: self.actions,
                route: None,
                app: self.app,
            },
            request_body: self.request,
            response_body,
        }
    }
}

/// Bounded exchange history. Entries and their bodies are dropped oldest-first
/// when either the count or the byte quota is reached.
pub struct Capture {
    inner: Mutex<Captured>,
    next: AtomicI64,
    entries: usize,
    bytes: usize,
}

struct Captured {
    order: VecDeque<i64>,
    records: HashMap<i64, Record>,
    bytes: usize,
    /// MitmExchangeList.since: when this capture window opened, moved on to
    /// the start of each request let go since.
    since: Option<String>,
}

struct Record {
    detail: MitmExchange,
    request_body: MitmBody,
    response_body: MitmBody,
    stored: usize,
}

/// Reserve the ID at request start and settle it on every exit path. Eviction
/// wins over a late completion; dropping a session must never leave it pending.
struct LiveCapture<'a> {
    capture: &'a Capture,
    id: Option<i64>,
    started: Instant,
    max_body: usize,
}

impl LiveCapture<'_> {
    fn response(&self, status: u16, headers: &[(String, String)], first_byte: Instant) {
        if let Ok(mut inner) = self.capture.inner.lock() {
            if let Some(record) = self.id.and_then(|id| inner.records.get_mut(&id)) {
                record.detail.status = status.into();
                record.detail.response_header = header_map(headers);
                record.detail.ttfb = first_byte
                    .saturating_duration_since(self.started)
                    .as_millis()
                    .min(i64::MAX as u128) as i64;
            }
        }
    }
    fn finish(mut self, finished: Finished) {
        if let Some(id) = self.id.take() {
            let mut record = Record::new(finished, id, self.max_body);
            if let Ok(mut inner) = self.capture.inner.lock() {
                // Do not resurrect an entry removed by either history quota.
                let Some(old) = inner.records.remove(&id) else {
                    return;
                };
                record.detail.ttfb = old.detail.ttfb;
                inner.bytes = inner.bytes.saturating_sub(old.stored) + record.stored;
                inner.records.insert(id, record);
                self.capture.trim(&mut inner);
            }
        }
    }
}

impl Drop for LiveCapture<'_> {
    fn drop(&mut self) {
        let Some(id) = self.id.take() else {
            return;
        };
        if let Ok(mut inner) = self.capture.inner.lock() {
            if let Some(record) = inner.records.get_mut(&id) {
                record.detail.pending = false;
                record.detail.duration =
                    self.started.elapsed().as_millis().min(i64::MAX as u128) as i64;
                record.detail.error = "交换中断（客户端或上游连接未正常完成）".into();
            }
        }
    }
}

impl Record {
    fn new(mut finished: Finished, id: i64, max_body: usize) -> Self {
        finished.detail.id = id;
        let request_body = capture_body(
            &finished.request_body,
            &finished.detail.request_header,
            max_body,
        );
        let response_body = capture_body(
            &finished.response_body,
            &finished.detail.response_header,
            max_body,
        );
        let stored = request_body.data.len() + response_body.data.len();
        Self {
            detail: finished.detail,
            request_body,
            response_body,
            stored,
        }
    }
}
/// Whether RFC 3339 time `a` is after `b`; an unreadable one is not.
fn later(a: &str, b: &str) -> bool {
    let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    matches!((at(a), at(b)), (Some(a), Some(b)) if a > b)
}

impl Capture {
    fn new(entries: usize, bytes: usize) -> Self {
        Self {
            inner: Mutex::new(Captured {
                order: VecDeque::new(),
                records: HashMap::new(),
                bytes: 0,
                since: None,
            }),
            next: AtomicI64::new(1),
            entries: entries.max(1),
            bytes: bytes.max(1),
        }
    }

    fn begin(&self, start: &ExchangeStart, max_body: usize) -> LiveCapture<'_> {
        let mut pending = start.clone().finish(0, &[], Vec::new(), "");
        pending.detail.pending = true;
        pending.detail.duration = 0;
        let id = self.insert(pending, max_body);
        LiveCapture {
            capture: self,
            id: Some(id),
            started: start.started,
            max_body,
        }
    }

    #[cfg(test)]
    fn push(&self, finished: Finished, max_body: usize) {
        self.insert(finished, max_body);
    }

    fn insert(&self, finished: Finished, max_body: usize) -> i64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let record = Record::new(finished, id, max_body);
        if let Ok(mut inner) = self.inner.lock() {
            inner.bytes += record.stored;
            inner.order.push_back(id);
            inner.records.insert(id, record);
            self.trim(&mut inner);
        }
        id
    }

    fn trim(&self, inner: &mut Captured) {
        while inner.order.len() > self.entries || inner.bytes > self.bytes {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            if let Some(removed) = inner.records.remove(&oldest) {
                inner.bytes = inner.bytes.saturating_sub(removed.stored);
                if inner.since.as_deref().is_none_or(|since| later(&removed.detail.start, since)) {
                    inner.since = Some(removed.detail.start);
                }
            }
        }
    }

    /// Capture turned on: requests before now were never recorded.
    fn restart(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.since = Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        }
    }

    pub fn since(&self) -> Option<String> {
        self.inner.lock().ok()?.since.clone()
    }

    pub fn summaries(&self) -> Vec<MitmExchangeSummary> {
        let inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return Vec::new(),
        };
        inner
            .order
            .iter()
            .filter_map(|id| inner.records.get(id))
            .map(|record| {
                let detail = &record.detail;
                MitmExchangeSummary {
                    id: detail.id,
                    start: detail.start.clone(),
                    pending: detail.pending,
                    duration: detail.duration,
                    method: detail.method.clone(),
                    url: detail.url.clone(),
                    status: detail.status,
                    request_size: detail.request_size,
                    response_size: detail.response_size,
                    error: detail.error.clone(),
                    host: crate::http_ui::host_of(&detail.url),
                    path: crate::http_ui::path_of(&detail.url),
                    status_class: String::new(),
                    kind: super::content_kind(super::body::header_value(&detail.response_header, "Content-Type")).into(),
                    rewritten: !detail.actions.is_empty(),
                    app: detail.app.clone(),
                    answer: super::answer_of(&detail.actions),
                    connection_id: None,
                    action_kinds: detail.actions.iter().fold(Vec::new(), |mut kinds, a| {
                        if !kinds.contains(&a.kind) {
                            kinds.push(a.kind.clone());
                        }
                        kinds
                    }),
                }
            })
            .collect()
    }

    pub fn exchange(&self, id: i64) -> Option<MitmExchange> {
        self.inner
            .lock()
            .ok()?
            .records
            .get(&id)
            .map(|record| record.detail.clone())
    }

    /// An export must not lose one body to eviction between separate lookups.
    pub fn snapshot(&self, id: i64) -> Option<(MitmExchange, MitmBody, MitmBody)> {
        let inner = self.inner.lock().ok()?;
        let record = inner.records.get(&id)?;
        Some((
            record.detail.clone(),
            record.request_body.clone(),
            record.response_body.clone(),
        ))
    }

    pub fn body(&self, id: i64, response: bool) -> Option<MitmBody> {
        let inner = self.inner.lock().ok()?;
        let record = inner.records.get(&id)?;
        Some(if response {
            record.response_body.clone()
        } else {
            record.request_body.clone()
        })
    }
}

fn capture_body(
    bytes: &[u8],
    headers: &BTreeMap<String, Vec<String>>,
    max_body: usize,
) -> MitmBody {
    if bytes.is_empty() {
        return MitmBody::default();
    }
    let truncated = bytes.len() > max_body;
    let slice = &bytes[..bytes.len().min(max_body)];
    MitmBody {
        data: base64::encode(slice),
        truncated,
        encoding: body::header_value(headers, "content-encoding").to_string(),
    }
}

/// A readable detail text for one captured exchange, shared by the UI and tests.
pub fn describe(capture: &Capture, id: i64) -> String {
    let Some(exchange) = capture.exchange(id) else {
        return "记录已不在缓存中（可能已被数量或字节上限清理）。".into();
    };
    let mut text = String::new();
    text.push_str(&format!("{} {}\n", exchange.method, exchange.url));
    text.push_str(&format!(
        "状态 {} · 耗时 {} ms · 请求 {} B · 响应 {} B\n",
        exchange.status, exchange.duration, exchange.request_size, exchange.response_size
    ));
    if !exchange.error.is_empty() {
        text.push_str(&format!("错误 {}\n", exchange.error));
    }
    if !exchange.connection.is_empty() {
        text.push_str(&format!("连接 {}\n", exchange.connection));
    }
    for action in &exchange.actions {
        text.push_str(&format!(
            "动作 {}{}{}\n",
            action.kind,
            if action.phase.is_empty() {
                String::new()
            } else {
                format!("（{}）", action.phase)
            },
            if action.detail.is_empty() {
                String::new()
            } else {
                format!("：{}", action.detail)
            }
        ));
    }
    text.push_str("\n请求头\n");
    append_headers(&mut text, &exchange.request_header);
    text.push_str("\n请求 body\n");
    append_body(&mut text, capture.body(id, false), &exchange.request_header);
    text.push_str("\n响应头\n");
    append_headers(&mut text, &exchange.response_header);
    text.push_str("\n响应 body\n");
    append_body(&mut text, capture.body(id, true), &exchange.response_header);
    text.chars().take(24_000).collect()
}

pub(super) fn append_headers(text: &mut String, headers: &BTreeMap<String, Vec<String>>) {
    if headers.is_empty() {
        text.push_str("（无）\n");
        return;
    }
    for (name, values) in headers {
        for value in values {
            text.push_str(name);
            text.push_str(": ");
            text.push_str(value);
            text.push('\n');
        }
    }
}

pub(super) fn append_body(text: &mut String, body: Option<MitmBody>, headers: &BTreeMap<String, Vec<String>>) {
    let Some(body) = body else {
        text.push_str("（无）\n");
        return;
    };
    if body.data.is_empty() && body.encoding.is_empty() {
        text.push_str("（空）\n");
        return;
    }
    let content_type = body::header_value(headers, "content-type");
    let content = body::read(&body, content_type);
    match content.kind {
        body::Kind::Text => {
            text.push_str(&content.text);
            if !content.text.ends_with('\n') {
                text.push('\n');
            }
        }
        body::Kind::Image => {
            text.push_str(&format!("（图片，{} 字节）\n", content.bytes.len()));
        }
        body::Kind::Binary => {
            if !body.encoding.is_empty() {
                text.push_str(&format!(
                    "（未解码的 {}，{} 字节）\n",
                    body.encoding,
                    content.bytes.len()
                ));
                return;
            }
            text.push_str(&format!("（二进制，{} 字节）\n", content.bytes.len()));
            for (line, offset) in (0..content.bytes.len().min(128)).step_by(16).enumerate() {
                text.push_str(&body::hex_line(&content.bytes, offset, 16));
                text.push('\n');
                if line >= 7 {
                    break;
                }
            }
        }
    }
    if content.truncated {
        text.push_str("（body 已截断）\n");
    }
}

#[cfg(test)]
#[path = "proxy_header_tests.rs"]
mod header_tests;

#[cfg(test)]
#[path = "proxy_rewrite_tests.rs"]
mod rewrite_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    // Only owned loopback TLS fixtures use this wrapper. Retain a bounded
    // encrypted record prefix so a bad record type can be diagnosed without
    // logging URLs, plaintext headers, bodies or certificate private keys.
    struct TraceSocket {
        stream: TcpStream,
        received: Vec<u8>,
    }
    impl Read for TraceSocket {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let count = self.stream.read(out)?;
            let keep = count.min(32usize.saturating_sub(self.received.len()));
            self.received.extend_from_slice(&out[..keep]);
            Ok(count)
        }
    }
    impl Write for TraceSocket {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.stream.write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.stream.flush()
        }
    }

    fn temporary() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flclash-mitm-proxy-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Local servers close immediately after a short response; Windows can turn
    /// that close into a reset even though every byte arrived. A test asserts on
    /// the bytes, so a reset after them is treated as end of stream.
    fn read_all(stream: &mut impl Read) -> String {
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 2048];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => bytes.extend_from_slice(&buffer[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => break,
                Err(error) => panic!("读取代理响应失败：{error}"),
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn the_hostname_list_uses_first_match_and_exclusions() {
        let patterns = vec![
            "-private.example.com".to_string(),
            "*.example.com".to_string(),
            "api.test".to_string(),
        ];
        assert!(decrypts(&patterns, "a.example.com"));
        assert!(!decrypts(&patterns, "private.example.com"));
        assert!(decrypts(&patterns, "api.test"));
        assert!(!decrypts(&patterns, "other.test"));
        assert!(!decrypts(&[], "api.test"));
        assert!(decrypts(&["*".into()], "anything.test"));
        assert!(!decrypts(
            &["-blocked.test".into(), "*".into()],
            "blocked.test"
        ));
    }

    #[test]
    fn an_unlisted_host_is_tunnelled_byte_for_byte() {
        let data = temporary();
        let echo = TcpListener::bind("127.0.0.1:0").unwrap();
        let echo_port = echo.local_addr().unwrap().port();
        let echo_thread = thread::spawn(move || {
            let (mut stream, _) = echo.accept().unwrap();
            let mut request = [0u8; 4];
            stream.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"ping");
            stream.write_all(b"pong").unwrap();
        });
        let proxy = Proxy::start(Config {
            data,
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: None,
            upstream_auth: None,
            decrypt: Vec::new(),
            capture: true,
            capture_entries: 10,
            capture_bytes: 1 << 20,
            max_body: 1 << 20,
            extra_roots: Vec::new(),
        })
        .unwrap();
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(format!("CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let response = read_head(&mut reader).unwrap().unwrap();
        assert!(response.line.contains("200"));
        client.write_all(b"ping").unwrap();
        let mut answer = [0u8; 4];
        reader.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"pong");
        echo_thread.join().unwrap();
        drop(reader);
        drop(client);
        drop(proxy);
        settle();
    }

    #[test]
    fn large_fixed_responses_stream_with_bounded_capture_and_exact_bytes() {
        let length = 5 * 1024 * 1024;
        let limit = 1024 * 1024;
        let mut input = std::io::repeat(0x5a).take(length as u64);
        let mut output = Vec::new();
        let head = Head {
            line: "HTTP/1.1 200 OK".into(),
            headers: vec![("Content-Length".into(), length.to_string())],
        };
        let (prefix, streamed, total) =
            response_body(&mut input, &mut output, &head, "GET", limit).unwrap();
        assert!(streamed);
        assert_eq!(total, length);
        assert_eq!(prefix.len(), limit + 1);
        let split = output.windows(4).position(|s| s == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(output.len() - split, length);
        assert!(output[split..].iter().all(|b| *b == 0x5a));
        let capture = capture_body(&prefix, &BTreeMap::new(), limit);
        assert!(capture.truncated);
        assert!(copy_prefix(&mut &b"short"[..], &mut std::io::sink(), 100, limit).is_err());
    }

    #[test]
    fn chunked_and_eof_streams_preserve_payload_with_bounded_capture() {
        let mut output = Vec::new();
        let (prefix, total) = stream_unbounded(
            &mut &b"5;test=yes\r\nhello\r\n6\r\n world\r\n0\r\nX-End: yes\r\n\r\n"[..],
            &mut output,
            true,
            4,
        )
        .unwrap();
        assert_eq!(output, b"hello world");
        assert_eq!(prefix, b"hello");
        assert_eq!(total, 11);
        let mut output = Vec::new();
        let (prefix, total) =
            stream_unbounded(&mut &b"hello world"[..], &mut output, false, 4).unwrap();
        assert_eq!(output, b"hello world");
        assert_eq!(prefix, b"hello");
        assert_eq!(total, 11);
        assert!(stream_unbounded(&mut &b"3\r\nab"[..], &mut std::io::sink(), true, 4).is_err());
        assert!(stream_unbounded(
            &mut &b"1\r\naXX0\r\n\r\n"[..],
            &mut std::io::sink(),
            true,
            4
        )
        .is_err());
    }

    #[test]
    fn informational_and_bodyless_responses_keep_http_semantics() {
        let mut reader=std::io::Cursor::new(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: </style>\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
        let final_head = read_final_head(&mut reader).unwrap();
        assert!(final_head.line.contains("200 OK"));
        let mut body = [0; 2];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(&body, b"ok");
        assert!(read_final_head(&mut std::io::Cursor::new(
            b"HTTP/1.1 101 Switching Protocols\r\n\r\n"
        ))
        .is_err());
        for status in [200, 204, 304] {
            let response = Response {
                status,
                reason: "fixture".into(),
                headers: vec![("Content-Length".into(), "123".into())],
                body: Vec::new(),
                streamed: false,
                total: 0,
                request_body: Vec::new(),
                request_total: 0,
                bodyless: true,
            };
            let mut wire = Vec::new();
            write_response(&mut wire, &response).unwrap();
            let text = String::from_utf8(wire).unwrap();
            assert!(text.ends_with("\r\n\r\n"));
            assert_eq!(text.contains("Content-Length: 123"), status != 204);
            assert!(!text.contains("Content-Length: 0"));
        }
    }

    fn settle() {
        // Session threads outlive their test by a few milliseconds and can keep
        // a reused loopback port busy for the next test.
        thread::sleep(Duration::from_millis(500));
    }

    #[test]
    fn export_snapshot_survives_eviction_and_capture_toggle_keeps_history() {
        let data = temporary();
        let proxy = Proxy::start(Config {
            data,
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: None,
            upstream_auth: None,
            decrypt: Vec::new(),
            capture: true,
            capture_entries: 1,
            capture_bytes: 1 << 20,
            max_body: 1024,
            extra_roots: Vec::new(),
        })
        .unwrap();
        let capture = proxy.capture();
        let make = |label: &str| {
            ExchangeStart {
                started: Instant::now(),
                start: "2026-11-17T00:00:00Z".into(),
                method: "GET".into(),
                url: format!("https://example.invalid/{label}"),
                original_url: String::new(),
                request_header: BTreeMap::new(),
                request: b"request".to_vec(),
                actions: Vec::new(),
                app: None,
            }
            .finish(200, &[], b"response".to_vec(), "")
        };
        capture.push(make("first"), 1024);
        let id = capture.summaries()[0].id;
        let snapshot = capture.snapshot(id).unwrap();
        let address = proxy.address();
        proxy.set_capture(false);
        assert!(!proxy.capturing.load(Ordering::Relaxed));
        assert!(capture.exchange(id).is_some());
        assert_eq!(proxy.address(), address);
        proxy.set_capture(true);
        assert!(proxy.capturing.load(Ordering::Relaxed));
        capture.push(make("second"), 1024);
        assert!(capture.exchange(id).is_none());
        assert!(snapshot.0.url.ends_with("first"));
        assert_eq!(base64::decode(&snapshot.1.data), b"request");
        assert_eq!(base64::decode(&snapshot.2.data), b"response");
    }

    fn live_fixture() -> ExchangeStart {
        ExchangeStart {
            started: Instant::now(),
            start: "2026-11-18T00:00:00Z".into(),
            method: "POST".into(),
            url: "http://example.invalid/live".into(),
            original_url: String::new(),
            request_header: BTreeMap::from([("Content-Type".into(), vec!["text/plain".into()])]),
            request: Vec::new(),
            actions: Vec::new(),
            app: None,
        }
    }

    #[test]
    fn live_capture_keeps_one_id_publishes_headers_and_settles_all_exit_paths() {
        let capture = Capture::new(8, 4096);
        let mut start = live_fixture();
        let live = capture.begin(&start, 1024);
        let id = capture.summaries()[0].id;
        assert!(capture.exchange(id).unwrap().pending);
        assert!(
            !super::super::exchange_rule::Menu::for_exchange(&capture.exchange(id).unwrap())
                .map_local
        );
        let first_byte = start.started + Duration::from_millis(17);
        live.response(
            200,
            &[("Content-Type".into(), "text/plain".into())],
            first_byte,
        );
        let pending = capture.exchange(id).unwrap();
        assert!(pending.pending);
        assert_eq!(pending.status, 200);
        assert_eq!(pending.ttfb, 17);
        start.request = b"request".to_vec();
        live.finish(start.finish(
            200,
            &[("Content-Type".into(), "text/plain".into())],
            b"response".to_vec(),
            "",
        ));
        let (done, request, response) = capture.snapshot(id).unwrap();
        assert!(!done.pending);
        assert_eq!(done.ttfb, 17);
        assert_eq!(capture.summaries().len(), 1);
        assert_eq!(base64::decode(&request.data), b"request");
        assert_eq!(base64::decode(&response.data), b"response");
        let start = live_fixture();
        let live = capture.begin(&start, 1024);
        let abandoned = capture.summaries().last().unwrap().id;
        drop(live);
        let done = capture.exchange(abandoned).unwrap();
        assert!(!done.pending);
        assert!(done.error.contains("交换中断"));
    }

    #[test]
    fn completing_evicted_live_requests_never_resurrects_records_or_exceeds_byte_quota() {
        let capture = Capture::new(1, 16);
        let first = live_fixture();
        let live = capture.begin(&first, 1024);
        let old = capture.summaries()[0].id;
        let second = live_fixture();
        let other = capture.begin(&second, 1024);
        let current = capture.summaries()[0].id;
        live.finish(first.finish(200, &[], b"old".to_vec(), ""));
        assert!(capture.exchange(old).is_none());
        assert_eq!(capture.summaries()[0].id, current);
        other.finish(second.finish(200, &[], vec![0; 128], ""));
        assert!(capture.summaries().is_empty());
        assert_eq!(capture.inner.lock().unwrap().bytes, 0);
    }

    /// MitmExchangeList.since: turning capture on opens a window, and a
    /// request let go moves it on to that request's start.
    #[test]
    fn capture_since_starts_with_capture_and_follows_eviction() {
        let capture = Capture::new(1, 1 << 20);
        assert_eq!(capture.since(), None);
        capture.restart();
        let opened = capture.since().unwrap();
        let mut first = live_fixture();
        first.start = "2999-01-01T00:00:00.000Z".into();
        capture.push(first.finish(200, &[], Vec::new(), ""), 1024);
        assert_eq!(capture.since().as_deref(), Some(opened.as_str()));
        capture.push(live_fixture().finish(200, &[], Vec::new(), ""), 1024);
        assert_eq!(capture.since().as_deref(), Some("2999-01-01T00:00:00.000Z"));
        // An earlier request let go later does not move it back.
        let mut early = live_fixture();
        early.start = "2000-01-01T00:00:00.000Z".into();
        capture.push(early.finish(200, &[], Vec::new(), ""), 1024);
        capture.push(live_fixture().finish(200, &[], Vec::new(), ""), 1024);
        assert_eq!(capture.since().as_deref(), Some("2999-01-01T00:00:00.000Z"));
    }

    /// The connection mihomo lists from a link's port to its target, opened
    /// within the dial window, is that link's; the nearest wins a reused port.
    #[test]
    fn a_link_matches_its_port_target_and_dial_window() {
        let at = |s: i64| chrono::DateTime::<chrono::Utc>::from_timestamp(1_800_000_000 + s, 0).unwrap();
        let link = |port: u16, host: &str, s: i64, exchange: i64| Link { port, host: host.into(), target_port: 443, at: at(s), exchange: Some(exchange) };
        let links = vec![link(50000, "a.example", 0, 1), link(50001, "a.example", 0, 2), link(50000, "a.example", 100, 3)];
        let find = |port: u16, host: &str, target: u16, s: i64| find_link(links.iter(), port, host, target, at(s)).and_then(|l| l.exchange);
        assert_eq!(find(50000, "a.example", 443, 0), Some(1));
        assert_eq!(find(50000, "A.Example", 443, 1), Some(1));
        assert_eq!(find(50001, "a.example", 443, 0), Some(2));
        assert_eq!(find(50000, "a.example", 443, 101), Some(3));
        assert_eq!(find(50000, "b.example", 443, 0), None);
        assert_eq!(find(50000, "a.example", 80, 0), None);
        assert_eq!(find(50002, "a.example", 443, 0), None);
        // Before the dial (beyond clock slack) or after its timeout: not it.
        assert_eq!(find(50000, "a.example", 443, -5), None);
        assert_eq!(find(50000, "a.example", 443, 50), None);
    }

    #[test]
    fn an_inflight_http_exchange_is_visible_and_finishes_after_capture_is_disabled() {
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = origin.local_addr().unwrap();
        let (began, waiting) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            for step in 0..2 {
                let (mut socket, _) = origin.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut input = BufReader::new(socket.try_clone().unwrap());
                assert!(read_head(&mut input).unwrap().is_some());
                if step == 0 {
                    began.send(()).unwrap();
                    held.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .unwrap();
                socket.flush().unwrap();
                let _ = input.read_to_end(&mut Vec::new());
            }
        });
        let proxy = Proxy::start(Config {
            data: temporary(),
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: None,
            upstream_auth: None,
            decrypt: Vec::new(),
            capture: true,
            capture_entries: 10,
            capture_bytes: 1 << 20,
            max_body: 1024,
            extra_roots: Vec::new(),
        })
        .unwrap();
        let proxy_address = proxy.address();
        let request = move || {
            let mut socket = TcpStream::connect(proxy_address).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(
                socket,
                "GET http://{address}/live HTTP/1.1\r\nHost: {address}\r\n\r\n"
            )
            .unwrap();
            read_all(&mut socket)
        };
        let client = thread::spawn(request);
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let capture = proxy.capture();
        let pending = capture.summaries();
        assert_eq!(pending.len(), 1);
        assert!(pending[0].pending);
        // MitmExchangeSummary.app: the loopback client is this test process.
        #[cfg(windows)]
        assert_eq!(
            pending[0].app.as_ref().map(|a| a.process.clone()),
            std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        );
        let id = pending[0].id;
        proxy.set_capture(false);
        release.send(()).unwrap();
        let answer = client.join().unwrap();
        let observed = capture.exchange(id).map(|row| {
            (
                row.pending,
                row.status,
                row.request_size,
                row.response_size,
                row.error,
            )
        });
        assert!(
            answer.ends_with("ok"),
            "client received {} bytes, prefix={:02x?}; capture={observed:?}",
            answer.len(),
            &answer.as_bytes()[..answer.len().min(32)]
        );
        let done = capture.exchange(id).unwrap();
        assert!(!done.pending);
        assert_eq!(done.status, 200);
        assert_eq!(done.response_size, 2);
        assert_eq!(base64::decode(&capture.body(id, true).unwrap().data), b"ok");
        assert!(request().ends_with("ok"));
        assert_eq!(
            capture.summaries().len(),
            1,
            "capture-off requests must not appear on completion"
        );
        server.join().unwrap();
        drop(proxy);
        settle();
    }

    #[test]
    fn uploads_keep_wire_framing_and_capture_only_a_prefix() {
        let size = 5 * 1024 * 1024;
        let mut reader = std::io::repeat(0x61).take(size as u64);
        let mut sent = Vec::new();
        let (prefix, total) =
            upload_body(&mut reader, &mut sent, RequestFraming::Fixed(size), 1024).unwrap();
        assert_eq!(sent.len(), size);
        assert!(sent.iter().all(|b| *b == 0x61));
        assert_eq!(total, size);
        assert_eq!(prefix.len(), 1025);
        let wire = b"3;ext=yes\r\nabc\r\n4\r\ndefg\r\n0\r\nX-End: yes\r\n\r\n";
        let mut sent = Vec::new();
        let (prefix, total) =
            upload_body(&mut &wire[..], &mut sent, RequestFraming::Chunked, 4).unwrap();
        assert_eq!(sent, wire);
        assert_eq!(prefix, b"abcde");
        assert_eq!(total, 7);
        assert!(upload_body(
            &mut &b"3\r\na"[..],
            &mut std::io::sink(),
            RequestFraming::Chunked,
            4
        )
        .is_err());
        for headers in [
            vec![
                ("Content-Length".into(), "5".into()),
                ("Transfer-Encoding".into(), "chunked".into()),
            ],
            vec![
                ("Content-Length".into(), "5".into()),
                ("Content-Length".into(), "5".into()),
            ],
            vec![("Content-Length".into(), "-1".into())],
        ] {
            assert!(request_framing(&Head {
                line: "POST / HTTP/1.1".into(),
                headers
            })
            .is_err());
        }
        let head = Head {
            line: "POST / HTTP/1.1".into(),
            headers: vec![("Expect".into(), "100-continue".into())],
        };
        let mut answer = Vec::new();
        let mut sent = Vec::new();
        let (prefix, total) = transfer_request(
            &mut &b"abc"[..],
            &mut sent,
            &mut answer,
            &head,
            RequestFraming::Fixed(3),
            1,
        )
        .unwrap();
        assert_eq!(answer, b"HTTP/1.1 100 Continue\r\n\r\n");
        assert_eq!(sent, b"abc");
        assert_eq!(prefix, b"ab");
        assert_eq!(total, 3);
    }

    /// A CONNECT proxy; its thread returns the Proxy-Authorization it got.
    fn connect_proxy() -> (SocketAddr, thread::JoinHandle<Option<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            let head = read_head(&mut reader).unwrap().unwrap();
            let authorization = head.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("proxy-authorization")).map(|(_, v)| v.clone());
            let target = head.line.split_whitespace().nth(1).unwrap().to_string();
            let (host, port) = split_target(&target).unwrap();
            let mut upstream = TcpStream::connect((host.as_str(), port)).unwrap();
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .unwrap();
            let mut client_read = client.try_clone().unwrap();
            let mut upstream_write = upstream.try_clone().unwrap();
            let _relay = thread::spawn(move || {
                let _ = std::io::copy(&mut client_read, &mut upstream_write);
                let _ = upstream_write.shutdown(std::net::Shutdown::Write);
            });
            let _ = std::io::copy(&mut upstream, &mut client);
            let _ = client.shutdown(std::net::Shutdown::Write);
            authorization
        });
        (address, handle)
    }

    #[test]
    fn an_unlisted_host_tunnels_through_the_upstream_proxy() {
        let data = temporary();
        let echo = TcpListener::bind("127.0.0.1:0").unwrap();
        let echo_port = echo.local_addr().unwrap().port();
        let echo_thread = thread::spawn(move || {
            let (mut stream, _) = echo.accept().unwrap();
            let mut request = [0u8; 4];
            stream.read_exact(&mut request).unwrap();
            stream.write_all(b"pong").unwrap();
        });
        let (upstream, proxy_thread) = connect_proxy();
        let proxy = Proxy::start(Config {
            data,
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: Some(upstream),
            // inboundConfigOf's authentication reaches the core's port.
            upstream_auth: Some("user:pa:ss".into()),
            decrypt: Vec::new(),
            capture: false,
            capture_entries: 10,
            capture_bytes: 1 << 20,
            max_body: 1 << 20,
            extra_roots: Vec::new(),
        })
        .unwrap();
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(format!("CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let response = read_head(&mut reader).unwrap().unwrap();
        assert!(response.line.contains("200"));
        client.write_all(b"ping").unwrap();
        let mut answer = [0u8; 4];
        reader.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"pong");
        echo_thread.join().unwrap();
        assert_eq!(proxy_thread.join().unwrap().as_deref(), Some("Basic dXNlcjpwYTpzcw=="));
        drop(reader);
        drop(client);
        drop(proxy);
        settle();
    }

    #[test]
    fn a_plain_http_request_is_forwarded_and_captured() {
        let (received, wait_received) = std::sync::mpsc::channel();
        let data = temporary();
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        let origin_thread = thread::spawn(move || {
            let (mut stream, _) = origin.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let request = read_head(&mut reader).unwrap().unwrap();
            #[cfg(test)]
            eprintln!("origin request: {:?}", request.line);
            assert!(request.line.starts_with("GET /hello"), "{}", request.line);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello")
                .unwrap();
            stream.flush().unwrap();
            wait_received.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let proxy = Proxy::start(Config {
            data,
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: None,
            upstream_auth: None,
            decrypt: Vec::new(),
            capture: true,
            capture_entries: 10,
            capture_bytes: 1 << 20,
            max_body: 1 << 20,
            extra_roots: Vec::new(),
        })
        .unwrap();
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(
                format!(
                    "GET http://127.0.0.1:{origin_port}/hello HTTP/1.1\r\nHost: 127.0.0.1:{origin_port}\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        let answer = read_all(&mut client);
        assert!(answer.contains("200 OK"), "{answer}");
        assert!(answer.ends_with("hello"), "{answer}");
        received.send(()).unwrap();
        origin_thread.join().unwrap();
        // An ID is now published at request start; await finalization too.
        let deadline = Instant::now() + Duration::from_secs(3);
        while !proxy.capture().summaries().iter().any(|r| !r.pending) {
            assert!(Instant::now() < deadline, "proxy did not publish the completed request");
            thread::sleep(Duration::from_millis(10));
        }
        let summaries = proxy.capture().summaries();
        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].url.ends_with("/hello"));
        drop(client);
        drop(proxy);
        settle();
    }

    #[test]
    fn a_large_upload_reaches_the_origin_and_records_the_full_size() {
        let size = 5 * 1024 * 1024;
        let (received, wait_received) = std::sync::mpsc::channel();
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = origin.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut socket, _) = origin.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut input = BufReader::new(socket.try_clone().unwrap());
            let head = read_head(&mut input).unwrap().unwrap();
            assert!(head.line.starts_with("POST /upload "));
            let body = read_body(&mut input, &head, size + 1, false).unwrap();
            assert_eq!(body.len(), size);
            assert!(body.iter().all(|b| *b == 0x61));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            socket.flush().unwrap();
            // Content-Length defines the response boundary. Keep the fixture
            // alive until its peer has received the bytes, rather than racing
            // a Windows socket close against delivery of the response.
            wait_received.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let proxy = Proxy::start(Config {
            data: temporary(),
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: None,
            upstream_auth: None,
            decrypt: Vec::new(),
            capture: true,
            capture_entries: 10,
            capture_bytes: 1 << 20,
            max_body: 1024,
            extra_roots: Vec::new(),
        })
        .unwrap();
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(client,"POST http://{address}/upload HTTP/1.1\r\nHost: {address}\r\nContent-Length: {size}\r\nExpect: 100-continue\r\n\r\n").unwrap();
        let mut response = BufReader::new(client.try_clone().unwrap());
        assert!(read_head(&mut response)
            .unwrap()
            .unwrap()
            .line
            .contains("100 Continue"));
        std::io::copy(&mut std::io::repeat(0x61).take(size as u64), &mut client).unwrap();
        let head = read_head(&mut response).unwrap().unwrap();
        assert!(head.line.contains("200 OK"));
        let mut answer = [0; 2];
        response.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"ok");
        received.send(()).unwrap();
        server.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !proxy.capture().summaries().iter().any(|r| !r.pending) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        let row = &proxy.capture().summaries()[0];
        assert_eq!(row.request_size, size as i64);
        let body = proxy.capture().body(row.id, false).unwrap();
        assert!(body.truncated);
        assert_eq!(base64::decode(&body.data).len(), 1024);
        drop(response);
        drop(client);
        drop(proxy);
        settle();
    }

    #[test]
    fn a_listed_host_is_decrypted_forwarded_and_captured() {
        let data = temporary();
        let authority = Authority::load_or_create(&data).unwrap();
        let issued = authority.issue("127.0.0.1").unwrap();
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        let origin_thread = thread::spawn(move || {
            let (stream, peer) = origin.accept().unwrap();
            let config = ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from(pem_der(&issued.cert_pem))],
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pem_der(&issued.key_pem))),
                )
                .unwrap();
            let mut tls =
                StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), stream);
            let mut reader = BufReader::new(&mut tls);
            let request = read_head(&mut reader).unwrap().unwrap();
            assert!(request.line.starts_with("GET /"));
            reader
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello")
                .unwrap();
            reader.get_mut().flush().unwrap();
            thread::sleep(Duration::from_millis(50));
            peer.port()
        });
        let info = authority.info();
        let proxy = Proxy::start(Config {
            data,
            listen: "127.0.0.1:0".parse().unwrap(),
            upstream: None,
            upstream_auth: None,
            decrypt: Vec::new(),
            capture: true,
            capture_entries: 10,
            capture_bytes: 1 << 20,
            max_body: 1 << 20,
            extra_roots: vec![CertificateDer::from(pem_der(&info.pem))],
        })
        .unwrap();
        // Module changes affect the next CONNECT without restarting the listener.
        let address = proxy.address();
        proxy.set_decrypt(vec!["127.0.0.1".into()]).unwrap();
        assert_eq!(proxy.address(), address);
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(format!("CONNECT 127.0.0.1:{origin_port} HTTP/1.1\r\nHost: 127.0.0.1:{origin_port}\r\n\r\n").as_bytes())
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let response = read_head(&mut reader).unwrap().unwrap();
        assert!(response.line.contains("200"));
        assert!(response.headers.iter().any(|(name,value)|name.eq_ignore_ascii_case("X-FlClash-RS-Test-Connect") && value=="native"), "CONNECT response was not identified as the native test proxy");
        drop(reader);
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(pem_der(&info.pem))).unwrap();
        let mut config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let mut tls = StreamOwned::new(
            ClientConnection::new(
                Arc::new(config),
                ServerName::IpAddress("127.0.0.1".parse::<IpAddr>().unwrap().into()),
            )
            .unwrap(),
            TraceSocket { stream: client, received: Vec::new() },
        );
        if let Err(error) = tls.write_all(
            format!(
                "GET /hello HTTP/1.1\r\nHost: 127.0.0.1:{origin_port}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ) {
            panic!("TLS fixture handshake/write failed: {error}; encrypted record prefix: {:02x?}", tls.sock.received);
        }
        tls.flush().unwrap();
        let answer = read_all(&mut tls);
        assert!(answer.contains("200 OK"), "{answer}");
        assert!(answer.ends_with("hello"), "{answer}");
        let source = origin_thread.join().unwrap();

        let summaries = proxy.capture().summaries();
        assert_eq!(summaries.len(), 1);
        // The upstream sees the request come from the port the link holds,
        // as mihomo lists it, and the link names the request.
        let link = proxy.link(source, "127.0.0.1", origin_port, chrono::Utc::now()).expect("decrypted connection recorded");
        assert_eq!(link.exchange, Some(summaries[0].id));
        assert!(proxy.link(source, "127.0.0.1", origin_port.wrapping_add(1), chrono::Utc::now()).is_none());
        assert!(proxy.capture().since().is_some(), "capture on from the start opens the window");
        assert_eq!(summaries[0].status, 200);
        assert_eq!(summaries[0].method, "GET");
        assert!(summaries[0].url.ends_with("/hello"));
        let id = summaries[0].id;
        let captured = proxy.capture().body(id, true).unwrap();
        assert_eq!(base64::decode(&captured.data), b"hello");
        let detail = describe(&proxy.capture(), id);
        assert!(detail.contains("GET https://127.0.0.1"));
        assert!(detail.contains("状态 200"));
        assert!(detail.contains("hello"));
        drop(tls);
        drop(proxy);
        settle();
    }
    /// 5766b05 skip-server-cert-verify: an origin the roots do not trust is
    /// reached only for a host a module lists.
    #[test]
    fn a_module_skip_verify_host_reaches_an_untrusted_origin() {
        for skip in [false, true] {
            let data = temporary();
            let authority = Authority::load_or_create(&data).unwrap();
            let issued = authority.issue("127.0.0.1").unwrap();
            let origin = TcpListener::bind("127.0.0.1:0").unwrap();
            let origin_port = origin.local_addr().unwrap().port();
            let origin_thread = thread::spawn(move || {
                let Ok((stream, _)) = origin.accept() else { return };
                let config = ServerConfig::builder()
                    .with_no_client_auth()
                    .with_single_cert(
                        vec![CertificateDer::from(pem_der(&issued.cert_pem))],
                        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pem_der(&issued.key_pem))),
                    )
                    .unwrap();
                let mut tls = StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), stream);
                let mut reader = BufReader::new(&mut tls);
                if read_head(&mut reader).ok().flatten().is_some() {
                    let _ = reader.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
                    let _ = reader.get_mut().flush();
                    thread::sleep(Duration::from_millis(50));
                }
            });
            let info = authority.info();
            // No extra roots: the origin's certificate is not trusted.
            let proxy = Proxy::start(Config {
                data,
                listen: "127.0.0.1:0".parse().unwrap(),
                upstream: None,
                upstream_auth: None,
                decrypt: vec!["127.0.0.1".into()],
                capture: false,
                capture_entries: 10,
                capture_bytes: 1 << 20,
                max_body: 1 << 20,
                extra_roots: Vec::new(),
            })
            .unwrap();
            if skip {
                proxy.set_module(ModuleSettings { skip_verify: vec!["127.0.0.1".into()], ..Default::default() }).unwrap();
            }
            let mut client = TcpStream::connect(proxy.address()).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            client
                .write_all(format!("CONNECT 127.0.0.1:{origin_port} HTTP/1.1\r\nHost: 127.0.0.1:{origin_port}\r\n\r\n").as_bytes())
                .unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            assert!(read_head(&mut reader).unwrap().unwrap().line.contains("200"));
            drop(reader);
            let mut roots = RootCertStore::empty();
            roots.add(CertificateDer::from(pem_der(&info.pem))).unwrap();
            let config = ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
            let mut tls = StreamOwned::new(
                ClientConnection::new(Arc::new(config), ServerName::IpAddress("127.0.0.1".parse::<IpAddr>().unwrap().into())).unwrap(),
                client,
            );
            let _ = tls.write_all(format!("GET /hello HTTP/1.1\r\nHost: 127.0.0.1:{origin_port}\r\nConnection: close\r\n\r\n").as_bytes());
            let _ = tls.flush();
            let mut answer = Vec::new();
            let _ = std::io::Read::read_to_end(&mut tls, &mut answer);
            let answer = String::from_utf8_lossy(&answer);
            assert_eq!(answer.contains("200 OK") && answer.ends_with("hello"), skip, "{answer}");
            drop(tls);
            drop(proxy);
            let _ = origin_thread.join();
            settle();
        }
    }
    /// Mitm.decryptTls: with the CA untrusted here and decryptUntrusted
    /// off, a listed host's TLS passes through and nothing is recorded.
    #[test]
    fn an_untrusted_ca_passes_tls_through_unless_decrypting_regardless() {
        for pass in [false, true] {
            let data = temporary();
            let authority = Authority::load_or_create(&data).unwrap();
            let issued = authority.issue("127.0.0.1").unwrap();
            let origin = TcpListener::bind("127.0.0.1:0").unwrap();
            let origin_port = origin.local_addr().unwrap().port();
            let origin_thread = thread::spawn(move || {
                let Ok((stream, _)) = origin.accept() else { return };
                let config = ServerConfig::builder()
                    .with_no_client_auth()
                    .with_single_cert(
                        vec![CertificateDer::from(pem_der(&issued.cert_pem))],
                        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pem_der(&issued.key_pem))),
                    )
                    .unwrap();
                let mut tls = StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), stream);
                let mut reader = BufReader::new(&mut tls);
                if read_head(&mut reader).ok().flatten().is_some() {
                    let _ = reader.get_mut().write_all(b"HTTP/1.1 200 OK
Content-Length: 5

hello");
                    let _ = reader.get_mut().flush();
                    thread::sleep(Duration::from_millis(50));
                }
            });
            let info = authority.info();
            let proxy = Proxy::start(Config {
                data,
                listen: "127.0.0.1:0".parse().unwrap(),
                upstream: None,
                upstream_auth: None,
                decrypt: vec!["127.0.0.1".into()],
                capture: true,
                capture_entries: 10,
                capture_bytes: 1 << 20,
                max_body: 1 << 20,
                extra_roots: Vec::new(),
            })
            .unwrap();
            proxy
                .set_module(ModuleSettings { skip_verify: vec!["*".into()], pass_tls: pass, ..Default::default() })
                .unwrap();
            let mut client = TcpStream::connect(proxy.address()).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            client
                .write_all(format!("CONNECT 127.0.0.1:{origin_port} HTTP/1.1
Host: 127.0.0.1:{origin_port}

").as_bytes())
                .unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            assert!(read_head(&mut reader).unwrap().unwrap().line.contains("200"));
            drop(reader);
            let mut roots = RootCertStore::empty();
            roots.add(CertificateDer::from(pem_der(&info.pem))).unwrap();
            let config = ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
            let mut tls = StreamOwned::new(
                ClientConnection::new(Arc::new(config), ServerName::IpAddress("127.0.0.1".parse::<IpAddr>().unwrap().into())).unwrap(),
                client,
            );
            let _ = tls.write_all(format!("GET /hello HTTP/1.1
Host: 127.0.0.1:{origin_port}
Connection: close

").as_bytes());
            let _ = tls.flush();
            let mut answer = Vec::new();
            let _ = std::io::Read::read_to_end(&mut tls, &mut answer);
            let answer = String::from_utf8_lossy(&answer);
            assert!(answer.contains("200 OK") && answer.ends_with("hello"), "{answer}");
            drop(tls);
            let recorded = (0..50).any(|_| {
                let seen = !proxy.capture().summaries().is_empty();
                if !seen {
                    thread::sleep(Duration::from_millis(20));
                }
                seen
            });
            assert_eq!(recorded, !pass);
            drop(proxy);
            let _ = origin_thread.join();
            settle();
        }
    }
}

#[cfg(test)]
mod client_source_tests {
    #[test]
    fn client_source_includes_and_excludes_like_surge() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(super::client_allowed(&[], ip("127.0.0.1")));
        assert!(super::client_allowed(&list(&["192.168.1.0/24"]), ip("192.168.1.9")));
        assert!(!super::client_allowed(&list(&["192.168.1.0/24"]), ip("127.0.0.1")));
        assert!(!super::client_allowed(&list(&["-127.0.0.1"]), ip("127.0.0.1")));
        assert!(super::client_allowed(&list(&["-127.0.0.1"]), ip("10.0.0.1")));
        assert!(super::client_allowed(&list(&["192.168.1.0/24, ::1"]), ip("::1")));
        assert!(!super::client_allowed(&list(&["fd00::/8"]), ip("10.0.0.1")));
    }
}
