//! Cron, event and generic scripts: the module script lines that do not run
//! on requests. Upstream's private core runs these by name
//! (`mitm.runScript`, `mitmTaskName` in common/mitm_module.dart); this app
//! runs them itself with the same QuickJS runtime as request scripts
//! (`script.rs`), on the enabled modules' lines while decryption is on.
use super::script;
use chrono::{Datelike, Local, NaiveDateTime, Timelike};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// Surge's default for a script line without `timeout`.
const TASK_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    Cron(Cron),
    /// `network-changed`, `engine-started` or `profile-reloaded`.
    Event(String),
    /// Runs only when the user runs it.
    Generic,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub name: String,
    pub trigger: Trigger,
    pub timeout: Duration,
    pub path: PathBuf,
    pub argument: String,
}

impl Task {
    fn kind(&self) -> &'static str {
        match self.trigger {
            Trigger::Cron(_) => "cron",
            Trigger::Event(_) => "event",
            Trigger::Generic => "generic",
        }
    }
}

/// mitmTaskName: the name a cron, event or generic line runs by, its own name
/// or else its script file's name; `None` for any other line.
pub fn task_name(line: &str) -> Option<String> {
    let (name, kind, params) = super::module::script_entry(line.trim())?;
    if !matches!(kind.as_str(), "cron" | "event" | "generic") {
        return None;
    }
    let name = if name.is_empty() {
        let path = params.get("script-path").map(String::as_str).unwrap_or("");
        path.rsplit('/').next().unwrap_or("").to_string()
    } else {
        name
    };
    (!name.is_empty()).then_some(name)
}

/// A cron, event or generic line compiled; `Ok(None)` for request and
/// response scripts.
pub fn task(line: &str, resources: &Path) -> Result<Option<Task>, String> {
    let (_, kind, params) = super::module::script_entry(line).ok_or("无法读取脚本行")?;
    let trigger = match kind.as_str() {
        "cron" => Trigger::Cron(Cron::parse(params.get("cronexp").ok_or("缺少 cronexp")?)?),
        "event" => Trigger::Event(params.get("event-name").cloned().ok_or("缺少 event-name")?),
        "generic" => Trigger::Generic,
        _ => return Ok(None),
    };
    let name = task_name(line).ok_or("缺少脚本名称")?;
    let file = params.get("script-path").ok_or("缺少 script-path")?;
    if file.is_empty() || file.contains(['/', '\\']) || file.starts_with('.') {
        return Err("脚本文件无效".into());
    }
    Ok(Some(Task {
        name,
        trigger,
        timeout: params
            .get("timeout")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|s| *s > 0.0)
            .map(Duration::from_secs_f64)
            .unwrap_or(TASK_TIMEOUT),
        path: resources.join(file),
        argument: params.get("argument").cloned().unwrap_or_default(),
    }))
}

/// A cron expression: minute hour day month weekday, with an optional
/// leading seconds field as Loon and Stash write it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    seconds: u64,
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    /// Both day fields restricted: either one matching is enough.
    either_day: bool,
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn field(text: &str, min: u32, max: u32, names: &[&str]) -> Result<(u64, bool), String> {
    let value = |s: &str| -> Result<u32, String> {
        if let Some(i) = names.iter().position(|n| n.eq_ignore_ascii_case(s)) {
            return Ok(i as u32 + min);
        }
        s.parse::<u32>().map_err(|_| format!("无法读取定时字段 {text}"))
    };
    let mut bits = 0u64;
    let mut any = false;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0).ok_or(format!("无法读取定时字段 {text}"))?),
            None => (part, 1),
        };
        let (from, to) = match range {
            "*" | "?" => {
                any |= step == 1 && part == range;
                (min, max)
            }
            _ => match range.split_once('-') {
                Some((a, b)) => (value(a)?, value(b)?),
                None if part.contains('/') => (value(range)?, max),
                None => (value(range)?, value(range)?),
            },
        };
        // Weekday 7 is Sunday, as 0 is.
        let top = if max == 6 { 7 } else { max };
        if from < min || to > top || from > to {
            return Err(format!("定时字段超出范围：{text}"));
        }
        for n in (from..=to).step_by(step as usize) {
            bits |= 1 << if max == 6 && n == 7 { 0 } else { n };
        }
    }
    Ok((bits, any))
}

