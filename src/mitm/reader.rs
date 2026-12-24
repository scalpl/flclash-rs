//! readMitmModule (providers/mitm.dart): the Concord core reads a module's
//! text and this app keeps its answer. A reader serves one data directory
//! while Concord is the core in use; without one, `module::parse` reads
//! modules for the older cores.
use super::{
    line_view::{self, host_text, Parts},
    module::{Argument, ArgumentType, Content},
    modules::attachments_of,
    network::{ListEdit, Network},
    MitmList,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

/// MitmModuleLine: a line of one of the module's lists, with why the core
/// skips it or, for a script that runs by itself, the name it runs by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub issue: Option<String>,
    pub task: Option<String>,
    /// A host the module leaves alone.
    pub excluded: bool,
    /// How the page lays it out; none shows the line as written.
    pub parts: Option<Parts>,
}

/// What only the core's answer tells of a module.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CoreRead {
    /// The lists in MitmList's order, by key, only those with lines. The
    /// hosts are one a row (MitmHostRow).
    pub lists: Vec<(String, Vec<Line>)>,
    /// The module line of each of `Content::rules`.
    pub rule_lines: Vec<u64>,
    /// _ruleRow of each of `Content::rules`.
    pub rule_parts: Vec<Option<Parts>>,
    /// Each ignored line with its reason.
    pub ignored: Vec<(String, String)>,
    pub asks_consent: bool,
    /// MitmModuleDetails.isEmpty: not a module at all.
    pub empty: bool,
}

/// MitmList.values with their labels.
const LISTS: [(&str, &str); 9] = [
    ("hostname", "主机名"),
    ("url-rewrite", "URL 重写"),
    ("header-rewrite", "Header 重写"),
    ("body-rewrite", "Body 重写"),
    ("map-local", "本地映射"),
    ("request-body-mock", "请求体替换"),
    ("client-source-address", "客户端地址"),
    ("skip-server-cert-verify-hostname", "不校验证书的主机"),
    ("script", "脚本"),
];
pub fn label(key: &str) -> &'static str {
    LISTS.iter().find(|(k, _)| *k == key).map_or("", |(_, label)| label)
}

/// _skipReason (mitm_module_detail.dart).
fn ignored_reason(reason: &str, detail: Option<&str>) -> String {
    let text = match reason {
        "section" => {
            return match detail {
                Some(section) => format!("不支持 [{section}] 段"),
                None => "此行不在任何段内".into(),
            }
        }
        "appOnly" => "这是原 App 独有的功能，FlClash 没有对应项",
        "proxies" => "模块不能修改节点和策略组",
        "setting" => "不支持此设置",
        "managedCa" => "CA 证书由 FlClash 管理，模块不能更改",
        "requirement" => "这一行的使用条件在本设备上不满足",
        "requirementUnreadable" => "无法识别此行的生效条件",
        "scriptType" => "不支持此类脚本",
        "event" => "不支持此事件",
        "disabled" => "已被参数关闭",
        "finalRule" => "模块的规则排在最前面，兜底规则会盖住后面的所有规则",
        "deviceRule" => "这类规则依赖 FlClash 读不到的设备或网络信息",
        "ruleType" => "不支持此规则类型",
        "policy" => "此规则的策略没有指向任何目标",
        "nestedRuleSet" => "规则集里不能再引用规则集",
        "reflect" => "FlClash 不能把数据包原路弹回",
        "skipVerifyAll" => "不会对全部主机关闭证书校验",
        "noAttachment" => "此行引用的文件不是附件，请改用 URL 或添加为附件",
        "condition" => "无法判断此条件",
        "runtimeValue" => "此行需要只有当前请求才有的值",
        _ => "无法识别此行",
    };
    match detail {
        Some(detail) => format!("{text}\n{detail}"),
        None => text.into(),
    }
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}
fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// MitmNetwork.fromCoreJson.
fn network(json: &Value) -> Network {
    let edit = |key: &str| {
        json[key].as_object().map(|e| ListEdit {
            replace: e.get("replace").and_then(Value::as_bool).unwrap_or(false),
            before: e.get("before").map(strings).unwrap_or_default(),
            after: e.get("after").map(strings).unwrap_or_default(),
        })
    };
    let entries = |key: &str| {
        json[key].as_array().into_iter().flatten().map(|e| (e["domain"].as_str().unwrap_or_default().to_owned(), strings(&e["values"]))).collect()
    };
    Network {
        nameserver: edit("nameserver"),
        default_nameserver: edit("defaultNameserver"),
        fake_ip_filter: edit("fakeIpFilter"),
        nameserver_policy: entries("nameserverPolicy"),
        hosts: entries("hosts"),
        route_address: strings(&json["routeAddress"]),
        route_exclude_address: edit("routeExcludeAddress"),
        bypass_domain: edit("bypassDomain"),
    }
}

