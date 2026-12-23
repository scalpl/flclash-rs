//! lib/core/desktop/helper_client.dart, launcher.dart and process_probe.dart,
//! with system.dart's Windows registerService: the client of the helper
//! service (helper/) that starts the event core with system rights for TUN.
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const HELPER_NAME: &str = "FlClashRSHelper.exe";
/// helper/service.rs PORT_KEY, under the FlClashRSHelperService registration.
const PORT_KEY: &str = r"SYSTEM\CurrentControlSet\Services\FlClashRSHelperService\Runtime";
const PROTOCOL_VERSION_HEADER: &str = "x-flclash-helper-protocol";
const PROTOCOL_VERSION: &str = "9";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
const PING_TIMEOUT: Duration = Duration::from_secs(2);
/// /start hashes the whole core before spawning it, and Smart App Control adds
/// a reputation lookup inside CreateProcess.
pub const START_TIMEOUT: Duration = Duration::from_secs(15);
/// Covers the helper's forced kill, so a core slow to tear down its TUN
/// reports as stopped rather than as a transport error.
const STOP_TIMEOUT: Duration = Duration::from_secs(6);
const READY_WAIT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    NotReady(String),
}

/// A refusal the helper reported, or `transportError` when it was not reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperError {
    pub code: String,
    pub message: String,
    pub os_error: Option<i64>,
}

impl HelperError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), os_error: None }
    }
    /// launcher.dart _preSpawnHelperErrors: refused before a core was
    /// spawned, so a direct launch is safe to retry.
    pub fn before_spawn(&self) -> bool {
        matches!(self.code.as_str(), "coreVerificationFailed" | "processLaunchFailed")
    }
}

impl std::fmt::Display for HelperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "虚拟网卡助手：{}（{}）", self.message, self.code)
    }
}

impl std::error::Error for HelperError {}

/// The helper beside this client: `core/` in the package, beside the exe in
/// a cargo target directory.
pub fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let parent = exe.parent()?;
    [parent.join("core").join(HELPER_NAME), parent.join(HELPER_NAME)].into_iter().find(|p| p.is_file())
}

/// Where the install puts it (helper/service.rs install_directory).
pub fn installed_path() -> Result<PathBuf> {
    Ok(crate::platform::program_files()?.join(r"FlClash-RS\Helper").join(HELPER_NAME))
}

/// core_manifest.dart readCoreSha256: read once per core file.
pub fn core_sha256(core: &Path) -> Result<String> {
    static CACHE: Mutex<Option<(PathBuf, u64, String)>> = Mutex::new(None);
    let length = std::fs::metadata(core)?.len();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((path, size, digest)) = cache.as_ref() {
        if path == core && *size == length {
            return Ok(digest.clone());
        }
    }
    let mut file = std::fs::File::open(core)?;
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        context.update(&buffer[..read]);
    }
    let digest: String = context.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    *cache = Some((core.to_owned(), length, digest.clone()));
    Ok(digest)
}

// Tests never reach a helper service installed on the machine: it manages
// one core at a time, so parallel tests would replace each other's cores.
// Only the thread that started its own helper sees it.
#[cfg(test)]
thread_local! {
    static TEST_PORT: std::cell::Cell<Option<u16>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn port() -> Option<u16> {
    TEST_PORT.get()
}

#[cfg(not(test))]
fn port() -> Option<u16> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(PORT_KEY).ok()?;
    let value: u32 = key.get_value("Port").ok()?;
    u16::try_from(value).ok().filter(|p| *p != 0)
}

struct Reply {
    status: u16,
    protocol: Option<String>,
    body: String,
}

