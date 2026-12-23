//! Native FlClash core transport: little-endian length framed JSON on a private pipe.
//! A reader drains request/DNS events even while the window is hidden.
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Child,
    sync::mpsc::Receiver,
};

pub struct Event {
    pub kind: String,
    pub data: Value,
}

/// A failed core call: the core's own `code` when it answered, `ipc_error` when
/// the pipe broke. MITM uses the code to tell a missing handler from a fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallError {
    pub code: String,
    pub message: String,
}

impl CallError {
    pub const NOT_IMPLEMENTED: &'static str = "not_implemented";
    pub const IPC_ERROR: &'static str = "ipc_error";

    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn ipc(message: impl Into<String>) -> Self {
        Self::new(Self::IPC_ERROR, message)
    }

    /// The core has no handler for the method at all.
    pub fn not_implemented(&self) -> bool {
        self.code == Self::NOT_IMPLEMENTED
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "原版内核：{}", self.message)
    }
}

impl std::error::Error for CallError {}
// A separate bounded inbox prevents logs from filling the request/DNS queue.
#[derive(Default)]
struct LogInbox(std::collections::VecDeque<String>);
impl LogInbox {
    fn offer(&mut self, data: &Value) {
        // Native IPC uses the Go event's field names (HTTP /logs uses lowercase).
        let Some(payload) = data["Payload"].as_str() else {
            return;
        };
        let level: String = data["LogLevel"]
            .as_str()
            .unwrap_or("info")
            .chars()
            .take(32)
            .collect();
        let line = format!("[{level}] {payload}").chars().take(2048).collect();
        if self.0.len() == 256 {
            self.0.pop_front();
        }
        self.0.push_back(line);
    }
    fn take(&mut self) -> Vec<String> {
        self.0.drain(..).collect()
    }
}
pub struct Host {
    pub child: CoreChild,
    pub client: Client,
    pub events: Receiver<Event>,
}

/// launcher.dart's two leases: a core this client spawned, or one the helper
/// service spawned with system rights (for TUN) under a session id.
pub enum CoreChild {
    Direct(Child),
    Helper { pid: u32, session: String, exited: bool },
}