impl Cron {
    pub fn parse(expression: &str) -> Result<Self, String> {
        let words: Vec<&str> = expression.split_whitespace().collect();
        let (seconds, rest) = match words.len() {
            5 => ("0", &words[..]),
            6 => (words[0], &words[1..]),
            _ => return Err(format!("定时表达式需要 5 或 6 个字段：{expression}")),
        };
        let (days, any_day) = field(rest[2], 1, 31, &[])?;
        let (weekdays, any_weekday) = field(rest[4], 0, 6, &WEEKDAYS)?;
        Ok(Self {
            seconds: field(seconds, 0, 59, &[])?.0,
            minutes: field(rest[0], 0, 59, &[])?.0,
            hours: field(rest[1], 0, 23, &[])?.0,
            days,
            months: field(rest[3], 1, 12, &MONTHS)?.0,
            weekdays,
            either_day: !any_day && !any_weekday,
        })
    }

    pub fn matches(&self, t: &NaiveDateTime) -> bool {
        let has = |bits: u64, n: u32| bits & (1 << n) != 0;
        let day = has(self.days, t.day());
        let weekday = has(self.weekdays, t.weekday().num_days_from_sunday());
        has(self.seconds, t.second())
            && has(self.minutes, t.minute())
            && has(self.hours, t.hour())
            && has(self.months, t.month())
            && if self.either_day { day || weekday } else { day && weekday }
    }
}

/// What one run printed and gave `$done`, as `MitmScriptOutput` holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskOutput {
    pub logs: Vec<String>,
    pub result: String,
    pub error: String,
}

/// Runs a task now, on this thread.
pub fn run(env: &Arc<script::Env>, task: &Task, event: Option<&str>) -> TaskOutput {
    let source = match std::fs::read_to_string(&task.path) {
        Ok(source) => source,
        Err(_) => return TaskOutput { error: "无法读取脚本文件".into(), ..Default::default() },
    };
    let output = script::run(
        env,
        &script::Input {
            name: &task.name,
            kind: task.kind(),
            source: &source,
            argument: &task.argument,
            timeout: task.timeout,
            binary: false,
            method: "",
            url: "",
            request_headers: &[],
            request_body: None,
            response: None,
            event,
        },
    );
    TaskOutput { logs: output.logs, result: output.result, error: output.error.unwrap_or_default() }
}

/// _runOutput in views/config/mitm_modules.dart: the error, the result as
/// text, then the logs; the no-output text when all are empty.
pub fn output_text(output: &TaskOutput) -> String {
    let mut parts = Vec::new();
    if !output.error.is_empty() {
        parts.push(output.error.clone());
    }
    if let Some(result) = result_text(&output.result) {
        parts.push(result);
    }
    parts.extend(output.logs.iter().cloned());
    if parts.is_empty() {
        "脚本已运行完毕，没有输出".into()
    } else {
        parts.join("\n")
    }
}

/// _resultText: a panel script's title and content, or the value as the
/// script gave it.
fn result_text(result: &str) -> Option<String> {
    if result.is_empty() {
        return None;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(result) else {
        return Some(result.to_string());
    };
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match &value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) if s.is_empty() => None,
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(map) if map.contains_key("title") => {
            let mut parts = vec![text(&map["title"])];
            if let Some(content) = map.get("content").filter(|c| !c.is_null()) {
                parts.push(text(content));
            }
            Some(parts.join("\n"))
        }
        serde_json::Value::Object(map) if map.is_empty() => None,
        _ => Some(result.to_string()),
    }
}

/// The tasks a scheduler fires: the enabled modules' current lines.
pub type Source = Arc<dyn Fn() -> Vec<Task> + Send + Sync>;

enum Signal {
    Event(String),
    Stop,
}