/// mitmModuleDetailsOf: the core's answer over the module's own lines.
pub fn content(source: &str, read: &Value) -> Content {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let line_text = |index: u64| (index as usize).checked_sub(1).and_then(|i| lines.get(i)).map_or("", |l| l.trim()).to_owned();
    let mut out = Content::default();
    let mut core = CoreRead { asks_consent: read["asksConsent"].as_bool().unwrap_or(false), ..Default::default() };
    for (key, _) in LISTS {
        let mut by_line: BTreeMap<u64, (Option<&str>, &Value)> = BTreeMap::new();
        for item in read["views"][key].as_array().into_iter().flatten() {
            if let Some(index) = item["index"].as_u64() {
                by_line.entry(index).or_insert((None, &Value::Null)).1 = &item["view"];
            }
        }
        for item in read["issues"][key].as_array().into_iter().flatten() {
            if let (Some(index), Some(message)) = (item["index"].as_u64(), item["message"].as_str()) {
                by_line.entry(index).or_insert((None, &Value::Null)).0 = Some(message);
            }
        }
        if by_line.is_empty() {
            continue;
        }
        let mut rows = Vec::new();
        for (index, (issue, view)) in &by_line {
            let own = line_text(*index);
            let entries = || view["entries"].as_array().into_iter().flatten();
            match key {
                "hostname" => {
                    out.mitm.hostname.push(own.clone());
                    // MitmModuleDetails.hostRows.
                    for entry in entries() {
                        let excluded = entry["exclude"].as_bool().unwrap_or(false);
                        rows.push(Line {
                            text: host_text(entry),
                            issue: text(&entry["reason"]),
                            excluded,
                            parts: Some(line_view::host(host_text(entry), excluded)),
                            ..Default::default()
                        });
                    }
                    if issue.is_some() && !entries().any(|e| e["reason"].is_string()) {
                        rows.push(Line { text: own, issue: issue.map(str::to_owned), ..Default::default() });
                    }
                    continue;
                }
                // hostsOf / clientSources: what the consent prompt names.
                "skip-server-cert-verify-hostname" => out.skip_verify_hostname.extend(
                    entries().filter(|e| !e["exclude"].as_bool().unwrap_or(false) && e["reason"].is_null()).map(host_text),
                ),
                "client-source-address" => out.client_source_address.extend(
                    entries().filter(|e| !e["exclude"].as_bool().unwrap_or(false)).filter_map(|e| text(&e["network"])),
                ),
                _ => {
                    if let Some(list) = MitmList::from_key(key) {
                        out.mitm.lines_mut(list).push(own.clone());
                    }
                }
            }
            let task = matches!(view["kind"].as_str(), Some("cron" | "event" | "generic")).then(|| text(&view["name"])).flatten();
            rows.push(Line { text: own, issue: issue.map(str::to_owned), task: task.filter(|_| key == "script"), excluded: false, parts: line_view::parts(view) });
        }
        core.lists.push((key.into(), rows));
    }
    let meta = &read["meta"];
    out.name = text(&meta["name"]);
    out.description = text(&meta["desc"]);
    out.system = text(&meta["system"]);
    out.arguments_description = text(&meta["argumentsDesc"]);
    out.requirement = text(&meta["requirement"]);
    // _aboutFooter warns only when the requirement turned the module off.
    out.requirement_met = Some(read["off"].is_null());
    out.arguments = read["arguments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| Argument {
            name: a["name"].as_str().unwrap_or_default().into(),
            default_value: a["default"].as_str().unwrap_or_default().into(),
            kind: match a["kind"]["type"].as_str() {
                Some("switch") => ArgumentType::Toggle,
                Some("select") => ArgumentType::Select,
                _ => ArgumentType::Input,
            },
            options: strings(&a["kind"]["options"]),
            label: text(&a["label"]),
            description: text(&a["desc"]),
            number: a["number"].as_bool().unwrap_or(false),
        })
        .collect();
    out.declared_script_lines = read["declaredScripts"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(line_text).collect();
    static REQUEST_RULE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(^|\()\s*(URL-REGEX|USER-AGENT),").unwrap());
    // A rule set shows where it reads from, over the name the core made for it.
    let rule_set = |name: &str| {
        let source = &read["ruleSets"].as_array()?.iter().find(|set| set["name"] == name)?["source"];
        text(&source["url"]).or_else(|| Some(text(&source["file"])?.rsplit(['/', '\\']).next()?.to_owned()))
    };
    for rule in read["rules"].as_array().into_iter().flatten() {
        // _ruleText (mitm_module_lines.dart).
        let body = rule["rule"].as_str().unwrap_or_default();
        let policy = &rule["policy"];
        let name = policy["builtin"].as_str().or(policy["named"].as_str()).unwrap_or_default();
        let mut line = format!("{body},{name}");
        for (key, word) in [("noResolve", ",no-resolve"), ("requiresResolve", ",requires-resolve")] {
            if rule[key].as_bool() == Some(true) {
                line.push_str(word);
            }
        }
        out.rules.push(line);
        core.rule_parts.push(line_view::rule(body, name, rule_set));
        core.rule_lines.push(rule["line"].as_u64().unwrap_or(0));
        out.request_rules += usize::from(REQUEST_RULE.is_match(body));
        if let Some(named) = policy["named"].as_str() {
            if !out.exits.iter().any(|e| e == named) {
                out.exits.push(named.into());
            }
        }
    }
    out.network = network(&read["network"]);
    let ignored = || read["ignored"].as_array().into_iter().flatten();
    core.ignored = ignored()
        .map(|l| (l["text"].as_str().unwrap_or_default().to_owned(), ignored_reason(l["reason"].as_str().unwrap_or_default(), l["detail"].as_str())))
        .collect();
    let none = |key: &str| read[key].as_array().is_none_or(|v| v.is_empty());
    core.empty = ["rules", "ruleSets", "arguments", "resources", "declaredScripts"].iter().all(|key| none(key))
        && out.network.is_empty()
        && core.lists.is_empty()
        && ignored().all(|l| l["reason"] == "section" && l["detail"].is_null());
    out.core = Some(Arc::new(core));
    out
}

/// _MitmHostnameView._moduleSection: an enabled module's hosts, or why they
/// could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostSection {
    pub title: String,
    pub rows: Vec<Line>,
    pub unread: Option<String>,
}
/// What the hostname page shows besides the user's own lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostPage {
    pub issues: BTreeMap<String, String>,
    pub sections: Vec<HostSection>,
}

