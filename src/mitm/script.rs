//! Module scripts on the requests the MITM proxy handles: `http-request` and
//! `http-response` scripts with the Surge script API (`$request`,
//! `$response`, `$done`, `$argument`, `$script`, `$environment`,
//! `$persistentStore`, `$httpClient`, `$notification`, `console`, timers).
//! Upstream runs these in a core that is not in its public source; this is
//! our own runtime on the QuickJS the profile scripts already use. Each run
//! gets a fresh context, a memory ceiling and the line's timeout.
use rquickjs::function::Opt;
use rquickjs::{ArrayBuffer, CatchResultExt, Context, Ctx, Function, Object, Runtime, TypedArray, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Upstream's desktop `script-memory`, here the heap cap of each run.
fn memory_limit() -> usize {
    super::limit(super::Platform::Desktop, "script-memory") as usize
}

/// Upstream's desktop `script-concurrency`: scripts running at once; the rest wait for a slot.
fn slots() -> usize {
    super::limit(super::Platform::Desktop, "script-concurrency") as usize
}
const STORE_VALUE_LIMIT: usize = 1024 * 1024;
const STORE_TOTAL_LIMIT: usize = 16 * 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const LOG_LIMIT: usize = 200;

const PRELUDE: &str = r#"(() => {
  const timers = [];
  let seq = 0;
  const add = (f, ms, a, every) => {
    const id = ++seq;
    timers.push({ id, at: Date.now() + (Number(ms) || 0), f, a, every });
    return id;
  };
  globalThis.setTimeout = (f, ms, ...a) => add(f, ms, a, 0);
  globalThis.setInterval = (f, ms, ...a) => add(f, ms, a, Math.max(1, Number(ms) || 0));
  globalThis.clearTimeout = globalThis.clearInterval = (id) => {
    const i = timers.findIndex((t) => t.id === id);
    if (i >= 0) timers.splice(i, 1);
  };
  globalThis.__next = () => (timers.length ? Math.max(0, Math.min(...timers.map((t) => t.at)) - Date.now()) : -1);
  globalThis.__tick = () => {
    const now = Date.now();
    for (const t of timers.filter((t) => t.at <= now).sort((a, b) => a.at - b.at)) {
      const i = timers.indexOf(t);
      if (i < 0) continue;
      timers.splice(i, 1);
      if (t.every) { t.at = now + t.every; timers.push(t); }
      if (typeof t.f === 'function') t.f(...t.a);
    }
  };
  globalThis.__finished = false;
  globalThis.$done = (v) => {
    if (!globalThis.__finished) {
      globalThis.__finished = true;
      globalThis.__result = v === undefined || v === null ? {} : v;
    }
  };
  const pending = {};
  const send = (method) => (options, callback) => {
    const o = typeof options === 'string' ? { url: options } : options || {};
    const bytes = o.body instanceof Uint8Array ? o.body : o.body instanceof ArrayBuffer ? new Uint8Array(o.body) : undefined;
    const body = bytes || o.body == null ? null : typeof o.body === 'string' ? o.body : JSON.stringify(o.body);
    const id = __http(method, JSON.stringify({
      url: String(o.url || ''), headers: o.headers || {}, body,
      timeout: Number(o.timeout) || 0, binary: !!o['binary-mode'],
    }), bytes);
    pending[id] = callback;
  };
  globalThis.$httpClient = {};
  for (const m of ['get', 'post', 'put', 'delete', 'head', 'options', 'patch']) $httpClient[m] = send(m.toUpperCase());
  globalThis.__httpDone = (id, error, response, data) => {
    const callback = pending[id];
    delete pending[id];
    if (typeof callback === 'function') callback(error, response, data);
  };
  globalThis.$notification = {
    post: (...a) => console.log('[通知] ' + a.filter((x) => x != null && x !== '').map(String).join(' | ')),
  };
  globalThis.$persistentStore = {
    read: (key) => __storeRead(key == null || key === '' ? $script.name : String(key)) ?? null,
    write: (value, key) => __storeWrite(key == null || key === '' ? $script.name : String(key), value == null ? null : String(value)),
  };
})();"#;