/// The helper protocol never leaves the machine and never goes through a proxy.
fn request(method: &str, target: &str, body: Option<&Value>, timeout: Duration) -> Result<Reply, HelperError> {
    let port = port().ok_or_else(|| HelperError::new("transportError", "助手服务未运行"))?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let transport = |error: std::io::Error| HelperError::new("transportError", error.to_string());
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(transport)?;
    stream.set_read_timeout(Some(timeout)).map_err(transport)?;
    stream.set_write_timeout(Some(timeout)).map_err(transport)?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!("{method} {target} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nconnection: close\r\n");
    if body.is_some() {
        head.push_str(&format!("content-type: application/json\r\ncontent-length: {}\r\n", payload.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(payload.as_bytes())).map_err(transport)?;
    // Read up to the declared length rather than to the end of the stream.
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(complete) = complete_length(&raw) {
            if raw.len() >= complete {
                raw.truncate(complete);
                break;
            }
        }
        let read = stream.read(&mut chunk).map_err(transport)?;
        if read == 0 || raw.len() > 1 << 20 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
    }
    parse_reply(&raw).ok_or_else(|| HelperError::new("transportError", "助手返回了无法解析的响应"))
}

/// Header length plus Content-Length, once the header is in.
fn complete_length(raw: &[u8]) -> Option<usize> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head = String::from_utf8_lossy(&raw[..end]);
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())?;
    Some(end + length)
}

fn parse_reply(raw: &[u8]) -> Option<Reply> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let mut lines = head.lines();
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let protocol = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(PROTOCOL_VERSION_HEADER))
        .map(|(_, value)| value.trim().to_string());
    Some(Reply { status, protocol, body: body.to_string() })
}

fn error_from(reply: &Reply, operation: &str) -> HelperError {
    let data: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    match (data["code"].as_str(), data["message"].as_str()) {
        (Some(code), Some(message)) => HelperError {
            code: code.into(),
            message: message.into(),
            os_error: data["details"]["osError"].as_i64(),
        },
        _ => HelperError::new("unexpectedStatus", format!("{operation} 返回 HTTP {}", reply.status)),
    }
}

/// helper_client.dart readiness: the helper answers for this exact core,
/// speaks this protocol and is the installed copy.
pub fn readiness(core: &Path) -> Readiness {
    readiness_at(core, installed_path().ok().as_deref())
}

fn readiness_at(core: &Path, expected: Option<&Path>) -> Readiness {
    let digest = match core_sha256(core) {
        Ok(digest) => digest,
        Err(error) => return Readiness::NotReady(format!("无法读取内核：{error}")),
    };
    let reply = match request("GET", &format!("/ping?coreSha256={digest}"), None, PING_TIMEOUT) {
        Ok(reply) => reply,
        Err(error) => return Readiness::NotReady(error.message),
    };
    readiness_from(&reply, expected)
}

fn readiness_from(reply: &Reply, expected: Option<&Path>) -> Readiness {
    if reply.protocol.as_deref() != Some(PROTOCOL_VERSION) {
        return Readiness::NotReady(format!("助手协议不匹配：{:?}", reply.protocol));
    }
    if reply.status != 200 {
        let code = serde_json::from_str::<Value>(&reply.body).ok().and_then(|v| v["code"].as_str().map(str::to_owned));
        return Readiness::NotReady(match code.as_deref() {
            Some("coreSha256Mismatch") => "助手登记的内核与当前内核不同".into(),
            _ => format!("助手无法访问内核：{}", reply.body.trim()),
        });
    }
    let same = expected.is_some_and(|path| path.as_os_str().eq_ignore_ascii_case(reply.body.trim()));
    if !same {
        return Readiness::NotReady("助手程序路径不符".into());
    }
    Readiness::Ready
}

pub fn start(address: &str, session_id: &str) -> Result<u32, HelperError> {
    let reply = request("POST", "/start", Some(&json!({"address": address, "sessionId": session_id})), START_TIMEOUT)?;
    if reply.status != 200 {
        return Err(error_from(&reply, "start"));
    }
    let data: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    match (data["sessionId"].as_str(), data["pid"].as_u64()) {
        (Some(session), Some(pid)) if session == session_id && pid > 0 && pid <= u32::MAX as u64 => Ok(pid as u32),
        _ => Err(HelperError::new("invalidResponse", "助手返回了无效的启动结果")),
    }
}

