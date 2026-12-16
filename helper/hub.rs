//! services/helper/src/service/hub.rs: the routes and the one managed core.
//! Upstream serves them with warp; this is a small HTTP/1.1 reader on std
//! with the same limits, status codes and bodies.
use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Error, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

pub const SERVICE_NAME: &str = "FlClashRSHelperService";
pub const CORE_NAME: &str = "FlClashCore.exe";
/// A Concord core's Tailscale library, loaded from beside it (v0.9.6 CORE_LIBRARY).
pub const CORE_LIBRARY: &str = "concord_tsnet.dll";
/// event_core.rs names its pipe this way; the session is the 32-hex suffix.
const CORE_PIPE_PREFIX: &str = r"\\.\pipe\FlClashRS-";
const PROTOCOL_VERSION_HEADER: &str = "x-flclash-helper-protocol";
// 9: the session ID also goes to the Core on its standard input, the IPC
// token a Concord core reads (upstream v0.9.6 core.rs hand_over_session).
const PROTOCOL_VERSION: &str = "9";
const LOG_CAPACITY: usize = 100;
const MAX_REQUEST_BODY_BYTES: usize = 4096;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const CORE_EXIT_TIMEOUT: Duration = Duration::from_millis(1500);
const CORE_EXIT_POLL_INTERVAL: Duration = Duration::from_millis(20);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Hub {
    core_sha256: String,
    logs: Mutex<VecDeque<String>>,
    managed: Mutex<Option<ManagedCore>>,
}

struct ManagedCore {
    session_id: String,
    child: Child,
    _job: CoreJob,
}

impl ManagedCore {
    fn adopt(session_id: String, child: Child) -> Result<Self, Error> {
        let job = CoreJob::bind(&child)?;
        Ok(Self { session_id, child, _job: job })
    }

    fn terminate(&mut self) -> Result<(), Error> {
        let _ = self.child.kill();
        let deadline = Instant::now() + CORE_EXIT_TIMEOUT;
        loop {
            if self.child.try_wait()?.is_some() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(Error::other("Core did not exit after termination"));
            }
            thread::sleep(CORE_EXIT_POLL_INTERVAL);
        }
    }
}

/// Windows has no cgroup to take the Core down with a crashed Helper, so the
/// Core lives in a job that the kernel kills when the Helper's handle closes.
struct CoreJob(HANDLE);

// SAFETY: a job handle is a kernel object usable from any thread.
unsafe impl Send for CoreJob {}

impl CoreJob {
    fn bind(child: &Child) -> Result<Self, Error> {
        // SAFETY: plain kernel32 calls on handles this process owns.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(Error::last_os_error());
            }
            let job = Self(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == 0
            {
                return Err(Error::last_os_error());
            }
            if AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 {
                return Err(Error::last_os_error());
            }
            Ok(job)
        }
    }
}

impl Drop for CoreJob {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateJobObjectW and is closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn core_path() -> Result<PathBuf, Error> {
    let helper = std::env::current_exe()?;
    let directory = helper
        .parent()
        .ok_or_else(|| Error::other("helper executable has no parent directory"))?;
    Ok(directory.join(CORE_NAME))
}

fn open_core(path: &Path) -> Result<File, Error> {
    OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)
}

