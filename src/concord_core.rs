//! A Concord core on a private pipe: JSON-RPC 2.0 in little-endian length frames
//! (concord crates/rpc, upstream v0.9.6 lib/core/api/core_client.dart and
//! lib/core/desktop/launcher.dart).
//!
//! This program listens and starts `core <pipe>`, handing the core its session
//! token on stdin; the core dials, both prove the token (concord_ipc), then the
//! session opens with `core.hello` and `core.init`. A stream call answers
//! `{sub, snapshot}`; its events come as `$/event` notifications, one batch per
//! credit given back with `$/credit`, and `$/cancel` on the call's id ends it.
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

use serde_json::{json, Value};

pub use crate::event_core::CallError;

/// HelloParams.protocol; v0.9.6 speaks protocol 1 only.
pub const PROTOCOL: u32 = 1;

/// One stream's batch, or the end of it.
#[derive(Debug, Clone, PartialEq)]
pub enum WatchEvent {
    Batch { seq: u64, data: Vec<Value>, dropped: u64 },
    /// The core lost events it could not hold: reopen the stream for a fresh snapshot.
    Resync,
}

/// What one frame from the core means.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    Response { id: u64, outcome: Result<Value, CallError> },
    Event { sub: u64, event: WatchEvent },
    Ignored,
}

pub fn request(id: u64, method: &str, params: &Value) -> Vec<u8> {
    let message = if params.is_null() {
        json!({"jsonrpc":"2.0","id":id,"method":method})
    } else {
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
    };
    serde_json::to_vec(&message).unwrap_or_default()
}

pub fn notification(method: &str, params: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"jsonrpc":"2.0","method":method,"params":params})).unwrap_or_default()
}

pub fn credit(sub: u64, n: u64) -> Vec<u8> {
    notification("$/credit", json!({"sub":sub,"n":n}))
}

pub fn cancel(id: u64) -> Vec<u8> {
    notification("$/cancel", json!({"id":id}))
}

/// The error object's `data.kind` is the stable code (concord_proto ErrorData);
/// the numeric JSON-RPC code is the fallback.
fn error_of(error: &Value) -> CallError {
    let code = error["data"]["kind"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| error["code"].as_i64().map(|code| code.to_string()))
        .unwrap_or_else(|| "core_error".into());
    let code = if code == "unsupported_method" || error["code"] == -32601 {
        CallError::NOT_IMPLEMENTED.to_owned()
    } else {
        code
    };
    CallError::new(code, error["message"].as_str().unwrap_or("调用失败"))
}

pub fn parse(frame: &[u8]) -> Incoming {
    let Ok(message) = serde_json::from_slice::<Value>(frame) else {
        return Incoming::Ignored;
    };
    if let Some(method) = message["method"].as_str() {
        if method != "$/event" {
            return Incoming::Ignored;
        }
        let params = &message["params"];
        let (Some(sub), Some(seq)) = (params["sub"].as_u64(), params["seq"].as_u64()) else {
            return Incoming::Ignored;
        };
        let event = if params["resync"] == true {
            WatchEvent::Resync
        } else {
            WatchEvent::Batch {
                seq,
                data: params["data"].as_array().cloned().unwrap_or_default(),
                dropped: params["dropped"].as_u64().unwrap_or(0),
            }
        };
        return Incoming::Event { sub, event };
    }
    let Some(id) = message["id"].as_u64() else {
        return Incoming::Ignored;
    };
    let outcome = match message.get("error") {
        Some(error) if !error.is_null() => Err(error_of(error)),
        _ => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
    };
    Incoming::Response { id, outcome }
}

/// Where the reader sends what it read: calls wait on one-shot channels, each
/// stream on a bounded channel as deep as the credit it was given.
#[derive(Default)]
pub struct Routes {
    calls: HashMap<u64, SyncSender<Result<Value, CallError>>>,
    streams: HashMap<u64, SyncSender<WatchEvent>>,
}