/// Fires cron tasks on their schedule and event tasks on their event, each
/// on its own thread; a task still running is not started again.
pub struct Scheduler {
    sender: mpsc::Sender<Signal>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Scheduler {
    pub fn start(env: Arc<script::Env>, source: Source) -> Self {
        let (sender, signals) = mpsc::channel();
        watch_network(sender.clone());
        let running: Arc<Mutex<HashSet<String>>> = Default::default();
        let thread = std::thread::Builder::new()
            .name("mitm-tasks".into())
            .spawn(move || {
                let fire = |task: Task, event: Option<String>| {
                    if !running.lock().map(|mut r| r.insert(task.name.clone())).unwrap_or(false) {
                        return;
                    }
                    let env = env.clone();
                    let running = running.clone();
                    let _ = std::thread::Builder::new().name("mitm-task".into()).spawn(move || {
                        let _ = run(&env, &task, event.as_deref());
                        if let Ok(mut r) = running.lock() {
                            r.remove(&task.name);
                        }
                    });
                };
                let mut last = Local::now().naive_local().with_nanosecond(0).unwrap_or_default();
                loop {
                    let now = Local::now().naive_local();
                    let wait = Duration::from_nanos(1_000_000_000 - u64::from(now.nanosecond().min(999_999_999)));
                    match signals.recv_timeout(wait) {
                        Ok(Signal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Ok(Signal::Event(name)) => {
                            for task in source() {
                                if task.trigger == Trigger::Event(name.clone()) {
                                    fire(task, Some(name.clone()));
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let second = Local::now().naive_local().with_nanosecond(0).unwrap_or_default();
                            // Each second since the last tick once, at most a minute back.
                            let mut t = (last + chrono::Duration::seconds(1)).max(second - chrono::Duration::seconds(60));
                            let tasks = source();
                            while t <= second {
                                for task in &tasks {
                                    if matches!(&task.trigger, Trigger::Cron(cron) if cron.matches(&t)) {
                                        fire(task.clone(), None);
                                    }
                                }
                                t += chrono::Duration::seconds(1);
                            }
                            last = second.max(last);
                        }
                    }
                }
            })
            .ok();
        Self { sender, thread }
    }

    /// Fires the event's tasks.
    pub fn event(&self, name: &str) {
        let _ = self.sender.send(Signal::Event(name.to_string()));
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        let _ = self.sender.send(Signal::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The schedulers to tell when an address of this machine changes.
static WATCHERS: std::sync::OnceLock<Mutex<Vec<mpsc::Sender<Signal>>>> = std::sync::OnceLock::new();

/// Tells every running scheduler about `network-changed`. One thread for the
/// whole process waits in Windows' NotifyAddrChange, started with the first
/// scheduler and kept for the next ones.
fn watch_network(sender: mpsc::Sender<Signal>) {
    let mut started = false;
    let watchers = WATCHERS.get_or_init(|| {
        started = true;
        Mutex::new(Vec::new())
    });
    if let Ok(mut list) = watchers.lock() {
        list.push(sender);
    }
    if started {
        spawn_watcher();
    }
}

fn network_changed() {
    if let Some(Ok(mut list)) = WATCHERS.get().map(Mutex::lock) {
        list.retain(|sender| sender.send(Signal::Event("network-changed".into())).is_ok());
    }
}

#[cfg(windows)]
fn spawn_watcher() {
    use windows_sys_061::Win32::NetworkManagement::IpHelper::NotifyAddrChange;
    let _ = std::thread::Builder::new().name("mitm-network".into()).spawn(|| loop {
        // SAFETY: with no handle and no overlapped structure the call blocks
        // until an address changes and touches no memory of ours.
        let status = unsafe { NotifyAddrChange(std::ptr::null_mut(), std::ptr::null()) };
        if status != 0 {
            break;
        }
        // A change often arrives as several notices; let them settle.
        std::thread::sleep(Duration::from_secs(1));
        network_changed();
    });
}

#[cfg(not(windows))]
fn spawn_watcher() {}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