pub fn sha256_file(file: &mut File) -> Result<String, Error> {
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        context.update(&buffer[..read]);
    }
    Ok(context.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// The handle stays open while the core is spawned, so nobody can swap the
/// file between the check and the launch.
fn open_verified_core(path: &Path, expected: &str) -> Result<File, Error> {
    if expected.is_empty() {
        return Err(Error::other("expected Core SHA256 is empty"));
    }
    let mut file = open_core(path)?;
    if sha256_file(&mut file)? != expected {
        return Err(Error::other("Core executable SHA256 mismatch"));
    }
    Ok(file)
}

fn is_allowed_core_address(address: &str) -> bool {
    address.strip_prefix(CORE_PIPE_PREFIX).is_some_and(is_valid_session_id)
}

pub fn is_valid_session_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub headers: Vec<(&'static str, String)>,
}

impl Response {
    fn json<T: Serialize>(value: &T, status: u16) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: serde_json::to_vec(value).unwrap_or_default(),
            headers: vec![],
        }
    }
    fn text(value: impl Into<String>, status: u16) -> Self {
        Self { status, content_type: "text/plain; charset=utf-8", body: value.into().into_bytes(), headers: vec![] }
    }
    fn error(code: &'static str, message: impl Into<String>, status: u16) -> Self {
        Self::json(&ErrorResponse { code, message: message.into(), details: None }, status)
    }
    fn with(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.into()));
        self
    }
    fn protocol(self) -> Self {
        self.with(PROTOCOL_VERSION_HEADER, PROTOCOL_VERSION)
    }
    pub fn closes(&self) -> bool {
        self.headers.iter().any(|(k, v)| *k == "connection" && v == "close")
    }
}

#[derive(Serialize)]
struct ErrorResponse {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<ErrorDetails>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorDetails {
    os_error: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartResponse {
    session_id: String,
    pid: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StopResponse {
    session_id: String,
    stopped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

/// Reads one request; an error is the response to send before closing.
pub fn read_request(stream: &mut impl BufRead) -> Result<Option<Request>, Response> {
    let mut head = Vec::new();
    loop {
        let before = head.len();
        let read = stream
            .take((MAX_HEADER_BYTES + 1 - head.len().min(MAX_HEADER_BYTES)) as u64)
            .read_until(b'\n', &mut head)
            .map_err(|_| Response::error("invalidRequest", "unreadable request", 400).with("connection", "close"))?;
        if read == 0 {
            return if head.is_empty() { Ok(None) } else { Err(bad_request("truncated request")) };
        }
        if head.len() > MAX_HEADER_BYTES {
            return Err(Response::error("invalidRequest", "request header too large", 431).with("connection", "close"));
        }
        if head[before..] == *b"\r\n" || head[before..] == *b"\n" {
            break;
        }
    }
    let head = String::from_utf8(head).map_err(|_| bad_request("request header is not UTF-8"))?;
    let mut lines = head.lines();
    let mut start = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(_version)) = (start.next(), start.next(), start.next()) else {
        return Err(bad_request("malformed request line"));
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            return Err(Response::error("invalidRequest", "invalid request header", 400).with("connection", "close"));
        };
        headers.push((name.trim().to_string(), value.trim().to_string()));
    }
    let mut request = Request { method: method.into(), path: path.into(), query: query.into(), headers, body: vec![] };
    if request.header("transfer-encoding").is_some() {
        return Err(Response::error("invalidRequest", "request body length is required", 411).with("connection", "close"));
    }
    if let Some(length) = request.header("content-length") {
        let length: usize = length
            .parse()
            .map_err(|_| Response::error("invalidRequest", "invalid request header", 400).with("connection", "close"))?;
        if length > MAX_REQUEST_BODY_BYTES {
            return Err(Response::error("invalidRequest", "request body exceeds 4096 bytes", 413).with("connection", "close"));
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).map_err(|_| bad_request("truncated request body"))?;
        request.body = body;
    }
    Ok(Some(request))
}

fn bad_request(message: &str) -> Response {
    Response::error("invalidRequest", message, 400).with("connection", "close")
}

pub fn write_response(stream: &mut impl Write, response: &Response) -> io::Result<()> {
    let reason = match response.status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Internal Server Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\ncontent-type: {}\r\ncontent-length: {}\r\ncache-control: no-store\r\n",
        response.status,
        response.content_type,
        response.body.len()
    );
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

impl Hub {
    pub fn new(core_sha256: String) -> Self {
        Self { core_sha256, logs: Mutex::new(VecDeque::with_capacity(LOG_CAPACITY)), managed: Mutex::new(None) }
    }

    pub fn log(&self, message: String) {
        let mut logs = lock(&self.logs);
        while logs.len() >= LOG_CAPACITY {
            logs.pop_front();
        }
        logs.push_back(message);
    }