type Ask = Box<dyn Fn(&str, Value) -> Result<Value> + Send + Sync>;
type Inputs = (String, BTreeMap<String, String>, BTreeMap<String, String>);

/// How many answers are kept: every tick and each apply read the modules.
const KEPT: usize = 256;

pub struct Reader {
    ask: Ask,
    kept: Mutex<HashMap<Inputs, Content>>,
    /// When a read last failed and how many did in a row.
    failed: Mutex<Option<(Instant, u32)>>,
}

impl Reader {
    pub fn new(ask: impl Fn(&str, Value) -> Result<Value> + Send + Sync + 'static) -> Self {
        Self { ask: Box::new(ask), kept: Default::default(), failed: Default::default() }
    }

    pub fn read(&self, text: &str, arguments: &BTreeMap<String, String>, resources: &BTreeMap<String, String>) -> Result<Content> {
        let attachments = attachments_of(resources);
        let key = (text.to_owned(), arguments.clone(), attachments);
        if let Some(known) = self.kept.lock().ok().and_then(|kept| kept.get(&key).cloned()) {
            return Ok(known);
        }
        let answer = (self.ask)(
            "mitm.readModule",
            json!({"text": text, "arguments": arguments, "attachments": key.2, "language": super::requirement::locale()}),
        );
        if let Ok(mut failed) = self.failed.lock() {
            *failed = answer.is_err().then(|| (Instant::now(), failed.map_or(1, |(_, n)| n + 1)));
        }
        let read = content(text, &answer.context("内核未能读取 MITM 模块")?);
        if let Ok(mut kept) = self.kept.lock() {
            if kept.len() >= KEPT {
                kept.clear();
            }
            kept.insert(key, read.clone());
        }
        Ok(read)
    }

    /// mitmHostnameIssues: why the core skips each of the user's hostnames.
    pub fn hostname_issues(&self, hostname: &[String]) -> Result<BTreeMap<String, String>> {
        if hostname.is_empty() {
            return Ok(BTreeMap::new());
        }
        let answer = (self.ask)("mitm.validate", json!({"config": {"hostname": hostname}}))?;
        let issues = super::read_issues(&answer["issues"]).remove(&MitmList::Hostname).unwrap_or_default();
        Ok(issues.into_iter().filter_map(|(index, why)| Some((hostname.get(index)?.clone(), why))).collect())
    }