/// How a core ended, for status text.
pub struct Exit(String);

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl CoreChild {
    pub fn through_helper(&self) -> bool {
        matches!(self, Self::Helper { .. })
    }

    pub fn try_wait(&mut self) -> std::io::Result<Option<Exit>> {
        match self {
            Self::Direct(child) => Ok(child.try_wait()?.map(|status| Exit(status.to_string()))),
            Self::Helper { exited: true, .. } => Ok(Some(Exit("已停止".into()))),
            Self::Helper { pid, .. } => {
                Ok((!crate::helper_client::process_alive(*pid)).then(|| Exit("助手启动的内核已退出".into())))
            }
        }
    }

    /// HelperCoreLease.stop: a dead helper takes its core with it, so an
    /// unreachable helper with no live core still counts as stopped.
    pub fn kill(&mut self) -> std::io::Result<()> {
        match self {
            Self::Direct(child) => child.kill(),
            Self::Helper { exited: true, .. } => Ok(()),
            Self::Helper { pid, session, exited } => match crate::helper_client::stop(session) {
                Ok(_) => {
                    *exited = true;
                    Ok(())
                }
                Err(error) if error.code == "transportError" && !crate::helper_client::process_alive(*pid) => {
                    *exited = true;
                    Ok(())
                }
                Err(error) => Err(std::io::Error::other(error.to_string())),
            },
        }
    }

    pub fn wait(&mut self) -> std::io::Result<()> {
        match self {
            Self::Direct(child) => child.wait().map(|_| ()),
            // HelperCoreLease.stop: the helper answers once the core exited
            // (exitConfirmed). A SYSTEM core's pid stays unopenable, not gone,
            // while this client still holds the pipe it used.
            Self::Helper { exited: true, .. } => Ok(()),
            Self::Helper { pid, .. } => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
                while crate::helper_client::process_alive(*pid) {
                    if std::time::Instant::now() >= deadline {
                        return Err(std::io::Error::other("助手启动的内核未在 6 秒内退出"));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Ok(())
            }
        }
    }
}
pub fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let parent = exe.parent()?;
    [
        parent.join("core/FlClashCore.exe"),
        parent.join("../../core/FlClashCore.exe"),
        parent.join("../core/FlClashCore.exe"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("core/FlClashCore.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[cfg(windows)]
pub use windows::{compile_rule_set, convert_proxies, decrypt_config, start, Client, Helper};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        collections::HashMap,
        fs,
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        process::{Command, Stdio},
        sync::{
            atomic::{AtomicBool, AtomicU64, Ordering},
            mpsc::{self, SyncSender},
            Arc, Mutex,
        },
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{
            LocalFree, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING,
            INVALID_HANDLE_VALUE,
        },
        Security::{
            Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
        },
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS,
        },
    };
    const MAX_FRAME: usize = 4 * 1024 * 1024;
    struct Inner {
        pipe: OwnedHandle,
        write: Mutex<()>,
        pending: Mutex<HashMap<String, SyncSender<Value>>>,
        delays: Mutex<crate::delay::Events>,
        /// The latest routeChanged; only the newest counters matter.
        route: Mutex<Option<Value>>,
        logs: Mutex<LogInbox>,
        quit: AtomicBool,
        sequence: AtomicU64,
        dropped: AtomicU64,
    }
    struct Session {
        inner: Arc<Inner>,
        reader: Mutex<Option<thread::JoinHandle<()>>>,
        home: PathBuf,
        endpoint: String,
        secret: String,
        probe_timeout: AtomicU64,
    }
    impl Drop for Session {
        fn drop(&mut self) {
            self.inner.quit.store(true, Ordering::Relaxed);
            if let Ok(reader) = self.reader.get_mut() {
                if let Some(reader) = reader.take() {
                    let _ = reader.join();
                }
            }
        }
    }
    /// The Go event core's session (core/server.go over the pipe).
    #[derive(Clone)]
    pub struct GoClient(Arc<Session>);

    /// The core the worker drives: the Go event core, or Concord behind an
    /// adapter speaking the same calls and events (concord_host).
    #[derive(Clone)]
    pub enum Client {
        Go(GoClient),
        Concord(crate::concord_host::Client),
    }

    macro_rules! either {
        ($self:ident, $client:ident => $body:expr) => {
            match $self {
                Client::Go($client) => $body,
                Client::Concord($client) => $body,
            }
        };
    }

    impl Client {
        pub fn take_logs(&self) -> Vec<String> {
            either!(self, c => c.take_logs())
        }
        pub fn set_probe_timeout(&self, timeout: u64) -> Result<()> {
            either!(self, c => c.set_probe_timeout(timeout))
        }
        pub fn take_delays(&self) -> Vec<Value> {
            either!(self, c => c.take_delays())
        }
        pub fn take_route(&self) -> Option<Value> {
            either!(self, c => c.take_route())
        }
        pub fn set_controller_cors(&self, enabled: bool) -> Result<()> {
            match self {
                Client::Concord(client) => client.set_controller_cors(enabled),
                _ => anyhow::bail!("跨域设置需要 Concord 内核"),
            }
        }
        pub fn set_mitm_capture(&self, capture: bool) -> Result<()> {
            match self {
                Client::Concord(client) => client.set_mitm_capture(capture),
                Client::Go(_) => Ok(()),
            }
        }
        /// Only Concord takes a host credential.
        pub fn host_credential(&self) -> Option<&str> {
            match self {
                Client::Concord(client) => Some(client.host_credential()),
                Client::Go(_) => None,
            }
        }
        pub fn set_tailscale_inbound(&self, inbound: Value) {
            if let Client::Concord(client) = self {
                client.set_tailscale_inbound(inbound);
            }
        }
        /// CoreAction.reportNetworkChange. The Go core (v0.9.5) takes every
        /// desktop change as `network.changed` (clears DNS, moves the route
        /// epoch) and has no reset for the desktop; Concord's
        /// `network.update` resets only for another uplink.
        pub fn report_network_change(&self, interface_changed: bool) -> Result<()> {
            match self {
                Client::Concord(client) => client.update_network(interface_changed),
                Client::Go(_) => self.call("network.changed", json!({})).map(|_| ()),
            }
        }
        pub fn is_concord(&self) -> bool {
            matches!(self, Client::Concord(_))
        }
        pub fn dropped(&self) -> u64 {
            either!(self, c => c.dropped())
        }
        pub fn call(&self, method: &str, arguments: Value) -> Result<Value> {
            either!(self, c => c.call(method, arguments))
        }
        pub fn call_checked(&self, method: &str, arguments: Value) -> std::result::Result<Value, CallError> {
            either!(self, c => c.call_checked(method, arguments))
        }
        pub fn reload(&self, payload: &str, selected: Value) -> Result<Value> {
            either!(self, c => c.reload(payload, selected))
        }
        pub fn reload_with_rollback(&self, payload: &str, selected: Value, rollback: Value) -> Result<Value> {
            either!(self, c => c.reload_with_rollback(payload, selected, rollback))
        }
    }

    impl GoClient {
        pub fn take_logs(&self) -> Vec<String> {
            self.0
                .inner
                .logs
                .lock()
                .map(|mut logs| logs.take())
                .unwrap_or_default()
        }
        pub fn set_probe_timeout(&self, timeout: u64) -> Result<()> {
            self.call(
                "config.update",
                json!({"options":{"delay-test-timeout":timeout}}),
            )?;
            self.0.probe_timeout.store(timeout, Ordering::Relaxed);
            Ok(())
        }
        pub fn take_delays(&self) -> Vec<Value> {
            self.0
                .inner
                .delays
                .lock()
                .map(|mut d| d.take())
                .unwrap_or_default()
        }
        pub fn take_route(&self) -> Option<Value> {
            self.0.inner.route.lock().ok()?.take()
        }
        pub fn dropped(&self) -> u64 {
            self.0.inner.dropped.load(Ordering::Relaxed)
        }
        pub fn call(&self, method: &str, arguments: Value) -> Result<Value> {
            self.call_checked(method, arguments).map_err(Into::into)
        }
        /// Like `call`, but keeps the core's error code for callers that branch
        /// on it; transport failures carry `CallError::IPC_ERROR`.
        pub fn call_checked(
            &self,
            method: &str,
            arguments: Value,
        ) -> std::result::Result<Value, CallError> {
            if self.0.inner.quit.load(Ordering::Relaxed) {
                return Err(CallError::ipc("原版事件内核已断开"));
            }
            let id = self
                .0
                .inner
                .sequence
                .fetch_add(1, Ordering::Relaxed)
                .to_string();
            let body = serde_json::to_vec(&json!({"id":id,"method":method,"arguments":arguments}))
                .map_err(|error| CallError::ipc(error.to_string()))?;
            if body.len() > MAX_FRAME {
                return Err(CallError::ipc("内核调用超过 4 MiB"));
            }
            let (tx, rx) = mpsc::sync_channel(1);
            self.0
                .inner
                .pending
                .lock()
                .map_err(|_| CallError::ipc("IPC 锁异常"))?
                .insert(id.clone(), tx);
            let write = (|| -> std::result::Result<(), CallError> {
                let _lock = self
                    .0
                    .inner
                    .write
                    .lock()
                    .map_err(|_| CallError::ipc("IPC 写锁异常"))?;
                let mut frame = (body.len() as u32).to_le_bytes().to_vec();
                frame.extend_from_slice(&body);
                let started = Instant::now();
                let mut offset = 0;
                while offset < frame.len() {
                    let mut written = 0;
                    let ok = unsafe {
                        WriteFile(
                            self.0.inner.pipe.as_raw_handle(),
                            frame[offset..].as_ptr(),
                            (frame.len() - offset) as u32,
                            &mut written,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 {
                        let error = std::io::Error::last_os_error();
                        if error.raw_os_error() != Some(ERROR_NO_DATA as i32) {
                            return Err(CallError::ipc(error.to_string()));
                        }
                    }
                    offset += written as usize;
                    if started.elapsed() > Duration::from_secs(5) {
                        return Err(CallError::ipc("IPC 写入超时"));
                    }
                    if written == 0 {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                Ok(())
            })();
            if let Err(error) = write {
                self.0.inner.pending.lock().unwrap().remove(&id);
                return Err(error);
            }
            let result = rx.recv_timeout(Duration::from_secs(60));
            self.0.inner.pending.lock().unwrap().remove(&id);
            let response =
                result.map_err(|_| CallError::ipc("原版事件内核调用超时或连接中断"))?;
            if let Some(error) = response.get("error") {
                return Err(CallError::new(
                    error["code"].as_str().unwrap_or("core_error"),
                    error["message"].as_str().unwrap_or("调用失败"),
                ));
            }
            if response.get("file").is_some() {
                return Err(CallError::ipc("当前调用返回了不支持的文件响应"));
            }
            Ok(response["result"].clone())
        }
        fn apply(&self, payload: &str, selected: Value) -> Result<()> {
            let mut yaml: serde_yaml::Value = serde_yaml::from_str(payload)?;
            // config.setup applies the profile; config.update explicitly starts the HTTP server.
            yaml["external-controller"] = "".into();
            yaml["secret"] = "".into();
            fs::write(
                self.0.home.join("config.yaml"),
                serde_yaml::to_string(&yaml)?,
            )?;
            self.call(
                "config.setup",
                json!({"selected-map":selected,"options":{"delay-test-timeout":self.0.probe_timeout.load(Ordering::Relaxed)}}),
            )?;
            let address = url::Url::parse(&self.0.endpoint)?;
            self.call("config.update",json!({"external-controller":format!("127.0.0.1:{}",address.port_or_known_default().unwrap_or(9090)),"secret":self.0.secret}))?;
            Ok(())
        }
        pub fn reload(&self, payload: &str, selected: Value) -> Result<Value> {
            self.reload_with_rollback(payload, selected.clone(), selected)
        }
        pub fn reload_with_rollback(
            &self,
            payload: &str,
            selected: Value,
            rollback: Value,
        ) -> Result<Value> {
            let old = fs::read_to_string(self.0.home.join("config.yaml"))?;
            if let Err(error) = self.apply(payload, selected) {
                if let Err(rollback) = self.apply(&old, rollback) {
                    bail!("{error}；原版内核配置恢复失败：{rollback}");
                }
                return Err(error);
            }
            Ok(Value::Null)
        }
    }
    fn reader(inner: Arc<Inner>, events: SyncSender<Event>) {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 65536];
        while !inner.quit.load(Ordering::Relaxed) {
            let mut size = 0;
            let ok = unsafe {
                ReadFile(
                    inner.pipe.as_raw_handle(),
                    chunk.as_mut_ptr(),
                    chunk.len() as u32,
                    &mut size,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(ERROR_NO_DATA as i32) {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
                break;
            }
            if size == 0 {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            buffer.extend_from_slice(&chunk[..size as usize]);
            let mut consumed = 0;
            while buffer.len() - consumed >= 4 {
                let length =
                    u32::from_le_bytes(buffer[consumed..consumed + 4].try_into().unwrap()) as usize;
                if length > MAX_FRAME {
                    inner.quit.store(true, Ordering::Relaxed);
                    break;
                }
                if buffer.len() - consumed < length + 4 {
                    break;
                }
                let value =
                    serde_json::from_slice::<Value>(&buffer[consumed + 4..consumed + 4 + length]);
                consumed += length + 4;
                if let Ok(value) = value {
                    if let Some(id) = value["id"].as_str() {
                        if let Some(tx) = inner.pending.lock().unwrap().remove(id) {
                            let _ = tx.try_send(value);
                        }
                    } else if value["method"] == "message" {
                        for message in value["arguments"].as_array().into_iter().flatten() {
                            if let Some(kind) = message["type"].as_str().filter(|s| {
                                matches!(*s, "request" | "requestTraffic" | "dns" | "delay" | "log" | "routeChanged" | "geoUpdate" | "dialerLoop")
                            }) {
                                if kind == "log" {
                                    if let Ok(mut logs) = inner.logs.lock() {
                                        logs.offer(&message["data"]);
                                    }
                                    continue;
                                }
                                if kind == "routeChanged" {
                                    if let Ok(mut route) = inner.route.lock() {
                                        *route = Some(message["data"].clone());
                                    }
                                    continue;
                                }
                                if kind == "delay" {
                                    if let Ok(mut d) = inner.delays.lock() {
                                        d.offer(&message["data"]);
                                    }
                                    continue;
                                }
                                // Each queue entry is bounded too; frames and queue cannot grow indefinitely.
                                if message["data"].to_string().len() > 16 * 1024
                                    || events
                                        .try_send(Event {
                                            kind: kind.into(),
                                            data: message["data"].clone(),
                                        })
                                        .is_err()
                                {
                                    inner.dropped.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                }
            }
            if consumed > 0 {
                buffer.drain(..consumed);
            }
        }
        inner.quit.store(true, Ordering::Relaxed);
        inner.pending.lock().unwrap().clear();
    }
    pub fn start(
        executable: &Path,
        home: &Path,
        runtime: &Path,
        endpoint: &str,
        secret: &str,
        selected: Value,
        probe_timeout: u64,
        through_helper: bool,
    ) -> Result<Host> {
        let (mut child, client, events) = spawn(executable, home, endpoint, secret, probe_timeout, through_helper)?;
        let client_go = client.clone();
        let initialize = (|| -> Result<()> {
            client.call("core.init", json!({"home-dir":home,"version":0}))?;
            client.apply(&fs::read_to_string(runtime)?, selected)?;
            client.call("listener.start", Value::Null)?;
            Ok(())
        })();
        match initialize {
            Ok(()) => Ok(Host {
                child,
                client: Client::Go(client_go),
                events,
            }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
    /// One call to a short-lived core of our own, as upstream's controller
    /// makes to its always-running core: no config is applied and no listener
    /// starts. `home` is a scratch directory the caller owns.
    fn call_once(
        executable: &Path,
        home: &Path,
        method: &str,
        arguments: Value,
    ) -> std::result::Result<Value, CallError> {
        // UPSTREAM_SYNC.md v0.9.6 stage 1: Concord serves these itself.
        if let Some(concord) = crate::concord_host::executable() {
            return crate::concord_host::OneShot::start(&concord, home)?.call(method, arguments);
        }
        let (mut child, client, _events) = spawn(executable, home, "", "", 0, false)
            .map_err(|error| CallError::ipc(error.to_string()))?;
        let result = client
            .call_checked("core.init", json!({"home-dir":home,"version":0}))
            .and_then(|_| client.call_checked(method, arguments));
        drop(client);
        let _ = child.kill();
        let _ = child.wait();
        result
    }
    /// A short-lived helper core of our own kept for several pure calls
    /// (proxy.validate, shareLink.*) as upstream's always-running core serves
    /// them. No config is applied and no listener starts; dropping it ends
    /// the child process. `home` is a scratch directory the caller owns.
    pub struct Helper {
        go: Option<(CoreChild, GoClient)>,
        concord: Option<crate::concord_host::OneShot>,
    }
    impl Helper {
        pub fn start(executable: &Path, home: &Path) -> std::result::Result<Self, CallError> {
            // UPSTREAM_SYNC.md v0.9.6 stage 1: a Concord core in its place.
            if let Some(concord) = crate::concord_host::executable() {
                let core = crate::concord_host::OneShot::start(&concord, home)?;
                return Ok(Self { go: None, concord: Some(core) });
            }
            let (child, client, _events) = spawn(executable, home, "", "", 0, false)
                .map_err(|error| CallError::ipc(error.to_string()))?;
            let mut helper = Self { go: Some((child, client)), concord: None };
            helper.call("core.init", json!({"home-dir":home,"version":0}))?;
            Ok(helper)
        }
        pub fn call(&mut self, method: &str, arguments: Value) -> std::result::Result<Value, CallError> {
            match (&self.concord, &self.go) {
                (Some(core), _) => core.call(method, arguments),
                (None, Some((_, client))) => client.call_checked(method, arguments),
                (None, None) => Err(CallError::ipc("辅助内核已结束")),
            }
        }
        pub fn alive(&mut self) -> bool {
            match (&mut self.concord, &mut self.go) {
                (Some(core), _) => core.alive(),
                (None, Some((child, _))) => matches!(child.try_wait(), Ok(None)),
                (None, None) => false,
            }
        }
    }
    impl Drop for Helper {
        fn drop(&mut self) {
            if let Some((mut child, client)) = self.go.take() {
                drop(client);
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    /// core/config.go handleDecryptConfig (`config.decrypt`).
    pub fn decrypt_config(
        executable: &Path,
        home: &Path,
        path: &Path,
        age_secret_key: &str,
    ) -> std::result::Result<String, CallError> {
        match call_once(
            executable,
            home,
            "config.decrypt",
            json!({"path":path,"age-secret-key":age_secret_key}),
        )? {
            Value::String(text) => Ok(text),
            other => Err(CallError::new("invalid_reply", format!("内核返回了非文本解密结果：{}", other))),
        }
    }
    /// core/rule_set.go handleCompileRuleSet (`ruleSet.compile`) in a
    /// short-lived core whose home is `home`, so the set lands in its
    /// `providers/rules` cache.
    pub fn compile_rule_set(
        executable: &Path,
        home: &Path,
        name: &str,
        url: &str,
    ) -> std::result::Result<Value, CallError> {
        call_once(executable, home, "ruleSet.compile", json!({"name":name,"url":url}))
    }
    /// core/proxy.go handleConvertProxies (`proxy.convert`): mihomo's
    /// ConvertsV2Ray over a share-link list, plain or Base64.
    pub fn convert_proxies(
        executable: &Path,
        home: &Path,
        path: &Path,
    ) -> std::result::Result<Vec<Value>, CallError> {
        match call_once(executable, home, "proxy.convert", json!({"path":path}))? {
            Value::Array(items) => Ok(items),
            Value::Null => Ok(vec![]),
            other => Err(CallError::new("invalid_reply", format!("内核返回了非列表转换结果：{}", other))),
        }
    }
    fn spawn(
        executable: &Path,
        home: &Path,
        endpoint: &str,
        secret: &str,
        probe_timeout: u64,
        through_helper: bool,
    ) -> Result<(CoreChild, GoClient, Receiver<Event>)> {
        // The pipe's 128-bit suffix doubles as the helper's session id.
        let session = crate::credentials::random_secret()?[..32].to_string();
        let name = format!(r"\\.\pipe\FlClashRS-{session}");
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let sddl: Vec<u16> = "D:P(A;;GA;;;SY)(A;;GA;;;OW)"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut descriptor = std::ptr::null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let raw = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                &attributes,
            )
        };
        unsafe {
            LocalFree(descriptor);
        }
        if raw == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().into());
        }
        let pipe = unsafe { OwnedHandle::from_raw_handle(raw) };
        let direct = || -> Result<CoreChild> {
            let log = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(home.join("core.log"))?;
            Ok(CoreChild::Direct(
                Command::new(executable)
                    .arg(&name)
                    .stdin(Stdio::null())
                    .stdout(Stdio::from(log.try_clone()?))
                    .stderr(Stdio::from(log))
                    .creation_flags(0x08000000)
                    .spawn()
                    .map_err(|error| crate::launch_policy::explain(error, executable, "无法启动原版事件内核"))?,
            ))
        };
        // HelperLauncher / FallbackCoreLauncher: a refusal before the helper
        // spawned anything falls back to a direct launch; any other failure
        // releases the session and is reported.
        let mut child = if through_helper {
            match crate::helper_client::start(&name, &session) {
                Ok(pid) => CoreChild::Helper { pid, session: session.clone(), exited: false },
                Err(error) => {
                    let _ = crate::helper_client::stop(&session);
                    if !error.before_spawn() {
                        return Err(error.into());
                    }
                    direct()?
                }
            }
        } else {
            direct()?
        };
        let initialize = (|| -> Result<(GoClient, Receiver<Event>)> {
            let started = Instant::now();
            loop {
                if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) } != 0 {
                    break;
                }
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
                    break;
                }
                if error.raw_os_error() != Some(ERROR_PIPE_LISTENING as i32) {
                    return Err(error.into());
                }
                if child.try_wait()?.is_some() {
                    bail!("事件内核在建立管道前退出，请检查 core.log");
                }
                if started.elapsed() > Duration::from_secs(5) {
                    bail!("事件内核连接管道超时");
                }
                thread::sleep(Duration::from_millis(10));
            }
            let inner = Arc::new(Inner {
                pipe,
                write: Mutex::new(()),
                pending: Mutex::new(HashMap::new()),
                delays: Default::default(),
                route: Default::default(),
                logs: Default::default(),
                quit: AtomicBool::new(false),
                sequence: AtomicU64::new(1),
                dropped: AtomicU64::new(0),
            });
            let (tx, rx) = mpsc::sync_channel(256);
            let read_inner = inner.clone();
            let join = thread::Builder::new()
                .name("flclash-events".into())
                .spawn(move || reader(read_inner, tx))?;
            let client = GoClient(Arc::new(Session {
                inner,
                reader: Mutex::new(Some(join)),
                home: home.to_owned(),
                endpoint: endpoint.into(),
                secret: secret.into(),
                probe_timeout: AtomicU64::new(probe_timeout),
            }));
            Ok((client, rx))
        })();
        match initialize {
            Ok((client, events)) => Ok((child, client, events)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
}

#[cfg(not(windows))]
#[derive(Clone)]
pub struct Client;
#[cfg(not(windows))]
impl Client {
    pub fn set_probe_timeout(&self, _: u64) -> Result<()> {
        bail!("当前事件内核适配仅支持 Windows")
    }
    pub fn take_delays(&self) -> Vec<Value> {
        Vec::new()
    }
    pub fn take_logs(&self) -> Vec<String> {
        Vec::new()
    }
    pub fn take_route(&self) -> Option<Value> {
        None
    }
    pub fn dropped(&self) -> u64 {
        0
    }
    pub fn call(&self, _: &str, _: Value) -> Result<Value> {
        bail!("当前事件内核适配仅支持 Windows")
    }
    pub fn call_checked(&self, _: &str, _: Value) -> std::result::Result<Value, CallError> {
        Err(CallError::ipc("当前事件内核适配仅支持 Windows"))
    }
    pub fn reload(&self, _: &str, _: Value) -> Result<Value> {
        bail!("当前事件内核适配仅支持 Windows")
    }
    pub fn reload_with_rollback(&self, _: &str, _: Value, _: Value) -> Result<Value> {
        bail!("当前事件内核适配仅支持 Windows")
    }
}
#[cfg(not(windows))]
pub fn start(_: &Path, _: &Path, _: &Path, _: &str, _: &str, _: Value, _: u64, _: bool) -> Result<Host> {
    bail!("当前事件内核适配仅支持 Windows")
}
#[cfg(not(windows))]
pub fn decrypt_config(_: &Path, _: &Path, _: &Path, _: &str) -> std::result::Result<String, CallError> {
    Err(CallError::ipc("当前事件内核适配仅支持 Windows"))
}
#[cfg(not(windows))]
pub fn compile_rule_set(_: &Path, _: &Path, _: &str, _: &str) -> std::result::Result<Value, CallError> {
    Err(CallError::ipc("当前事件内核适配仅支持 Windows"))
}
#[cfg(not(windows))]
pub struct Helper;
#[cfg(not(windows))]
impl Helper {
    pub fn start(_: &Path, _: &Path) -> std::result::Result<Self, CallError> {
        Err(CallError::ipc("当前事件内核适配仅支持 Windows"))
    }
    pub fn call(&mut self, _: &str, _: Value) -> std::result::Result<Value, CallError> {
        Err(CallError::ipc("当前事件内核适配仅支持 Windows"))
    }
    pub fn alive(&mut self) -> bool {
        false
    }
}
#[cfg(not(windows))]
pub fn convert_proxies(_: &Path, _: &Path, _: &Path) -> std::result::Result<Vec<Value>, CallError> {
    Err(CallError::ipc("当前事件内核适配仅支持 Windows"))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{Read, Write},
        net::{TcpListener, UdpSocket},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn a_core_error_keeps_its_code_and_a_transport_fault_does_not() {
        let missing = CallError::new(CallError::NOT_IMPLEMENTED, "unknown method: mitm.body");
        assert!(missing.not_implemented());
        assert_eq!(missing.to_string(), "原版内核：unknown method: mitm.body");
        assert!(!CallError::ipc("pipe closed").not_implemented());
    }
    #[test]
    #[ignore = "requires the locally bundled FlClashCore.exe"]
    fn helper_core_validates_and_round_trips_share_links_then_exits() {
        let home = std::env::temp_dir().join(format!(
            "flclash-helper-test-{}",
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&home).unwrap();
        let mut helper = Helper::start(&bundled().expect("bundled core"), &home).unwrap();
        assert!(helper.alive());
        let issues = helper
            .call("proxy.validate", json!({"proxies": [
                {"name": "ok", "type": "trojan", "server": "example.invalid", "port": 443, "password": "fixture"},
                {"name": "bad", "server": "example.invalid", "port": 443}
            ]}))
            .unwrap();
        assert_eq!(crate::proxy_link::issue_at(&issues, 0), None, "{issues}");
        assert!(crate::proxy_link::issue_at(&issues, 1).is_some(), "{issues}");
        let links = helper
            .call("shareLink.encode", json!({"proxies": [
                {"name": "Node A", "type": "trojan", "server": "example.invalid", "port": 443, "password": "fixture"}
            ]}))
            .unwrap();
        let link = links[0].as_str().unwrap().to_string();
        assert!(link.starts_with("trojan://"), "{link}");
        let decoded = helper.call("shareLink.decode", json!({"lines": [link, "not a link"]})).unwrap();
        assert_eq!(decoded[0][0]["name"], "Node A", "{decoded}");
        assert_eq!(decoded[0][0]["server"], "example.invalid");
        assert!(decoded[1].as_array().is_none_or(|v| v.is_empty()), "{decoded}");
        // v0.9.4 47824d4: HTTPUpgrade shares as type=httpupgrade and reads back.
        let links = helper
            .call("shareLink.encode", json!({"proxies": [
                {"name": "Up", "type": "vless", "server": "example.invalid", "port": 443, "uuid": "00000000-0000-0000-0000-000000000000", "tls": true, "network": "ws",
                 "ws-opts": {"path": "/up", "v2ray-http-upgrade": true}}
            ]}))
            .unwrap();
        let link = links[0].as_str().unwrap().to_string();
        assert!(link.contains("type=httpupgrade"), "{link}");
        let decoded = helper.call("shareLink.decode", json!({"lines": [link]})).unwrap();
        assert_eq!(decoded[0][0]["ws-opts"]["v2ray-http-upgrade"], true, "{decoded}");
        drop(helper);
        let _ = fs::remove_dir_all(&home);
    }
    #[test]
    #[ignore = "requires the locally bundled FlClashCore.exe"]
    fn native_core_decrypts_an_age_config_only_with_its_key() {
        // Fixture from scripts/diagnostics/age_fixture.py (test-only keys).
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/age");
        let home = std::env::temp_dir().join(format!(
            "flclash-age-test-{}",
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&home).unwrap();
        let core = bundled().expect("bundled core");
        let key = fs::read_to_string(fixtures.join("test-identity.txt")).unwrap();
        let plain = decrypt_config(&core, &home, &fixtures.join("encrypted.yaml"), key.trim()).unwrap();
        assert_eq!(plain, fs::read_to_string(fixtures.join("plain.yaml")).unwrap());
        let other = fs::read_to_string(fixtures.join("other-identity.txt")).unwrap();
        let error = decrypt_config(&core, &home, &fixtures.join("encrypted.yaml"), other.trim()).unwrap_err();
        assert!(!error.message.contains(other.trim()), "error must not echo the key");
        let _ = fs::remove_dir_all(&home);
    }
    /// The dashboard's probes against the real core. Every route ends in
    /// REJECT, so nothing leaves the machine and each answer is a failure.
    #[test]
    #[ignore = "requires the locally bundled FlClashCore.exe"]
    fn native_core_answers_the_dashboard_probes() {
        use crate::{probes::{Core, Probes}, routed_probe::Phase, service_probe::TARGETS};
        let home = std::env::temp_dir().join(format!("flclash-probe-test-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&home).unwrap();
        let free = || TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let (control, mixed) = (free(), free());
        let runtime = home.join("runtime.yaml");
        fs::write(&runtime, format!("proxies: []\nproxy-groups:\n  - name: 选择\n    type: select\n    proxies: [REJECT, DIRECT]\nrules: ['MATCH,选择']\nmixed-port: {}\nexternal-controller: {control}\nsecret: fixture-secret\n", mixed.port())).unwrap();
        let Host { child, client, events: _events } = start(&bundled().expect("event core"), &home, &runtime, &format!("http://{control}"), "fixture-secret", json!({}), crate::delay::TIMEOUT, false).unwrap();
        struct Guard(CoreChild);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let guard = Guard(child);
        let api = crate::api::Api::new(&format!("http://{control}"), "fixture-secret").unwrap().with_events(client.clone());
        let ready = Instant::now();
        while api.get(&["version"]).is_err() {
            assert!(ready.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(50));
        }
        // The calls themselves: a core without them would fail here.
        client.call("route.watch", json!({"watch": true})).unwrap();
        client.call("probe.services", crate::service_probe::check_arguments("google", false)).unwrap();
        client.call("probe.outboundIp", crate::service_probe::ip_arguments("选择", None)).unwrap();
        // Only the core can name an exit, so its own hits go back to it.
        let routed = client.call("probe.services", crate::service_probe::check_arguments("google", true)).unwrap();
        let answer = crate::service_probe::check_answer("google", &routed).unwrap();
        assert!(!answer.hits.is_empty(), "{routed}");
        let mut moved = answer.hits.clone();
        moved[0].exit = "elsewhere".into();
        let held = client.call("route.check", json!({"routes": [answer.hits, moved]})).unwrap();
        assert_eq!(held["held"], json!([true, false]), "{routed}");
        let memory = api.memory_stats().unwrap();
        assert!(memory.rss > memory.heap_inuse && memory.heap_inuse > 0);
        let mut probes = Probes::new(&home);
        probes.connect(Core::Native(client.clone()));
        let shown = [&TARGETS[0], &TARGETS[1]];
        let begun = Instant::now();
        loop {
            probes.watch(true, true, &shown, &[]);
            probes.tick();
            if let Some(route) = client.take_route() {
                probes.route_changed(&route);
            }
            let view = probes.view(&[], &[]);
            if view.services[..2].iter().all(|s| s.phase == Phase::Failed || s.check.is_some()) && view.outbound.phase == Phase::Failed {
                assert!(view.outbound.ip.is_empty());
                assert!(view.services[2].check.is_none(), "an unseen service is not checked");
                break;
            }
            assert!(begun.elapsed() < Duration::from_secs(40), "{:?} {:?}", view.outbound.phase, view.services[..2].iter().map(|s| (s.phase, s.check.is_some())).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(guard);
        let _ = fs::remove_dir_all(home);
    }
    #[test]
    #[ignore = "requires the locally bundled FlClashCore.exe"]
    fn native_core_captures_short_requests_dns_and_accepts_config_updates() {
        let home = std::env::temp_dir().join(format!(
            "flclash-event-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&home).unwrap();
        let controller = TcpListener::bind("127.0.0.1:0").unwrap();
        let control = controller.local_addr().unwrap();
        let mixed = TcpListener::bind("127.0.0.1:0").unwrap();
        let mixed_port = mixed.local_addr().unwrap().port();
        let dns_port = UdpSocket::bind("127.0.0.1:0").unwrap();
        let dns_addr = dns_port.local_addr().unwrap();
        let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        let config=format!("proxies: []\nproxy-groups:\n  - name: 选择\n    type: select\n    proxies: [DIRECT, REJECT]\nrules: ['MATCH,选择']\nmixed-port: {mixed_port}\nexternal-controller: {control}\nsecret: fixture-secret\nallow-lan: false\ndns:\n  enable: true\n  listen: {dns_addr}\n  enhanced-mode: normal\n  use-hosts: false\n  use-system-hosts: false\n  nameserver: ['tcp://{upstream_addr}']\n");
        let runtime = home.join("runtime.yaml");
        fs::write(&runtime, &config).unwrap();
        drop(controller);
        drop(mixed);
        drop(dns_port);
        let Host {
            child,
            client,
            events,
        } = start(
            &bundled().expect("event core"),
            &home,
            &runtime,
            &format!("http://{control}"),
            "fixture-secret",
            json!({}),
            crate::delay::TIMEOUT,
            false,
        )
        .unwrap();
        struct Guard(CoreChild);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let _guard = Guard(child);
        let api = crate::api::Api::new(&format!("http://{control}"), "fixture-secret")
            .unwrap()
            .with_events(client.clone());
        let ready = Instant::now();
        while api.get(&["version"]).is_err() {
            assert!(ready.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(50));
        }
        client.call("log.start", Value::Null).unwrap();
        api.patch(json!({"log-level":"warning"})).unwrap();
        assert_eq!(api.get(&["configs"]).unwrap()["log-level"], "warning");
        api.patch(json!({"log-level":"info"})).unwrap();
        api.select("选择", "DIRECT").unwrap();
        // Keep one real proxied request open: reset must retain it, closeAll
        // must close it. Every endpoint belongs to this isolated fixture.
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let held_address = held.local_addr().unwrap();
        let (accepted, waiting) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let hold_server = std::thread::spawn(move || {
            let (mut socket, _) = held.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0; 2048];
            let _ = socket.read(&mut request);
            let _ = accepted.send(());
            let _ = released.recv_timeout(Duration::from_secs(5));
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        let hold_client = std::thread::spawn(move || {
            reqwest::blocking::Client::builder()
                .proxy(reqwest::Proxy::http(format!("http://127.0.0.1:{mixed_port}")).unwrap())
                .timeout(Duration::from_secs(6))
                .build()
                .unwrap()
                .get(format!("http://{held_address}/held"))
                .send()
                .is_ok_and(|response| response.status().is_success())
        });
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut observed_log = false;
        while Instant::now() < deadline {
            if client
                .take_logs()
                .iter()
                .any(|line| line.contains(&held_address.to_string()))
            {
                observed_log = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            observed_log,
            "native log.start must deliver proxied request logs"
        );
        client.call("log.stop", Value::Null).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        client.take_logs();
        let live = api.get(&["connections"]).unwrap();
        assert!(!live["connections"].as_array().unwrap().is_empty());
        api.after_selection(false).unwrap();
        assert!(!api.get(&["connections"]).unwrap()["connections"]
            .as_array()
            .unwrap()
            .is_empty());
        api.after_selection(true).unwrap();
        let deadline = Instant::now();
        while !api.get(&["connections"]).unwrap()["connections"]
            .as_array()
            .is_none_or(|items| items.is_empty())
        {
            assert!(deadline.elapsed() < Duration::from_secs(3));
        }
        assert!(!hold_client.join().unwrap());
        let _ = release.send(());
        hold_server.join().unwrap();
        api.set_probe_timeout(500).unwrap();
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = target.local_addr().unwrap();
        target.set_nonblocking(true).unwrap();
        let serving = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let server_running = serving.clone();
        // This is an isolated, synthetic HTTP origin. Retain protocol evidence
        // across the existing retry loop without logging user traffic or keys.
        let origin_counts = std::sync::Arc::new([
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
        ]);
        let server_counts = origin_counts.clone();
        let server = std::thread::spawn(move || {
            // Accept retries too: a startup/relay reset must not turn this fixture
            // into a permanently closed target and obscure the original failure.
            let deadline = Instant::now() + Duration::from_secs(15);
            while server_running.load(std::sync::atomic::Ordering::Relaxed)
                && Instant::now() < deadline
            {
                let (mut s, _) = match target.accept() {
                    Ok(v) => v,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(e) => panic!("local fixture accept: {e}"),
                };
                server_counts[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                // Windows may inherit the listener's nonblocking mode. A read
                // timeout does not switch the accepted stream back to blocking.
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_millis(250)))
                    .unwrap();
                let mut raw = Vec::new();
                while !raw.windows(4).any(|b| b == b"\r\n\r\n") {
                    let mut b = [0; 1024];
                    match s.read(&mut b) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => raw.extend_from_slice(&b[..n]),
                    }
                }
                if !raw.windows(4).any(|b| b == b"\r\n\r\n") {
                    continue;
                }
                server_counts[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-FlClash-RS-Test-Origin: native\r\nConnection: close\r\n\r\nok")
                    .unwrap();
                s.flush().unwrap();
                server_counts[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let _ = s.read_to_end(&mut Vec::new());
            }
        });
        let web = reqwest::blocking::Client::builder()
            .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}")).unwrap())
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let started = Instant::now();
        let mut last_status = None;
        let response = loop {
            match web
                .get(format!("http://{address}/short"))
                .send()
                .and_then(|mut r| {
                    if let Err(error) = r.error_for_status_ref() {
                        let status = r.status();
                        let marker = r.headers().contains_key("x-flclash-rs-test-origin");
                        let mut prefix = Vec::new();
                        let read = (&mut r).take(32).read_to_end(&mut prefix);
                        last_status = Some(format!("status={status}, native_marker={marker}, body_prefix={prefix:02x?}, read={read:?}"));
                        Err(error)
                    } else {
                        assert_eq!(r.headers()["x-flclash-rs-test-origin"], "native");
                        Ok(r)
                    }
                })
                .and_then(|r| r.text())
            {
                Ok(value) => break value,
                Err(error) => {
                    assert!(
                        started.elapsed() < Duration::from_secs(12),
                        "proxy request: {error}; last HTTP result={last_status:?}; origin accepted/headers/replies={:?}; core evidence: {}",
                        origin_counts.each_ref().map(|n| n.load(std::sync::atomic::Ordering::Relaxed)),
                        home.join("core.log").display()
                    );
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };
        eprintln!("isolated origin completed: previous HTTP result={last_status:?}; accepted/headers/replies={:?}", origin_counts.each_ref().map(|n| n.load(std::sync::atomic::Ordering::Relaxed)));
        assert_eq!(response, "ok");
        drop(web);
        serving.store(false, std::sync::atomic::Ordering::Relaxed);
        server.join().unwrap();
        let dns_server = std::thread::spawn(move || {
            let (mut stream, _) = upstream.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut length = [0; 2];
            stream.read_exact(&mut length).unwrap();
            let n = u16::from_be_bytes(length) as usize;
            let mut buf = vec![0; n];
            stream.read_exact(&mut buf).unwrap();
            let mut end = 12;
            while end < n && buf[end] != 0 {
                end += 1 + buf[end] as usize;
            }
            end += 5;
            let mut reply = buf[..end].to_vec();
            reply[2..4].copy_from_slice(&[0x81, 0x80]);
            reply[6..8].copy_from_slice(&[0, 1]);
            reply[8..12].fill(0);
            reply.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 30, 0, 4, 192, 0, 2, 7]);
            stream
                .write_all(&(reply.len() as u16).to_be_bytes())
                .unwrap();
            stream.write_all(&reply).unwrap();
            stream.flush().unwrap();
            std::thread::sleep(Duration::from_millis(100));
        });
        let result: Value = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
            .get(format!("http://{control}/dns/query"))
            .bearer_auth("fixture-secret")
            .query(&[("name", "event.invalid"), ("type", "A")])
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .unwrap();
        assert!(result.to_string().contains("192.0.2.7"));
        dns_server.join().unwrap();
        let mut history = crate::history::History::default();
        let deadline = Instant::now();
        while history.request_total == 0 || history.dns_total == 0 {
            if let Ok(event) = events.recv_timeout(Duration::from_millis(100)) {
                history.event(&event.kind, &event.data);
            }
            assert!(
                deadline.elapsed() < Duration::from_secs(5),
                "missing request/DNS events"
            );
        }
        assert!(!history.rows(false, "127.0.0.1", "TCP").is_empty());
        let raw = history.request_records();
        assert!(!raw.is_empty());
        assert!(raw
            .iter()
            .any(|r| crate::request_view::search_matches(&r.data, "127.0.0.1 tcp")));
        assert!(!history.rows(true, "event.invalid", "A").is_empty());
        let dns_count = history.dns_total;
        api.clear_dns_cache().unwrap();
        assert_eq!(history.dns_total, dns_count);
        assert!(!history.rows(true, "event.invalid", "A").is_empty());
        let deadline = Instant::now();
        while !api.get(&["connections"]).unwrap()["connections"]
            .as_array()
            .is_none_or(|items| items.is_empty())
        {
            assert!(deadline.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(50));
        }
        let probe_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        probe_listener.set_nonblocking(true).unwrap();
        let probe_url = format!(
            "http://{}/generate_204",
            probe_listener.local_addr().unwrap()
        );
        let responder = std::thread::spawn(move || -> Result<usize, String> {
            let deadline = Instant::now() + Duration::from_secs(3);
            let (mut socket, _) = loop {
                match probe_listener.accept() {
                    Ok(connection) => break connection,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => return Err(format!("probe origin accept: {error}")),
                }
            };
            socket
                .set_nonblocking(false)
                .map_err(|error| error.to_string())?;
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .map_err(|error| error.to_string())?;
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|p| p == b"\r\n\r\n") {
                let n = socket.read(&mut chunk).map_err(|error| {
                    format!("probe origin read after {} bytes: {error}", request.len())
                })?;
                if n == 0 || request.len() >= 8192 {
                    return Err(format!(
                        "probe origin incomplete/oversize headers: {} bytes",
                        request.len()
                    ));
                }
                request.extend_from_slice(&chunk[..n]);
            }
            std::thread::sleep(Duration::from_millis(30));
            socket
                .write_all(
                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .map_err(|error| format!("probe origin reply: {error}"))?;
            Ok(request.len())
        });
        let probe_value = api.probe("DIRECT", &probe_url, 1000).unwrap();
        let probe_origin = responder.join().unwrap();
        assert!(
            probe_value.is_some_and(|v| v > 0),
            "native probe value: {probe_value:?}; origin: {probe_origin:?}"
        );
        assert!(probe_origin.is_ok(), "probe origin: {probe_origin:?}");
        let started = Instant::now();
        loop {
            let samples = client.take_delays();
            if samples
                .iter()
                .any(|v| v["name"] == "DIRECT" && v["url"] == probe_url)
            {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "native delay hook must reach its separate buffer"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let all_traffic = api.traffic(false).unwrap().unwrap();
        let proxy_traffic = api.traffic(true).unwrap().unwrap();
        assert!(
            all_traffic[2] > 0,
            "direct requests must contribute to all-traffic totals"
        );
        assert_eq!(
            proxy_traffic[2], 0,
            "DIRECT traffic must not be counted as proxy traffic"
        );
        // The short connection has already disappeared from the active snapshot, but remains in history.
        assert!(history.request_total > 0);
        assert!(!history.rows(false, "", "全部").is_empty());
        api.request(
            reqwest::Method::PUT,
            &["configs"],
            Some(json!({"payload":format!("{config}\nlog-level: error\n")})),
        )
        .unwrap();
        let deadline = Instant::now();
        let current = loop {
            if let Ok(config) = api.get(&["configs"]) {
                break config;
            }
            assert!(deadline.elapsed() < Duration::from_secs(5));
        };
        assert_eq!(current["log-level"], "error");
        assert!(api
            .request(
                reqwest::Method::PUT,
                &["configs"],
                Some(json!({"payload":"proxies: []\nrules: ['INVALID-RULE,value,DIRECT']\n"}))
            )
            .is_err());
        let deadline = Instant::now();
        let restored = loop {
            if let Ok(value) = api.get(&["configs"]) {
                break value;
            }
            assert!(deadline.elapsed() < Duration::from_secs(5));
        };
        assert_eq!(restored["log-level"], "error");
        let old = std::collections::HashMap::from([("选择".into(), "REJECT".into())]);
        let next = std::collections::HashMap::from([
            ("选择".into(), "DIRECT".into()),
            ("removed-group".into(), "removed-node".into()),
        ]);
        api.select("选择", "REJECT").unwrap();
        api.reload_profile(
            "proxies: []\nrules: ['INVALID-RULE,value,DIRECT']\n",
            &next,
            &old,
        )
        .unwrap_err();
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["选择"]["now"],
            "REJECT"
        );
        api.reload_profile(&config, &next, &old).unwrap();
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["选择"]["now"],
            "DIRECT"
        );
        let auto_config = config.replace("rules:", "  - name: auto\n    type: url-test\n    proxies: [DIRECT, REJECT]\n    url: http://127.0.0.1:9/\n    interval: 3600\n    lazy: true\nrules:");
        let forced = std::collections::HashMap::from([("auto".into(), "REJECT".into())]);
        api.reload_profile(&auto_config, &forced, &next).unwrap();
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["auto"]["fixed"],
            "REJECT"
        );
        api.select("auto", "").unwrap();
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["auto"]["fixed"],
            ""
        );
        assert!(api.get(&["proxies"]).unwrap()["proxies"]
            .get("选择")
            .is_some());
        assert_eq!(client.dropped(), 0);
        assert!(
            client.take_logs().is_empty(),
            "log.stop must prevent logs from later fixture traffic"
        );
    }
}

#[cfg(test)]
mod log_inbox_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn log_flood_retains_bounded_recent_lines_and_ignores_malformed_data() {
        let mut inbox = LogInbox::default();
        for n in 0..600 {
            inbox.offer(&json!({"LogLevel":"info", "Payload":n.to_string()}));
        }
        let lines = inbox.take();
        assert_eq!(lines.len(), 256);
        assert_eq!(lines[0], "[info] 344");
        assert_eq!(lines[255], "[info] 599");
        assert!(inbox.take().is_empty());
        inbox.offer(&json!({"Payload":12}));
        assert!(inbox.take().is_empty());
        inbox.offer(&json!({"LogLevel":"debug", "Payload":"中".repeat(20000)}));
        let line = inbox.take().pop().unwrap();
        assert_eq!(line.chars().count(), 2048);
        assert!(line.starts_with("[debug] "));
    }
}