    /// Browser pages may reach loopback ports; any Origin, or a Host that is
    /// not this machine (DNS rebinding), is refused before routing.
    fn native_client(request: &Request) -> bool {
        let local_host = request.header("host").is_none_or(|host| {
            let name = host.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()).map_or(host, |(h, _)| h);
            ["127.0.0.1", "localhost", SERVICE_NAME].iter().any(|allowed| name.eq_ignore_ascii_case(allowed))
        });
        request.header("origin").is_none() && local_host
    }

    /// The hub lives for the whole service, so a core's stderr reader may hold it.
    pub fn handle(&'static self, request: &Request) -> Response {
        if !Self::native_client(request) {
            return Response::error("invalidRequest", "browser origins and non-local hosts are not allowed", 403)
                .with("connection", "close");
        }
        let expected = match request.path.as_str() {
            "/ping" | "/logs" => "GET",
            "/start" | "/stop" => "POST",
            _ => return Response::error("notFound", "Helper endpoint not found", 404),
        };
        if request.method != expected {
            return Response::error("invalidRequest", "Helper endpoint does not accept this method", 405);
        }
        match request.path.as_str() {
            "/ping" => self.ping(&request.query),
            "/logs" => Response::text(lock(&self.logs).iter().cloned().collect::<Vec<_>>().join("\n"), 200),
            path => {
                if request.header("content-length").is_none() {
                    return Response::error("invalidRequest", "request body length is required", 411);
                }
                let fields: &[&str] = if path == "/start" { &["address", "sessionId"] } else { &["sessionId"] };
                let Some(body) = json_fields(&request.body, fields) else {
                    return Response::error("invalidRequest", "invalid JSON request body", 400);
                };
                if path == "/start" {
                    self.start(&body[0], &body[1])
                } else {
                    self.stop(&body[0])
                }
            }
        }
    }

    fn ping(&self, query: &str) -> Response {
        let mut digest = None;
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            match pair.split_once('=') {
                Some(("coreSha256", value)) if digest.is_none() => digest = Some(value),
                _ => return Response::error("invalidRequest", "invalid ping query", 400).protocol(),
            }
        }
        let Some(digest) = digest else {
            return Response::error("invalidRequest", "invalid ping query", 400).protocol();
        };
        if digest != self.core_sha256 {
            self.log("Helper ping rejected a Core SHA256 mismatch".into());
            return Response::error("coreSha256Mismatch", "Core SHA256 mismatch", 409).protocol();
        }
        let probe = core_path().and_then(|core| open_core(&core)).and_then(|_| std::env::current_exe());
        match probe {
            Ok(path) => Response::text(path.to_string_lossy(), 200).protocol(),
            Err(error) => {
                self.log(format!("Helper ping failed: {error}"));
                Response::text(error.to_string(), 409).protocol()
            }
        }
    }