    /// A module that failed to read is read again after 1, 2, 4 … 60 s.
    pub fn retry_due(&self) -> bool {
        let Ok(mut failed) = self.failed.lock() else { return false };
        let due = failed.is_some_and(|(at, n)| at.elapsed() >= Duration::from_secs((1u64 << (n - 1).min(6)).min(60)));
        if due {
            // The retry itself records the next failure.
            if let Some((at, _)) = failed.as_mut() {
                *at = Instant::now();
            }
        }
        due
    }
}

static READERS: LazyLock<Mutex<HashMap<PathBuf, Arc<Reader>>>> = LazyLock::new(Default::default);

fn key(data: &Path) -> PathBuf {
    data.canonicalize().unwrap_or_else(|_| data.to_path_buf())
}
pub fn install(data: &Path, reader: Arc<Reader>) {
    if let Ok(mut readers) = READERS.lock() {
        readers.insert(key(data), reader);
    }
}
pub fn remove(data: &Path) {
    if let Ok(mut readers) = READERS.lock() {
        readers.remove(&key(data));
    }
}
pub fn of(data: &Path) -> Option<Arc<Reader>> {
    READERS.lock().ok()?.get(&key(data)).cloned()
}

/// MitmModuleResourceStatus: a remote file the module reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceStatus {
    pub url: String,
    /// _resourceState.
    pub state: String,
    pub failed: bool,
    pub fetching: bool,
}

/// MitmModuleStatus of a module of the profile in force.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub resources: Vec<ResourceStatus>,
    /// refusedRules: why, by the module line that wrote each.
    pub refused: Vec<(u64, String)>,
}