/// What scripts share across runs: the saved values and the route out.
pub struct Env {
    /// mihomo's mixed port, so `$httpClient` follows the user's rules.
    upstream: Option<SocketAddr>,
    store_path: PathBuf,
    store: Mutex<Option<BTreeMap<String, String>>>,
    slots: (Mutex<usize>, Condvar),
}

impl Env {
    pub fn new(store_path: PathBuf, upstream: Option<SocketAddr>) -> Self {
        Self { upstream, store_path, store: Mutex::new(None), slots: (Mutex::new(0), Condvar::new()) }
    }

    fn with_store<T>(&self, f: impl FnOnce(&mut BTreeMap<String, String>) -> T) -> Option<T> {
        let mut guard = self.store.lock().ok()?;
        if guard.is_none() {
            let values = std::fs::read(&self.store_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            *guard = Some(values);
        }
        Some(f(guard.as_mut()?))
    }

    fn read(&self, key: &str) -> Option<String> {
        self.with_store(|values| values.get(key).cloned()).flatten()
    }

    fn write(&self, key: &str, value: Option<String>) -> bool {
        let saved = self.with_store(|values| {
            match value {
                Some(value) => {
                    let others: usize =
                        values.iter().filter(|(k, _)| k.as_str() != key).map(|(k, v)| k.len() + v.len()).sum();
                    if value.len() > STORE_VALUE_LIMIT || others + key.len() + value.len() > STORE_TOTAL_LIMIT {
                        return None;
                    }
                    values.insert(key.to_string(), value);
                }
                None => {
                    values.remove(key);
                }
            }
            serde_json::to_vec(values).ok()
        });
        let Some(Some(bytes)) = saved else { return false };
        if let Some(parent) = self.store_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let temporary = self.store_path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes).is_ok() && std::fs::rename(&temporary, &self.store_path).is_ok()
    }

    fn acquire(&self) -> Slot<'_> {
        let (count, ready) = &self.slots;
        let mut running = count.lock().unwrap_or_else(|e| e.into_inner());
        while *running >= slots() {
            running = ready.wait(running).unwrap_or_else(|e| e.into_inner());
        }
        *running += 1;
        Slot(self)
    }
}

struct Slot<'a>(&'a Env);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let (count, ready) = &self.0.slots;
        let mut running = count.lock().unwrap_or_else(|e| e.into_inner());
        *running = running.saturating_sub(1);
        ready.notify_one();
    }
}

/// A response's status, headers and body, when it was held.
pub type Response<'a> = (u16, &'a [(String, String)], Option<&'a [u8]>);

/// One run: the script and what it sees.
pub struct Input<'a> {
    pub name: &'a str,
    /// `http-request`, `http-response`, `cron`, `event` or `generic`.
    pub kind: &'a str,
    pub source: &'a str,
    pub argument: &'a str,
    pub timeout: Duration,
    pub binary: bool,
    pub method: &'a str,
    pub url: &'a str,
    pub request_headers: &'a [(String, String)],
    pub request_body: Option<&'a [u8]>,
    /// The response's status, headers and body, in the response phase.
    pub response: Option<Response<'a>>,
    /// The event an event script runs on, as `$event.name`.
    pub event: Option<&'a str>,
}

/// What a script gave `$done`, read as Surge reads it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub url: Option<String>,
    pub status: Option<u16>,
    pub headers: Option<Vec<(String, String)>>,
    pub body: Option<Vec<u8>>,
    /// A request script's own response, sent without the origin.
    pub response: Option<Box<Done>>,
}

#[derive(Debug, Default)]
pub struct Output {
    pub logs: Vec<String>,
    /// `None` when the script ended without calling `$done`.
    pub done: Option<Done>,
    /// What the script gave `$done`, as JSON; empty without `$done`.
    pub result: String,
    pub error: Option<String>,
}

struct HttpResult {
    id: u32,
    error: Option<String>,
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    binary: bool,
}