    fn start(&'static self, address: &str, session_id: &str) -> Response {
        if !is_allowed_core_address(address) {
            return Response::error("invalidRequest", "invalid Core address", 400);
        }
        if !is_valid_session_id(session_id) {
            return Response::error("invalidRequest", "invalid Core session ID", 400);
        }
        // Releases the managed Core before anything else, so a request reaching
        // this point must already be accepted.
        let mut managed = lock(&self.managed);
        if let Err(error) = release(&mut managed) {
            self.log(format!("Helper could not release the managed Core: {error}"));
            return Response::error("coreStopFailed", error.to_string(), 500);
        }
        let core = match core_path().and_then(|path| open_verified_core(&path, &self.core_sha256).map(|f| (path, f))) {
            Ok(core) => core,
            Err(error) => return Response::error("coreVerificationFailed", error.to_string(), 409),
        };
        let (path, _handle) = core;
        let spawned = Command::new(&path)
            .current_dir(path.parent().unwrap_or(Path::new(".")))
            .arg(address)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                self.log(error.to_string());
                return Response::json(
                    &ErrorResponse {
                        code: "processLaunchFailed",
                        message: error.to_string(),
                        details: error.raw_os_error().map(|os_error| ErrorDetails { os_error }),
                    },
                    500,
                );
            }
        };
        let pid = child.id();
        if let Some(stderr) = child.stderr.take() {
            let hub = self;
            let session = session_id.to_string();
            thread::spawn(move || {
                for line in io::BufReader::new(stderr).lines().map_while(Result::ok) {
                    hub.log(line);
                }
                hub.reap(&session);
            });
        }
        // hand_over_session: one line, then the pipe closes, so the token is
        // never in the argument list; a core that does not read it ignores it.
        let token = child.stdin.take().map(|mut stdin| writeln!(stdin, "{session_id}"));
        *managed = match ManagedCore::adopt(session_id.to_string(), child) {
            Ok(core) => Some(core),
            Err(error) => {
                self.log(format!("Helper could not confine the Core: {error}"));
                return Response::error("internalError", format!("Core confinement failed: {error}"), 500);
            }
        };
        if let Some(Err(error)) = token {
            self.log(format!("Helper could not hand the session to the Core: {error}"));
        }
        Response::json(&StartResponse { session_id: session_id.into(), pid }, 200)
    }

    fn stop(&self, session_id: &str) -> Response {
        if !is_valid_session_id(session_id) {
            return Response::error("invalidRequest", "invalid Core session ID", 400);
        }
        let mut managed = lock(&self.managed);
        match managed.as_ref().map(|core| core.session_id.as_str()) {
            None => Response::json(
                &StopResponse { session_id: session_id.into(), stopped: false, reason: Some("notRunning") },
                200,
            ),
            Some(current) if current != session_id => Response::json(
                &StopResponse { session_id: session_id.into(), stopped: false, reason: Some("sessionMismatch") },
                409,
            ),
            Some(_) => match release(&mut managed) {
                Ok(()) => Response::json(&StopResponse { session_id: session_id.into(), stopped: true, reason: None }, 200),
                Err(error) => {
                    self.log(format!("Helper could not stop the managed Core: {error}"));
                    Response::error("coreStopFailed", error.to_string(), 500)
                }
            },
        }
    }

    /// A Core whose app went away exits on its own; nothing else would wait on it.
    fn reap(&self, session_id: &str) {
        let deadline = Instant::now() + CORE_EXIT_TIMEOUT;
        loop {
            {
                let mut managed = lock(&self.managed);
                let Some(core) = managed.as_mut().filter(|core| core.session_id == session_id) else {
                    return;
                };
                match core.child.try_wait() {
                    Ok(Some(status)) => {
                        drop(managed.take());
                        drop(managed);
                        self.log(format!("Core exited on its own: {status}"));
                        return;
                    }
                    Ok(None) => {}
                    Err(_) => return,
                }
            }
            if Instant::now() >= deadline {
                return;
            }
            thread::sleep(CORE_EXIT_POLL_INTERVAL);
        }
    }

    pub fn shutdown(&self) {
        if let Err(error) = release(&mut lock(&self.managed)) {
            self.log(format!("Helper could not stop the managed Core on shutdown: {error}"));
        }
    }
}

fn release(managed: &mut Option<ManagedCore>) -> Result<(), Error> {
    if let Some(core) = managed.as_mut() {
        core.terminate()?;
    }
    *managed = None;
    Ok(())
}