/// HelperCoreLease.stop: `Ok(true)` when the helper stopped it, `Ok(false)`
/// when nothing ran under this session.
pub fn stop(session_id: &str) -> Result<bool, HelperError> {
    let reply = request("POST", "/stop", Some(&json!({"sessionId": session_id})), STOP_TIMEOUT)?;
    let data: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    if reply.status == 409 {
        if let Some(reason) = data["reason"].as_str() {
            return Err(HelperError::new(reason, "助手拒绝停止其他会话的内核"));
        }
    }
    if reply.status != 200 {
        return Err(error_from(&reply, "stop"));
    }
    match (data["sessionId"].as_str(), data["stopped"].as_bool(), data["reason"].as_str()) {
        (Some(session), Some(true), None) if session == session_id => Ok(true),
        (Some(session), Some(false), Some("notRunning")) if session == session_id => Ok(false),
        _ => Err(HelperError::new("invalidResponse", "助手返回了无效的停止结果")),
    }
}

/// process_probe.dart: a helper core belongs to SYSTEM; OpenProcess fails
/// with ERROR_INVALID_PARAMETER only when no such process exists.
pub fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const STILL_ACTIVE: u32 = 259;
    if pid == 0 {
        return false;
    }
    // SAFETY: plain kernel32 calls; the handle is closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let mut code = 0u32;
        let alive = GetExitCodeProcess(handle, &mut code) == 0 || code == STILL_ACTIVE;
        CloseHandle(handle);
        alive
    }
}

/// system.dart registerHelperService: the helper is ready, or the user
/// approves one elevated install and it becomes ready within the wait.
pub enum Authorization {
    /// AuthorizeCode.none: already usable.
    Ready,
    /// AuthorizeCode.success: just installed; the core must restart through it.
    Installed,
}