pub fn run(env: &Arc<Env>, input: &Input) -> Output {
    let _slot = env.acquire();
    let logs = Rc::new(RefCell::new(Vec::new()));
    let mut output = Output::default();
    match run_inner(env, input, logs.clone()) {
        Ok(Some((done, result))) => {
            output.done = Some(done);
            output.result = result;
        }
        Ok(None) => {}
        Err(error) => output.error = Some(error),
    }
    output.logs = logs.take();
    output
}

fn describe(error: rquickjs::CaughtError<'_>) -> String {
    match error {
        rquickjs::CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_else(|| exception.to_string());
            match exception.stack() {
                Some(stack) if !stack.trim().is_empty() => format!("{message}\n{}", stack.trim()),
                _ => message,
            }
        }
        other => other.to_string(),
    }
}

fn headers_object<'js>(ctx: &Ctx<'js>, headers: &[(String, String)]) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    let mut joined: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        match joined.iter_mut().find(|(n, _)| n == name) {
            Some((_, v)) => {
                v.push_str(", ");
                v.push_str(value);
            }
            None => joined.push((name.clone(), value.clone())),
        }
    }
    for (name, value) in joined {
        object.set(name, value)?;
    }
    Ok(object)
}

fn body_value<'js>(ctx: &Ctx<'js>, body: &[u8], binary: bool) -> rquickjs::Result<Value<'js>> {
    if binary {
        Ok(TypedArray::<u8>::new(ctx.clone(), body.to_vec())?.into_value())
    } else {
        Ok(rquickjs::String::from_str(ctx.clone(), &String::from_utf8_lossy(body))?.into_value())
    }
}

fn text_of<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> Option<String> {
    if let Some(s) = value.as_string() {
        return s.to_string().ok();
    }
    if let Some(n) = value.as_number() {
        return Some(if n.fract() == 0.0 { format!("{}", n as i64) } else { n.to_string() });
    }
    if let Some(b) = value.as_bool() {
        return Some(b.to_string());
    }
    ctx.json_stringify(value.clone()).ok().flatten().and_then(|s| s.to_string().ok())
}

fn bytes_of<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> Option<Vec<u8>> {
    if value.is_undefined() || value.is_null() {
        return None;
    }
    if let Some(s) = value.as_string() {
        return s.to_string().ok().map(String::into_bytes);
    }
    if let Ok(array) = TypedArray::<u8>::from_value(value.clone()) {
        return array.as_bytes().map(<[u8]>::to_vec);
    }
    if let Some(buffer) = ArrayBuffer::from_value(value.clone()) {
        return buffer.as_bytes().map(<[u8]>::to_vec);
    }
    text_of(ctx, value).map(String::into_bytes)
}

fn read_done<'js>(ctx: &Ctx<'js>, value: &Value<'js>, nested: bool) -> Done {
    let mut done = Done::default();
    let Some(object) = value.as_object() else { return done };
    let get = |key: &str| object.get::<_, Value>(key).ok().filter(|v| !v.is_undefined() && !v.is_null());
    done.url = get("url").and_then(|v| text_of(ctx, &v));
    done.status = get("status").and_then(|v| text_of(ctx, &v)).and_then(|s| {
        // Surge also takes a full status line such as "HTTP/1.1 200 OK".
        s.split_whitespace().find_map(|w| w.parse::<u16>().ok()).filter(|c| (100..600).contains(c))
    });
    if let Some(headers) = get("headers").and_then(|v| v.into_object()) {
        let mut list = Vec::new();
        for (name, value) in headers.props::<String, Value>().flatten() {
            if let Some(array) = value.as_array() {
                for item in array.iter::<Value>().flatten() {
                    if let Some(text) = text_of(ctx, &item) {
                        list.push((name.clone(), text));
                    }
                }
            } else if let Some(text) = text_of(ctx, &value) {
                list.push((name, text));
            }
        }
        done.headers = Some(list);
    }
    done.body = get("body").or_else(|| get("bodyBytes")).and_then(|v| bytes_of(ctx, &v));
    if !nested {
        done.response = get("response").map(|v| Box::new(read_done(ctx, &v, true)));
    }
    done
}