/// The body must be an object with exactly these string fields.
fn json_fields(body: &[u8], fields: &[&str]) -> Option<Vec<String>> {
    let Value::Object(map) = serde_json::from_slice(body).ok()? else {
        return None;
    };
    if map.len() != fields.len() {
        return None;
    }
    fields.iter().map(|field| map.get(*field)?.as_str().map(str::to_owned)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "0123456789abcdef0123456789abcdef";
    const ADDRESS: &str = r"\\.\pipe\FlClashRS-0123456789abcdef0123456789abcdef";

    fn hub() -> &'static Hub {
        Box::leak(Box::new(Hub::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".into())))
    }

    fn send(hub: &'static Hub, raw: &str) -> Response {
        let mut reader = io::BufReader::new(raw.as_bytes());
        match read_request(&mut reader) {
            Ok(Some(request)) => hub.handle(&request),
            Ok(None) => panic!("no request"),
            Err(response) => response,
        }
    }

    fn post(path: &str, body: &str) -> String {
        format!("POST {path} HTTP/1.1\r\nhost: 127.0.0.1:1\r\ncontent-length: {}\r\n\r\n{body}", body.len())
    }

    fn body(response: &Response) -> Value {
        serde_json::from_slice(&response.body).unwrap()
    }

    fn running() -> Child {
        Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
    }

    #[test]
    fn only_accepts_the_private_core_pipe_namespace() {
        assert!(is_allowed_core_address(ADDRESS));
        assert!(!is_allowed_core_address(r"\\.\pipe\FlClashRS-"));
        assert!(!is_allowed_core_address(r"\\.\pipe\FlClashCore_0123456789abcdef0123456789abcdef"));
        assert!(!is_allowed_core_address(r"\\.\pipe\FlClashRS-0123456789abcdef"));
        assert!(!is_allowed_core_address(r"\\.\pipe\FlClashRS-0123456789abcdef0123456789abcdeg"));
        assert!(!is_allowed_core_address(r"\\.\pipe\FlClashRS-ABCDEF0123456789abcdef0123456789"));
    }

    #[test]
    fn unknown_paths_and_wrong_methods_are_refused() {
        let hub = hub();
        assert_eq!(send(hub, "GET /nope HTTP/1.1\r\n\r\n").status, 404);
        assert_eq!(send(hub, &post("/ping", "{}")).status, 405);
        assert_eq!(send(hub, "GET /stop HTTP/1.1\r\n\r\n").status, 405);
    }

    #[test]
    fn browser_origins_and_rebound_hosts_cannot_reach_any_endpoint() {
        let hub = hub();
        for (method, path) in [("GET", "/ping"), ("GET", "/logs"), ("POST", "/start"), ("POST", "/stop")] {
            for header in ["origin: https://attacker.test", "origin: null", "host: attacker.test:47890"] {
                let response = send(hub, &format!("{method} {path} HTTP/1.1\r\n{header}\r\ncontent-length: 0\r\n\r\n"));
                assert_eq!(response.status, 403, "{method} {path} {header}");
                assert!(response.closes());
            }
        }
        for host in ["127.0.0.1:47890", "localhost:47890", SERVICE_NAME] {
            assert_eq!(send(hub, &format!("GET /logs HTTP/1.1\r\nhost: {host}\r\n\r\n")).status, 200);
        }
    }

    #[test]
    fn ping_needs_the_matching_core_digest() {
        let hub = hub();
        let missing = send(hub, "GET /ping HTTP/1.1\r\n\r\n");
        assert_eq!(missing.status, 400);
        assert!(missing.headers.contains(&(PROTOCOL_VERSION_HEADER, PROTOCOL_VERSION.into())));
        let extra = send(hub, &format!("GET /ping?coreSha256={}&x=1 HTTP/1.1\r\n\r\n", hub.core_sha256));
        assert_eq!(extra.status, 400);
        let wrong = send(hub, &format!("GET /ping?coreSha256={} HTTP/1.1\r\n\r\n", "0".repeat(64)));
        assert_eq!(wrong.status, 409);
        assert_eq!(body(&wrong)["code"], "coreSha256Mismatch");
        // No core beside the test binary: the helper answers, but cannot launch.
        let right = send(hub, &format!("GET /ping?coreSha256={} HTTP/1.1\r\n\r\n", hub.core_sha256));
        assert!(right.status == 200 || right.status == 409);
        assert!(right.headers.contains(&(PROTOCOL_VERSION_HEADER, PROTOCOL_VERSION.into())));
    }

    #[test]
    fn start_rejects_extra_fields_invalid_sessions_and_unverified_cores() {
        let hub = hub();
        let attacker = format!(r#"{{"address":{},"sessionId":"{SESSION}","path":"attacker.exe"}}"#, serde_json::to_string(ADDRESS).unwrap());
        assert_eq!(body(&send(hub, &post("/start", &attacker)))["code"], "invalidRequest");
        let upper = format!(r#"{{"address":{},"sessionId":"{}"}}"#, serde_json::to_string(ADDRESS).unwrap(), SESSION.to_uppercase());
        assert_eq!(send(hub, &post("/start", &upper)).status, 400);
        // A managed core is released before the unverified one is refused.
        *lock(&hub.managed) = Some(ManagedCore::adopt("fedcba9876543210fedcba9876543210".into(), running()).unwrap());
        let start = format!(r#"{{"address":{},"sessionId":"{SESSION}"}}"#, serde_json::to_string(ADDRESS).unwrap());
        let response = send(hub, &post("/start", &start));
        assert_eq!(response.status, 409);
        assert_eq!(body(&response)["code"], "coreVerificationFailed");
        assert!(lock(&hub.managed).is_none());
    }

    #[test]
    fn stop_never_touches_another_session() {
        let hub = hub();
        let stop = |session: &str| send(hub, &post("/stop", &format!(r#"{{"sessionId":"{session}"}}"#)));
        let idle = stop(SESSION);
        assert_eq!(idle.status, 200);
        assert_eq!(body(&idle)["reason"], "notRunning");
        *lock(&hub.managed) = Some(ManagedCore::adopt("fedcba9876543210fedcba9876543210".into(), running()).unwrap());
        let other = stop(SESSION);
        assert_eq!(other.status, 409);
        assert_eq!(body(&other)["reason"], "sessionMismatch");
        assert!(lock(&hub.managed).as_mut().unwrap().child.try_wait().unwrap().is_none());
        let own = stop("fedcba9876543210fedcba9876543210");
        assert_eq!(body(&own)["stopped"], true);
        assert!(body(&own).get("reason").is_none());
        assert!(lock(&hub.managed).is_none());
    }

    #[test]
    fn state_changes_are_size_limited_and_need_a_length() {
        let hub = hub();
        let oversized = " ".repeat(MAX_REQUEST_BODY_BYTES + 1);
        for path in ["/start", "/stop"] {
            let response = send(hub, &post(path, &oversized));
            assert_eq!(response.status, 413);
            assert!(response.closes());
            assert_eq!(send(hub, &format!("POST {path} HTTP/1.1\r\n\r\n")).status, 411);
        }
        assert_eq!(send(hub, &post("/stop", "")).status, 400);
    }

    #[test]
    fn closing_the_job_takes_the_core_down_with_the_helper() {
        let ManagedCore { mut child, _job, .. } = ManagedCore::adopt(SESSION.into(), running()).unwrap();
        drop(_job);
        let deadline = Instant::now() + CORE_EXIT_TIMEOUT;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "Core outlived its job");
            thread::sleep(CORE_EXIT_POLL_INTERVAL);
        }
    }

    #[test]
    fn a_core_that_exits_on_its_own_is_reaped_and_a_newer_one_kept() {
        let hub = hub();
        let quick = Command::new("cmd").args(["/c", "exit"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        *lock(&hub.managed) = Some(ManagedCore::adopt(SESSION.into(), quick).unwrap());
        hub.reap("fedcba9876543210fedcba9876543210");
        assert!(lock(&hub.managed).is_some());
        hub.reap(SESSION);
        assert!(lock(&hub.managed).is_none());
    }

    #[test]
    fn verifies_the_core_digest() {
        let path = std::env::temp_dir().join(format!("flclash-rs-helper-digest-{}", std::process::id()));
        std::fs::write(&path, b"test").unwrap();
        assert!(open_verified_core(&path, "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08").is_ok());
        assert_eq!(open_verified_core(&path, "invalid").unwrap_err().to_string(), "Core executable SHA256 mismatch");
        std::fs::remove_file(path).unwrap();
    }
}