pub fn authorize(core: &Path) -> Result<Authorization> {
    if readiness(core) == Readiness::Ready {
        return Ok(Authorization::Ready);
    }
    let helper = bundled().context("缺少 core/FlClashRSHelper.exe，请检查程序包")?;
    let arguments = format!("install --owner-pid {} --core \"{}\"", std::process::id(), core.display());
    let code = crate::platform::run_elevated(&helper, &arguments, Duration::from_secs(120))?;
    if code != 0 {
        bail!("安装助手服务失败（退出码 {code}）");
    }
    let started = Instant::now();
    loop {
        match readiness(core) {
            Readiness::Ready => return Ok(Authorization::Installed),
            Readiness::NotReady(reason) if started.elapsed() >= READY_WAIT => {
                bail!("助手服务安装后未就绪：{reason}")
            }
            Readiness::NotReady(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u16, protocol: Option<&str>, body: &str) -> Reply {
        Reply { status, protocol: protocol.map(str::to_owned), body: body.into() }
    }

    #[test]
    fn reads_a_helper_reply() {
        let raw = b"HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\nX-FlClash-Helper-Protocol: 8\r\n\r\n{\"code\":\"coreSha256Mismatch\",\"message\":\"Core SHA256 mismatch\"}";
        let reply = parse_reply(raw).unwrap();
        assert_eq!(reply.status, 409);
        assert_eq!(reply.protocol.as_deref(), Some("8"));
        assert_eq!(error_from(&reply, "ping").code, "coreSha256Mismatch");
        assert!(parse_reply(b"garbage").is_none());
    }

    #[test]
    fn ready_only_for_this_protocol_core_and_installed_copy() {
        let expected = Path::new(r"C:\Program Files\FlClash-RS\Helper\FlClashRSHelper.exe");
        let ok = reply(200, Some("9"), r"c:\program files\flclash-rs\helper\FlClashRSHelper.exe");
        assert_eq!(readiness_from(&ok, Some(expected)), Readiness::Ready);
        assert!(matches!(readiness_from(&reply(200, Some("8"), r"C:\x"), Some(expected)), Readiness::NotReady(_)));
        assert!(matches!(readiness_from(&reply(200, Some("9"), r"C:\Users\me\FlClashRSHelper.exe"), Some(expected)), Readiness::NotReady(_)));
        let mismatch = reply(409, Some("9"), r#"{"code":"coreSha256Mismatch","message":"x"}"#);
        assert_eq!(readiness_from(&mismatch, Some(expected)), Readiness::NotReady("助手登记的内核与当前内核不同".into()));
        assert!(matches!(readiness_from(&ok, None), Readiness::NotReady(_)));
    }

    #[test]
    fn only_refusals_before_a_spawn_allow_a_direct_retry() {
        assert!(HelperError::new("coreVerificationFailed", "").before_spawn());
        assert!(HelperError::new("processLaunchFailed", "").before_spawn());
        assert!(!HelperError::new("transportError", "").before_spawn());
        assert!(!HelperError::new("coreStopFailed", "").before_spawn());
    }

    #[test]
    fn this_process_is_alive_and_a_missing_one_is_not() {
        assert!(process_alive(std::process::id()));
        assert!(!process_alive(0));
        assert!(!process_alive(u32::MAX - 3));
    }

    /// HelperCoreLease.stop: a confirmed stop ends the wait even while the
    /// pid still looks alive, as a SYSTEM core's does until the pipe closes.
    #[test]
    fn a_confirmed_helper_stop_needs_no_liveness_wait() {
        let pid = std::process::id();
        assert!(process_alive(pid));
        let mut child = crate::event_core::CoreChild::Helper { pid, session: "0".repeat(32), exited: true };
        let started = Instant::now();
        child.wait().unwrap();
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(child.try_wait().unwrap().is_some());
        child.kill().unwrap();
    }

    /// The helper's console mode with this account's rights: the same routes,
    /// owner check and core verification the service uses, driving a real
    /// event core over this client's pipe. Only the SCM registration and the
    /// UAC install are left out.
    #[test]
    #[ignore = "requires the locally bundled FlClashCore.exe and a built FlClashRSHelper.exe"]
    fn the_helper_starts_and_stops_the_event_core_over_the_clients_pipe() {
        use std::io::BufRead;
        let built = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join(HELPER_NAME);
        assert!(built.is_file(), "build the helper first: cargo build --bin FlClashRSHelper");
        let core = crate::event_core::bundled().expect("event core");
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("flclash-helper-test-{stamp}"));
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let helper = root.join(HELPER_NAME);
        std::fs::copy(&built, &helper).unwrap();
        std::fs::copy(&core, root.join("FlClashCore.exe")).unwrap();
        let digest = core_sha256(&core).unwrap();
        let sid = {
            let output = std::process::Command::new("whoami").arg("/user").arg("/fo").arg("csv").arg("/nh").output().unwrap();
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            text.trim().rsplit(',').next().unwrap().trim_matches('"').to_string()
        };
        let mut server = std::process::Command::new(&helper)
            .args(["serve", "--owner-sid", &sid, "--core-sha256", &digest])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        struct Cleanup(std::process::Child, PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }
        let mut line = String::new();
        std::io::BufReader::new(server.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let _cleanup = Cleanup(server, root.clone());
        let port: u16 = line.trim().strip_prefix("port ").unwrap().parse().unwrap();
        TEST_PORT.set(Some(port));

        assert_eq!(readiness_at(&core, Some(&helper)), Readiness::Ready);
        // Another copy of the helper, or another core, is not this helper.
        assert!(matches!(readiness_at(&core, Some(Path::new(r"C:\elsewhere\FlClashRSHelper.exe"))), Readiness::NotReady(_)));

        let controller = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let control = controller.local_addr().unwrap();
        let mixed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        drop(controller);
        let runtime = home.join("runtime.yaml");
        std::fs::write(&runtime, format!("proxies: []\nrules: ['MATCH,DIRECT']\nmixed-port: {mixed}\nexternal-controller: {control}\nsecret: fixture-secret\nallow-lan: false\n")).unwrap();
        let host = crate::event_core::start(&core, &home, &runtime, &format!("http://{control}"), "fixture-secret", json!({}), crate::delay::TIMEOUT, true)
            .unwrap_or_else(|error| {
                let logs = request("GET", "/logs", None, PING_TIMEOUT).map(|reply| reply.body);
                panic!("{error:#}; helper logs: {logs:?}")
            });
        let mut child = host.child;
        assert!(child.through_helper(), "the core came from the helper");
        let crate::event_core::CoreChild::Helper { pid, .. } = child else { unreachable!() };
        assert!(process_alive(pid));
        let api = crate::api::Api::new(&format!("http://{control}"), "fixture-secret").unwrap().with_events(host.client.clone());
        let ready = Instant::now();
        while api.get(&["version"]).is_err() {
            assert!(ready.elapsed() < Duration::from_secs(5), "the helper's core never served");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(child.try_wait().unwrap().is_none());
        drop(host.client);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!process_alive(pid));
        assert!(child.try_wait().unwrap().is_some());
        // Nothing runs under that session any more.
        let crate::event_core::CoreChild::Helper { session, .. } = &child else { unreachable!() };
        assert_eq!(stop(session), Ok(false));
        TEST_PORT.set(None);
    }

    /// The same console-mode helper starting a Concord core (protocol 9 hands
    /// it the session on stdin), driven through concord_host as the worker does.
    #[test]
    #[ignore = "requires FLCLASH_RS_CONCORD and a built FlClashRSHelper.exe"]
    fn the_helper_starts_a_concord_core_with_its_token() {
        use std::io::BufRead;
        let Some(core) = crate::concord_host::executable() else {
            eprintln!("FLCLASH_RS_CONCORD is not set");
            return;
        };
        let built = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join(HELPER_NAME);
        assert!(built.is_file(), "build the helper first: cargo build --bin FlClashRSHelper");
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("flclash-helper-concord-{stamp}"));
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let helper = root.join(HELPER_NAME);
        std::fs::copy(&built, &helper).unwrap();
        // helper/service.rs install copies the given core under this name,
        // its Tailscale library beside it.
        std::fs::copy(&core, root.join("FlClashCore.exe")).unwrap();
        std::fs::copy(core.with_file_name("concord_tsnet.dll"), root.join("concord_tsnet.dll")).unwrap();
        let digest = core_sha256(&core).unwrap();
        let sid = {
            let output = std::process::Command::new("whoami").arg("/user").arg("/fo").arg("csv").arg("/nh").output().unwrap();
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            text.trim().rsplit(',').next().unwrap().trim_matches('"').to_string()
        };
        let mut server = std::process::Command::new(&helper)
            .args(["serve", "--owner-sid", &sid, "--core-sha256", &digest])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        struct Cleanup(std::process::Child, PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }
        let mut line = String::new();
        std::io::BufReader::new(server.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let _cleanup = Cleanup(server, root.clone());
        let port: u16 = line.trim().strip_prefix("port ").unwrap().parse().unwrap();
        TEST_PORT.set(Some(port));
        assert_eq!(readiness_at(&core, Some(&helper)), Readiness::Ready);

        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (mixed, control) = (free(), free());
        let runtime = home.join("runtime.yaml");
        std::fs::write(&runtime, format!("proxies: []\nrules: ['MATCH,DIRECT']\nmixed-port: {mixed}\nallow-lan: false\n")).unwrap();
        let endpoint = format!("http://127.0.0.1:{control}");
        let host = crate::concord_host::start(&core, &home, &runtime, &endpoint, "fixture-secret", false, serde_json::Value::Null, json!({}), crate::delay::TIMEOUT, false, true)
            .unwrap_or_else(|error| {
                let logs = request("GET", "/logs", None, PING_TIMEOUT).map(|reply| reply.body);
                panic!("{error:#}; helper logs: {logs:?}")
            });
        let mut child = host.child;
        assert!(child.through_helper(), "the core came from the helper");
        let crate::event_core::CoreChild::Helper { pid, .. } = child else { unreachable!() };
        assert!(process_alive(pid));
        let api = crate::api::Api::new(&endpoint, "fixture-secret").unwrap().with_events(host.client.clone());
        assert!(api.get(&["version"]).is_ok());
        // TUN goes through config.patch; this account cannot create the adapter,
        // so only the call's routing is checked, not the adapter.
        let _ = api.patch(json!({"tun": {"enable": false}}));
        drop(api);
        drop(host.client);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!process_alive(pid));
        TEST_PORT.set(None);
    }

    #[test]
    fn hashes_a_core_once_per_file() {
        let path = std::env::temp_dir().join(format!("flclash-rs-core-digest-{}", std::process::id()));
        std::fs::write(&path, b"test").unwrap();
        assert_eq!(core_sha256(&path).unwrap(), "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08");
        std::fs::write(&path, b"tests").unwrap();
        assert_ne!(core_sha256(&path).unwrap(), "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08");
        std::fs::remove_file(path).unwrap();
    }
}