impl Routes {
    pub fn expect(&mut self, id: u64) -> Receiver<Result<Value, CallError>> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.calls.insert(id, tx);
        rx
    }

    pub fn forget(&mut self, id: u64) {
        self.calls.remove(&id);
    }

    pub fn subscribe(&mut self, sub: u64, depth: usize) -> Receiver<WatchEvent> {
        let (tx, rx) = mpsc::sync_channel(depth.max(1));
        self.streams.insert(sub, tx);
        rx
    }

    pub fn unsubscribe(&mut self, sub: u64) {
        self.streams.remove(&sub);
    }

    /// A batch beyond the credit given is a core fault; it is dropped, not queued.
    pub fn deliver(&mut self, incoming: Incoming) {
        match incoming {
            Incoming::Response { id, outcome } => {
                if let Some(tx) = self.calls.remove(&id) {
                    let _ = tx.try_send(outcome);
                }
            }
            Incoming::Event { sub, event } => {
                let resync = event == WatchEvent::Resync;
                if let Some(tx) = self.streams.get(&sub) {
                    if let Err(TrySendError::Disconnected(_)) = tx.try_send(event) {
                        self.streams.remove(&sub);
                    }
                }
                if resync {
                    self.streams.remove(&sub);
                }
            }
            Incoming::Ignored => {}
        }
    }

    /// The pipe broke: every waiting call fails and every stream ends.
    pub fn close(&mut self, reason: &str) {
        for (_, tx) in self.calls.drain() {
            let _ = tx.try_send(Err(CallError::ipc(reason)));
        }
        self.streams.clear();
    }
}