/// `mitm.moduleStatus` by module ID, which names each module to the core.
pub fn statuses(answer: &Value) -> BTreeMap<i64, Status> {
    let resource = |r: &Value| {
        let state = r["state"].as_str().unwrap_or("missing");
        let error = &r["error"];
        ResourceStatus {
            url: r["url"].as_str().unwrap_or_default().into(),
            state: match (state, error["reason"].as_str()) {
                ("ok", _) => "已下载".into(),
                ("fetching", _) => "正在下载".into(),
                ("missing", _) => "尚未下载".into(),
                (_, Some("http")) if error["status"].is_u64() => format!("下载失败：服务器返回 {}", error["status"]),
                (_, Some("dns")) => "下载失败：无法解析主机名".into(),
                (_, Some("tls")) => "下载失败：无法建立安全连接".into(),
                (_, Some("timeout")) => "下载失败：服务器响应超时".into(),
                (_, Some("connection")) => "下载失败：连接中断".into(),
                _ => "下载失败".into(),
            },
            failed: state == "failed",
            fetching: state == "fetching",
        }
    };
    answer["modules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["name"].as_str()?.parse().ok()?;
            Some((id, Status {
                resources: m["resources"].as_array().into_iter().flatten().map(resource).collect(),
                refused: m["refusedRules"].as_array().into_iter().flatten()
                    .map(|r| (r["line"].as_u64().unwrap_or(0), r["detail"].as_str().unwrap_or_default().to_owned()))
                    .collect(),
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_reads_as_the_module_page_shows_it() {
        let source = "#!name=A\r\n[Rule]\r\nDOMAIN,a.test,AI,no-resolve\r\nFINAL,DIRECT\r\n[MITM]\r\nhostname = %APPEND% a.test, -b.test, bad host\r\n[Script]\r\ntick = type=cron,cronexp=\"0 8 * * *\",script-path=https://c.test/t.js";
        let read = json!({
            "format": "surge", "meta": {"name": "A", "requirement": "CORE_VERSION>99"}, "off": {"reason": "requirement"},
            "arguments": [{"name": "m", "kind": {"type": "select", "options": ["x", "y"]}, "default": "x", "desc": "how"}],
            "resources": [{"url": "https://c.test/t.js", "kind": "script", "lines": [8]}],
            "declaredScripts": [8], "asksConsent": true,
            "rules": [{"line": 3, "rule": "DOMAIN,a.test", "policy": {"named": "AI"}, "noResolve": true}],
            "ruleSets": [],
            "network": {"hosts": [{"domain": "h.test", "values": ["1.1.1.1"]}], "bypassDomain": {"replace": false, "before": [], "after": ["*.corp"]}},
            "views": {
                "hostname": [{"index": 6, "view": {"type": "hosts", "entries": [
                    {"host": "a.test"}, {"host": "b.test", "port": 443, "exclude": true}, {"host": "bad host", "reason": "invalid"}]}}],
                "script": [{"index": 8, "view": {"type": "script", "name": "tick", "kind": "cron"}}]
            },
            "issues": {"hostname": [{"index": 6, "kind": "line", "message": "invalid"}]},
            "ignored": [{"line": 4, "text": "FINAL,DIRECT", "reason": "finalRule"}, {"line": 9, "text": "x", "reason": "section", "detail": "Panel"}]
        });
        let c = content(source, &read);
        let core = c.core.clone().unwrap();
        assert_eq!((c.name.as_deref(), c.requirement_met), (Some("A"), Some(false)));
        assert!(c.asks_consent() && !core.empty);
        assert_eq!(c.rules, ["DOMAIN,a.test,AI,no-resolve"]);
        assert_eq!((c.exits.as_slice(), core.rule_lines.as_slice()), (["AI".to_string()].as_slice(), [3u64].as_slice()));
        assert_eq!(c.declared_script_lines.len(), 1);
        let hosts = &core.lists[0].1;
        assert_eq!(hosts.iter().map(|h| (h.text.as_str(), h.excluded, h.issue.is_some())).collect::<Vec<_>>(),
            [("a.test", false, false), ("b.test:443", true, false), ("bad host", false, true)]);
        assert_eq!(core.lists[1].1[0].task.as_deref(), Some("tick"));
        assert_eq!(core.ignored[0].1, "模块的规则排在最前面，兜底规则会盖住后面的所有规则");
        assert_eq!(core.ignored[1].1, "不支持 [Panel] 段");
        assert_eq!(c.network.hosts, [("h.test".to_string(), vec!["1.1.1.1".to_string()])]);
        assert_eq!(c.network.bypass_domain.as_ref().unwrap().after, ["*.corp"]);
        assert!(content("[Panel]\nx", &json!({"ignored": [{"line": 2, "text": "x", "reason": "section"}]})).core.unwrap().empty);
    }

    #[test]
    fn hostnames_the_core_skips_are_told_by_their_line() {
        let reader = Reader::new(|method, params| {
            assert_eq!((method, &params), ("mitm.validate", &json!({"config": {"hostname": ["a.test", "bad host"]}})));
            Ok(json!({"issues": {"hostname": [{"index": 1, "kind": "invalid", "message": "why"}, {"index": 9, "message": "x"}]}, "views": {}}))
        });
        let issues = reader.hostname_issues(&["a.test".into(), "bad host".into()]).unwrap();
        assert_eq!(issues, [("bad host".to_string(), "why".to_string())].into());
        assert!(reader.hostname_issues(&[]).unwrap().is_empty());
    }

    #[test]
    fn a_reader_keeps_answers_and_waits_before_reading_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let reader = Reader::new(move |method, params| {
            assert_eq!(method, "mitm.readModule");
            count.fetch_add(1, Ordering::Relaxed);
            anyhow::ensure!(params["text"] != "bad", "no core");
            // Only the user's own files go along.
            assert_eq!(params["attachments"], json!({"mine.js": "f.js"}));
            Ok(json!({"meta": {"name": "N"}}))
        });
        let resources: BTreeMap<String, String> =
            [("mine.js", "f.js"), ("https://c.test/a.js", "g.js"), ("inline:0.js", "h.js")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        for _ in 0..2 {
            assert_eq!(reader.read("ok", &Default::default(), &resources).unwrap().name.as_deref(), Some("N"));
        }
        assert_eq!(asked.load(Ordering::Relaxed), 1);
        assert!(!reader.retry_due());
        assert!(reader.read("bad", &Default::default(), &resources).is_err());
        assert!(!reader.retry_due(), "the first retry waits a second");
    }

    #[test]
    fn a_status_names_each_file_and_refused_rule() {
        let all = statuses(&json!({"modules": [
            {"name": "7", "resources": [
                {"url": "a", "state": "ok"}, {"url": "b", "state": "fetching"}, {"url": "c", "state": "missing"},
                {"url": "d", "state": "failed", "error": {"reason": "http", "status": 404, "detail": ""}},
                {"url": "e", "state": "failed", "error": {"reason": "dns", "detail": ""}}],
             "refusedRules": [{"line": 3, "detail": "no outbound"}]},
            {"name": "other"}]}));
        assert_eq!(all.len(), 1);
        let status = &all[&7];
        assert_eq!(status.resources.iter().map(|r| r.state.as_str()).collect::<Vec<_>>(),
            ["已下载", "正在下载", "尚未下载", "下载失败：服务器返回 404", "下载失败：无法解析主机名"]);
        assert!(status.resources[3].failed && status.resources[1].fetching);
        assert_eq!(status.refused, [(3, "no outbound".to_string())]);
    }
}