fn http_request(upstream: Option<SocketAddr>, method: &str, options: &str, bytes: Option<Vec<u8>>, limit: Duration) -> HttpResult {
    let mut result = HttpResult { id: 0, error: None, status: 0, headers: Vec::new(), body: Vec::new(), binary: false };
    let options: serde_json::Value = serde_json::from_str(options).unwrap_or_default();
    result.binary = options["binary"].as_bool().unwrap_or(false);
    type Answer = (u16, Vec<(String, String)>, Vec<u8>);
    let attempt = || -> anyhow::Result<Answer> {
        let url = options["url"].as_str().unwrap_or("");
        let seconds = options["timeout"].as_f64().filter(|s| *s > 0.0).map(Duration::from_secs_f64).unwrap_or(HTTP_TIMEOUT);
        let mut client = reqwest::blocking::Client::builder().timeout(seconds.min(limit)).redirect(reqwest::redirect::Policy::limited(10));
        if let Some(proxy) = upstream {
            client = client.proxy(reqwest::Proxy::all(format!("http://{proxy}"))?);
        }
        let mut request = client.build()?.request(reqwest::Method::from_bytes(method.as_bytes())?, url);
        if let Some(headers) = options["headers"].as_object() {
            for (name, value) in headers {
                let value = match value {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                request = request.header(name.as_str(), value);
            }
        }
        if let Some(bytes) = bytes {
            request = request.body(bytes);
        } else if let Some(body) = options["body"].as_str() {
            request = request.body(body.to_string());
        }
        let response = request.send()?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(n, v)| (n.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        Ok((status, headers, response.bytes()?.to_vec()))
    };
    match attempt() {
        Ok((status, headers, body)) => {
            result.status = status;
            result.headers = headers;
            result.body = body;
        }
        Err(error) => result.error = Some(error.to_string()),
    }
    result
}

fn run_inner(env: &Arc<Env>, input: &Input, logs: Rc<RefCell<Vec<String>>>) -> Result<Option<(Done, String)>, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(memory_limit());
    let deadline = Instant::now() + input.timeout;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let (sender, results) = mpsc::channel::<HttpResult>();
    let inflight = Rc::new(Cell::new(0usize));
    let upstream = env.upstream;
    context.with(|ctx| -> Result<Option<(Done, String)>, String> {
        let setup = || -> rquickjs::Result<()> {
            let globals = ctx.globals();
            let console = Object::new(ctx.clone())?;
            for level in ["log", "info", "warn", "error", "debug"] {
                let logs = logs.clone();
                console.set(
                    level,
                    Function::new(ctx.clone(), move |ctx, args| {
                        let line = log_line(ctx, args);
                        let mut logs = logs.borrow_mut();
                        if logs.len() < LOG_LIMIT {
                            logs.push(line);
                        }
                    })?,
                )?;
            }
            globals.set("console", console)?;
            let store = env.clone();
            globals.set("__storeRead", Function::new(ctx.clone(), move |key: String| store.read(&key))?)?;
            let store = env.clone();
            globals.set(
                "__storeWrite",
                Function::new(ctx.clone(), move |key: String, value: Option<String>| store.write(&key, value))?,
            )?;
            let sender = sender.clone();
            let counter = inflight.clone();
            let next_id = Cell::new(0u32);
            globals.set(
                "__http",
                Function::new(ctx.clone(), move |method: String, options: String, bytes: Opt<Value<'_>>| {
                    let id = next_id.get() + 1;
                    next_id.set(id);
                    counter.set(counter.get() + 1);
                    let bytes = bytes.0.and_then(|v| TypedArray::<u8>::from_value(v).ok()).and_then(|a| a.as_bytes().map(<[u8]>::to_vec));
                    let sender = sender.clone();
                    let limit = deadline.saturating_duration_since(Instant::now());
                    std::thread::Builder::new()
                        .name("mitm-script-http".into())
                        .spawn(move || {
                            let mut result = http_request(upstream, &method, &options, bytes, limit);
                            result.id = id;
                            let _ = sender.send(result);
                        })
                        .ok();
                    id
                })?,
            )?;
            let script = Object::new(ctx.clone())?;
            script.set("name", input.name)?;
            script.set("type", input.kind)?;
            script.set("startTime", chrono::Utc::now().timestamp_millis() as f64)?;
            globals.set("$script", script)?;
            globals.set("$argument", input.argument)?;
            let environment = Object::new(ctx.clone())?;
            environment.set("system", "Windows")?;
            environment.set("language", "zh-Hans")?;
            environment.set("flclash-rs-version", env!("CARGO_PKG_VERSION"))?;
            globals.set("$environment", environment)?;
            // Cron, event and generic scripts run on no request.
            if input.kind.starts_with("http-") {
                let request = Object::new(ctx.clone())?;
                request.set("url", input.url)?;
                request.set("method", input.method)?;
                request.set("headers", headers_object(&ctx, input.request_headers)?)?;
                if let Some(body) = input.request_body.filter(|_| input.response.is_none()) {
                    request.set("body", body_value(&ctx, body, input.binary)?)?;
                }
                globals.set("$request", request)?;
            }
            if let Some(name) = input.event {
                let event = Object::new(ctx.clone())?;
                event.set("name", name)?;
                globals.set("$event", event)?;
            }
            if let Some((status, headers, body)) = input.response {
                let response = Object::new(ctx.clone())?;
                response.set("status", status)?;
                response.set("headers", headers_object(&ctx, headers)?)?;
                if let Some(body) = body {
                    response.set("body", body_value(&ctx, body, input.binary)?)?;
                }
                globals.set("$response", response)?;
            }
            Ok(())
        };
        setup().catch(&ctx).map_err(describe)?;
        ctx.eval::<(), _>(PRELUDE).catch(&ctx).map_err(describe)?;
        ctx.eval::<(), _>(input.source.as_bytes()).catch(&ctx).map_err(describe)?;
        loop {
            while ctx.execute_pending_job() {}
            if Instant::now() >= deadline {
                return Err(format!("脚本超过 {} 秒未完成", input.timeout.as_secs()));
            }
            if ctx.globals().get::<_, bool>("__finished").unwrap_or(false) {
                break;
            }
            let next: f64 = ctx.eval("__next()").catch(&ctx).map_err(describe)?;
            if next < 0.0 && inflight.get() == 0 {
                break;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let wait = if next < 0.0 { left } else { Duration::from_millis(next as u64).min(left) };
            if inflight.get() > 0 {
                if let Ok(result) = results.recv_timeout(wait) {
                    inflight.set(inflight.get() - 1);
                    deliver(&ctx, result).catch(&ctx).map_err(describe)?;
                    continue;
                }
            } else {
                std::thread::sleep(wait);
            }
            ctx.eval::<(), _>("__tick()").catch(&ctx).map_err(describe)?;
        }
        if !ctx.globals().get::<_, bool>("__finished").unwrap_or(false) {
            return Ok(None);
        }
        let result: Value = ctx.globals().get("__result").map_err(|e| e.to_string())?;
        let text = text_of(&ctx, &result).unwrap_or_default();
        // A string is given as JSON, as `MitmScriptOutput.result` holds it.
        let text = if result.is_string() { serde_json::to_string(&text).unwrap_or_default() } else { text };
        Ok(Some((read_done(&ctx, &result, input.response.is_some()), text)))
    })
}

fn log_line<'js>(ctx: Ctx<'js>, args: rquickjs::function::Rest<Value<'js>>) -> String {
    args.iter().map(|v| text_of(&ctx, v).unwrap_or_default()).collect::<Vec<_>>().join(" ")
}

fn deliver<'js>(ctx: &Ctx<'js>, result: HttpResult) -> rquickjs::Result<()> {
    let done: Function = ctx.globals().get("__httpDone")?;
    let null = Value::new_null(ctx.clone());
    match result.error {
        Some(error) => done.call((result.id, error, null.clone(), null)),
        None => {
            let response = Object::new(ctx.clone())?;
            response.set("status", result.status)?;
            response.set("statusCode", result.status)?;
            response.set("headers", headers_object(ctx, &result.headers)?)?;
            let data = body_value(ctx, &result.body, result.binary)?;
            done.call((result.id, null, response, data))
        }
    }
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