#[cfg(windows)]
pub use windows::{Core, Subscription};

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::event_core::CoreChild;
    use anyhow::{bail, Context, Result};
    use std::{
        fs,
        io::{self, Read, Write},
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        path::Path,
        process::{Child, Command, Stdio},
        sync::{
            atomic::{AtomicBool, AtomicU64, Ordering},
            Arc, Mutex,
        },
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{LocalFree, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, INVALID_HANDLE_VALUE},
        Security::{Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES},
        Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS},
    };

    /// Limits.maxMessage the core reports is larger; 16 MiB bounds what we hold.
    const MAX_FRAME: usize = 16 * 1024 * 1024;
    const CALL_TIMEOUT: Duration = Duration::from_secs(60);
    const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

    /// A non-blocking pipe read and written by polling, so a read waiting in one
    /// thread never holds up a write from another.
    struct Pipe {
        handle: OwnedHandle,
        deadline: Option<Instant>,
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            loop {
                let mut size = 0;
                let ok = unsafe {
                    ReadFile(self.handle.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, &mut size, std::ptr::null_mut())
                };
                if ok != 0 && size > 0 {
                    return Ok(size as usize);
                }
                if ok == 0 {
                    let error = io::Error::last_os_error();
                    if error.raw_os_error() != Some(ERROR_NO_DATA as i32) {
                        return Err(error);
                    }
                }
                if self.deadline.is_some_and(|deadline| Instant::now() > deadline) {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "pipe read timed out"));
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            write_all(&self.handle, buf)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn write_all(handle: &OwnedHandle, bytes: &[u8]) -> io::Result<()> {
        let started = Instant::now();
        let mut offset = 0;
        while offset < bytes.len() {
            let mut written = 0;
            let ok = unsafe {
                WriteFile(handle.as_raw_handle(), bytes[offset..].as_ptr(), (bytes.len() - offset) as u32, &mut written, std::ptr::null_mut())
            };
            if ok == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_NO_DATA as i32) {
                    return Err(error);
                }
            }
            offset += written as usize;
            if started.elapsed() > Duration::from_secs(5) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "pipe write timed out"));
            }
            if written == 0 {
                thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }

    struct Inner {
        pipe: OwnedHandle,
        write: Mutex<()>,
        routes: Mutex<Routes>,
        next_id: AtomicU64,
        quit: AtomicBool,
    }

    impl Inner {
        fn send(&self, body: &[u8]) -> std::result::Result<(), CallError> {
            if body.len() > MAX_FRAME {
                return Err(CallError::ipc("内核调用超过 16 MiB"));
            }
            let mut frame = (body.len() as u32).to_le_bytes().to_vec();
            frame.extend_from_slice(body);
            let _lock = self.write.lock().map_err(|_| CallError::ipc("IPC 写锁异常"))?;
            write_all(&self.pipe, &frame).map_err(|error| CallError::ipc(error.to_string()))
        }

        fn begin(&self, method: &str, params: &Value) -> std::result::Result<(u64, Receiver<std::result::Result<Value, CallError>>), CallError> {
            if self.quit.load(Ordering::Relaxed) {
                return Err(CallError::ipc("Concord 内核已断开"));
            }
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let rx = self.routes.lock().map_err(|_| CallError::ipc("IPC 锁异常"))?.expect(id);
            if let Err(error) = self.send(&request(id, method, params)) {
                self.routes.lock().unwrap().forget(id);
                return Err(error);
            }
            Ok((id, rx))
        }

        fn wait(&self, id: u64, rx: Receiver<std::result::Result<Value, CallError>>, timeout: Duration, method: &str) -> std::result::Result<Value, CallError> {
            match rx.recv_timeout(timeout) {
                Ok(outcome) => outcome,
                Err(_) => {
                    self.routes.lock().unwrap().forget(id);
                    let _ = self.send(&cancel(id));
                    Err(CallError::ipc(format!("Concord 内核调用 {method} 超时或连接中断")))
                }
            }
        }
    }

    /// One open stream. Each batch taken gives one credit back; dropping it unsubscribes.
    pub struct Subscription {
        inner: Arc<Inner>,
        id: u64,
        sub: u64,
        pub snapshot: Value,
        events: Receiver<WatchEvent>,
    }

    impl Subscription {
        pub fn try_next(&self) -> Option<WatchEvent> {
            let event = self.events.try_recv().ok()?;
            if matches!(event, WatchEvent::Batch { .. }) {
                let _ = self.inner.send(&credit(self.sub, 1));
            }
            Some(event)
        }

        pub fn next_timeout(&self, timeout: Duration) -> Option<WatchEvent> {
            let event = self.events.recv_timeout(timeout).ok()?;
            if matches!(event, WatchEvent::Batch { .. }) {
                let _ = self.inner.send(&credit(self.sub, 1));
            }
            Some(event)
        }
    }

    impl Drop for Subscription {
        fn drop(&mut self) {
            if let Ok(mut routes) = self.inner.routes.lock() {
                routes.unsubscribe(self.sub);
            }
            let _ = self.inner.send(&cancel(self.id));
        }
    }

    pub struct Core {
        /// The process `start` launched; `launch` hands it to its caller instead.
        child: Option<Child>,
        inner: Arc<Inner>,
        reader: Option<thread::JoinHandle<()>>,
        pub hello: Value,
    }

    impl Core {
        /// launcher.dart DirectCoreLauncher: `core <address>`, the token on stdin,
        /// stderr kept in `core.log`; then hello and init as rpc_core_api.dart does.
        /// The core's process stays with the returned core.
        pub fn start(executable: &Path, home: &Path) -> Result<Self> {
            let (mut core, child) = Self::launch(executable, home, false)?;
            if let CoreChild::Direct(child) = child {
                core.child = Some(child);
            }
            Ok(core)
        }

        /// The core and its process for a host that manages it: started by this
        /// program, or with system rights by the helper service when
        /// `through_helper` (HelperLauncher, which hands the token over stdin
        /// itself); a helper refusal before it spawned anything falls back to a
        /// direct start as FallbackCoreLauncher does.
        pub fn launch(executable: &Path, home: &Path, through_helper: bool) -> Result<(Self, CoreChild)> {
            let token = crate::credentials::random_secret()?[..crate::concord_ipc::TOKEN_LEN].to_string();
            // The helper starts only cores dialing \\.\pipe\FlClashRS-<session>.
            let name = format!(r"\\.\pipe\FlClashRS-{token}");
            let pipe = create_pipe(&name)?;
            fs::create_dir_all(home)?;
            let direct = || -> Result<CoreChild> {
                let log = fs::OpenOptions::new().create(true).append(true).open(home.join("core.log"))?;
                let mut child = Command::new(executable)
                    .arg(&name)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::from(log))
                    .creation_flags(0x08000000)
                    .spawn()
                    .map_err(|error| crate::launch_policy::explain(error, executable, "无法启动 Concord 内核"))?;
                let mut stdin = child.stdin.take().context("内核没有标准输入")?;
                // A core that exited before reading it is reported by its exit.
                let _ = writeln!(stdin, "{token}");
                Ok(CoreChild::Direct(child))
            };
            let mut child = if through_helper {
                match crate::helper_client::start(&name, &token) {
                    Ok(pid) => CoreChild::Helper { pid, session: token.clone(), exited: false },
                    Err(error) => {
                        let _ = crate::helper_client::stop(&token);
                        if !error.before_spawn() {
                            return Err(error.into());
                        }
                        direct()?
                    }
                }
            } else {
                direct()?
            };
            let opened = (|| -> Result<(Arc<Inner>, thread::JoinHandle<()>)> {
                let started = Instant::now();
                loop {
                    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) } != 0 {
                        break;
                    }
                    let error = io::Error::last_os_error();
                    if error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
                        break;
                    }
                    if error.raw_os_error() != Some(ERROR_PIPE_LISTENING as i32) {
                        return Err(error.into());
                    }
                    if child.try_wait()?.is_some() {
                        bail!("Concord 内核在连接管道前退出，请检查 core.log");
                    }
                    if started.elapsed() > CONNECT_TIMEOUT {
                        bail!("Concord 内核连接管道超时");
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                let mut io = Pipe { handle: pipe, deadline: Some(Instant::now() + crate::concord_ipc::HANDSHAKE_TIMEOUT) };
                crate::concord_ipc::respond(&mut io, &token)?;
                let inner = Arc::new(Inner {
                    pipe: io.handle,
                    write: Mutex::new(()),
                    routes: Mutex::new(Routes::default()),
                    next_id: AtomicU64::new(1),
                    quit: AtomicBool::new(false),
                });
                let read = inner.clone();
                let reader = thread::Builder::new().name("concord-core".into()).spawn(move || reader(read))?;
                Ok((inner, reader))
            })();
            let (inner, reader) = match opened {
                Ok(opened) => opened,
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            };
            let mut core = Core { child: None, inner, reader: Some(reader), hello: Value::Null };
            let hello = core.call(
                "core.hello",
                json!({"protocol":{"min":PROTOCOL,"max":PROTOCOL},"client":{"name":"flclash-rs","version":env!("CARGO_PKG_VERSION")}}),
            );
            let init = hello.and_then(|hello| {
                core.hello = hello;
                core.call("core.init", json!({"home":home}))
            });
            if let Err(error) = init {
                drop(core);
                let _ = child.kill();
                let _ = child.wait();
                bail!("Concord 内核初始化失败：{}", error.message);
            }
            Ok((core, child))
        }

        pub fn call(&self, method: &str, params: Value) -> std::result::Result<Value, CallError> {
            let (id, rx) = self.inner.begin(method, &params)?;
            self.inner.wait(id, rx, CALL_TIMEOUT, method)
        }

        /// Opens a stream with `depth` batches of credit; the caller takes them
        /// from the returned subscription, which gives each one back.
        pub fn watch(&self, method: &str, params: Value, depth: u64) -> std::result::Result<Subscription, CallError> {
            let mut params = if params.is_null() { json!({}) } else { params };
            params["credit"] = json!(0);
            let (id, rx) = self.inner.begin(method, &params)?;
            let opened = self.inner.wait(id, rx, CALL_TIMEOUT, method)?;
            let sub = opened["sub"].as_u64().ok_or_else(|| CallError::new("invalid_reply", format!("{method} 没有返回订阅号")))?;
            let events = self.inner.routes.lock().map_err(|_| CallError::ipc("IPC 锁异常"))?.subscribe(sub, depth as usize);
            let subscription = Subscription { inner: self.inner.clone(), id, sub, snapshot: opened["snapshot"].clone(), events };
            self.inner.send(&credit(sub, depth.max(1)))?;
            Ok(subscription)
        }

        pub fn alive(&mut self) -> bool {
            let running = self.child.as_mut().is_none_or(|child| matches!(child.try_wait(), Ok(None)));
            running && !self.inner.quit.load(Ordering::Relaxed)
        }
    }

    impl Drop for Core {
        fn drop(&mut self) {
            self.inner.quit.store(true, Ordering::Relaxed);
            if let Some(child) = self.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            if let Some(reader) = self.reader.take() {
                let _ = reader.join();
            }
        }
    }

    fn reader(inner: Arc<Inner>) {
        let mut io = Pipe { handle: inner.pipe.try_clone().expect("pipe handle"), deadline: None };
        let mut buffer = Vec::new();
        let mut chunk = vec![0u8; 65536];
        let reason = loop {
            if inner.quit.load(Ordering::Relaxed) {
                break "Concord 内核已断开";
            }
            let mut size = 0;
            let ok = unsafe { ReadFile(io.handle.as_raw_handle(), chunk.as_mut_ptr(), chunk.len() as u32, &mut size, std::ptr::null_mut()) };
            if ok == 0 {
                if io::Error::last_os_error().raw_os_error() == Some(ERROR_NO_DATA as i32) {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                break "Concord 内核的管道已关闭";
            }
            if size == 0 {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            buffer.extend_from_slice(&chunk[..size as usize]);
            let mut consumed = 0;
            let mut oversized = false;
            while buffer.len() - consumed >= 4 {
                let length = u32::from_le_bytes(buffer[consumed..consumed + 4].try_into().unwrap()) as usize;
                if length > MAX_FRAME {
                    oversized = true;
                    break;
                }
                if buffer.len() - consumed < length + 4 {
                    break;
                }
                let incoming = parse(&buffer[consumed + 4..consumed + 4 + length]);
                consumed += length + 4;
                if let Ok(mut routes) = inner.routes.lock() {
                    routes.deliver(incoming);
                }
            }
            if oversized {
                break "Concord 内核发来超过 16 MiB 的消息";
            }
            buffer.drain(..consumed);
            let _ = &mut io;
        };
        inner.quit.store(true, Ordering::Relaxed);
        if let Ok(mut routes) = inner.routes.lock() {
            routes.close(reason);
        }
    }

    /// The pipe only its creator and SYSTEM may open, one instance, local clients only.
    fn create_pipe(name: &str) -> Result<OwnedHandle> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let sddl: Vec<u16> = "D:P(A;;GA;;;SY)(A;;GA;;;OW)".encode_utf16().chain(Some(0)).collect();
        let mut descriptor = std::ptr::null_mut();
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error().into());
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
            return Err(io::Error::last_os_error().into());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_json_rpc_2() {
        let body: Value = serde_json::from_slice(&request(7, "core.init", &json!({"home":"h"}))).unwrap();
        assert_eq!(body, json!({"jsonrpc":"2.0","id":7,"method":"core.init","params":{"home":"h"}}));
        let body: Value = serde_json::from_slice(&request(8, "engine.start", &Value::Null)).unwrap();
        assert_eq!(body, json!({"jsonrpc":"2.0","id":8,"method":"engine.start"}));
        let body: Value = serde_json::from_slice(&credit(3, 2)).unwrap();
        assert_eq!(body, json!({"jsonrpc":"2.0","method":"$/credit","params":{"sub":3,"n":2}}));
    }

    #[test]
    fn responses_errors_and_events_are_told_apart() {
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":4,"result":{"ok":true}}"#),
            Incoming::Response { id: 4, outcome: Ok(json!({"ok":true})) }
        );
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":5,"error":{"code":-32601,"message":"no","data":{"kind":"unsupported_method"}}}"#),
            Incoming::Response { id: 5, outcome: Err(CallError::new(CallError::NOT_IMPLEMENTED, "no")) }
        );
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":6,"error":{"code":-32000,"message":"bad","data":{"kind":"invalid_config"}}}"#),
            Incoming::Response { id: 6, outcome: Err(CallError::new("invalid_config", "bad")) }
        );
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","method":"$/event","params":{"sub":2,"seq":1,"data":[{"a":1}],"dropped":3}}"#),
            Incoming::Event { sub: 2, event: WatchEvent::Batch { seq: 1, data: vec![json!({"a":1})], dropped: 3 } }
        );
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","method":"$/event","params":{"sub":2,"seq":9,"resync":true}}"#),
            Incoming::Event { sub: 2, event: WatchEvent::Resync }
        );
        assert_eq!(parse(b"not json"), Incoming::Ignored);
    }

    #[test]
    fn routes_deliver_once_and_close_everything() {
        let mut routes = Routes::default();
        let call = routes.expect(1);
        let stream = routes.subscribe(9, 1);
        routes.deliver(parse(br#"{"jsonrpc":"2.0","method":"$/event","params":{"sub":9,"seq":1,"data":[]}}"#));
        // Beyond the credit given: dropped, not queued.
        routes.deliver(parse(br#"{"jsonrpc":"2.0","method":"$/event","params":{"sub":9,"seq":2,"data":[]}}"#));
        assert!(matches!(stream.try_recv(), Ok(WatchEvent::Batch { seq: 1, .. })));
        assert!(stream.try_recv().is_err());
        routes.close("gone");
        assert_eq!(call.recv().unwrap(), Err(CallError::ipc("gone")));
        assert!(stream.recv().is_err());
    }

    /// A real core: set FLCLASH_RS_CONCORD to the built FlClashCore.exe.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn a_real_core_says_hello_and_streams() {
        let Some(executable) = std::env::var_os("FLCLASH_RS_CONCORD") else {
            eprintln!("FLCLASH_RS_CONCORD is not set");
            return;
        };
        let home = std::env::temp_dir().join(format!("flclash-rs-concord-{}", std::process::id()));
        let core = Core::start(std::path::Path::new(&executable), &home).unwrap();
        assert_eq!(core.hello["protocol"], PROTOCOL);
        assert_eq!(core.hello["server"]["implementation"], "concord");
        // engine.state is a stream: its snapshot says core.init has run.
        let state = core.watch("engine.state", Value::Null, 1).unwrap();
        assert_eq!(state.snapshot["state"], "initialized", "{}", state.snapshot);
        drop(state);
        assert!(core.call("no.such", Value::Null).unwrap_err().not_implemented());
        let logs = core.watch("log.watch", json!({}), 4).unwrap();
        drop(logs);
        drop(core);
        let _ = std::fs::remove_dir_all(home);
    }
}
