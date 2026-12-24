//! What the MITM proxy does with the rewrite lists of the enabled modules:
//! URL rewrites (reject, redirect, header), map local and request body
//! mocks, header rewrites and body rewrites (regex and jq), in the Surge
//! forms `module.rs` passes on, and which `http-request` / `http-response`
//! scripts (`script.rs`) a request runs. Upstream runs these in a core that
//! is not in its public source, so this follows the Surge semantics of the
//! same lines.
use super::{MitmAction, MitmRules};
use fancy_regex::Regex;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A transparent 1×1 GIF, for `reject-img` and `data-type=tiny-gif`.
const TINY_GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00,
    0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02,
    0x02, 0x44, 0x01, 0x00, 0x3b,
];

/// One request as the rules see it: its URL, method, origin-form target and
/// headers, which the request phase may change.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl Request {
    /// `METHOD /path HTTP/1.1\r\nName: value\r\n…`, what `request-head` and
    /// `url-and-header` patterns match.
    fn head(&self) -> String {
        let target = url::Url::parse(&self.url)
            .map(|u| match u.query() {
                Some(q) => format!("{}?{q}", u.path()),
                None => u.path().to_string(),
            })
            .unwrap_or_else(|_| self.url.clone());
        head_text(&format!("{} {target} HTTP/1.1", self.method), &self.headers)
    }
}

fn head_text(line: &str, headers: &[(String, String)]) -> String {
    let mut text = format!("{line}\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text
}

/// A reply the proxy sends without contacting the origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub enum Step {
    Forward,
    Respond(Reply),
}

struct Matcher {
    url: Regex,
    request_head: Option<Regex>,
    response_head: Option<Regex>,
}

impl Matcher {
    fn request(&self, request: &Request, head: &str) -> bool {
        self.url.is_match(&request.url).unwrap_or(false)
            && self.request_head.as_ref().is_none_or(|r| r.is_match(head).unwrap_or(false))
    }
    fn response(&self, request: &Request, head: &str, response_head: &str) -> bool {
        self.request(request, head) && self.response_head.as_ref().is_none_or(|r| r.is_match(response_head).unwrap_or(false))
    }
}

enum UrlAction {
    Reject(String),
    Redirect(u16, String),
    Header(String),
}

enum HeaderOp {
    Add(String, String),
    Del(String),
    Replace(String, String),
    ReplaceRegex(String, Regex, String),
    Text(Regex, String),
}

enum BodyOp {
    Regex(Vec<(Regex, String)>),
    Jq(String),
}

enum Data {
    Bytes(Vec<u8>),
    File(PathBuf),
}

struct Local {
    matcher: Matcher,
    status: u16,
    headers: Vec<(String, String)>,
    data: Data,
    detail: String,
}

/// An `http-request` / `http-response` script line.
pub struct ScriptRule {
    pub name: String,
    pub response: bool,
    matcher: Matcher,
    pub requires_body: bool,
    pub binary: bool,
    pub max_size: Option<usize>,
    pub timeout: Duration,
    pub path: PathBuf,
    pub argument: String,
}

/// Surge's default for a script line without `timeout`.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

fn script_rule(line: &str, resources: &Path) -> Result<Option<ScriptRule>, String> {
    let (name, kind, params) = super::module::script_entry(line).ok_or("无法读取脚本行")?;
    let response = match kind.as_str() {
        "http-request" => false,
        "http-response" => true,
        // cron, event and generic scripts do not run on requests.
        _ => return Ok(None),
    };
    let mut matcher = matcher(params.get("pattern").ok_or("缺少 pattern")?)?;
    if let Some(head) = params.get("request-head") {
        matcher.request_head = Some(regex(head)?);
    }
    if let Some(head) = params.get("response-head") {
        matcher.response_head = Some(regex(head)?);
    }
    let file = params.get("script-path").ok_or("缺少 script-path")?;
    if file.is_empty() || file.contains(['/', '\\']) || file.starts_with('.') {
        return Err("脚本文件无效".into());
    }
    let flag = |key: &str| params.get(key).is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1"));
    Ok(Some(ScriptRule {
        name,
        response,
        matcher,
        requires_body: flag("requires-body"),
        binary: flag("binary-body-mode"),
        max_size: params.get("max-size").and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0).map(|n| n as usize),
        timeout: params
            .get("timeout")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|s| *s > 0.0)
            .map(Duration::from_secs_f64)
            .unwrap_or(SCRIPT_TIMEOUT),
        path: resources.join(file),
        argument: params.get("argument").cloned().unwrap_or_default(),
    }))
}

/// The compiled lists. Lines that do not compile are kept in `invalid`
/// with the reason, and otherwise left out.
#[derive(Default)]
pub struct Rules {
    source: MitmRules,
    url: Vec<(Matcher, UrlAction)>,
    header: Vec<(bool, Matcher, HeaderOp, String)>,
    body: Vec<(bool, Matcher, BodyOp)>,
    local: Vec<Local>,
    mock: Vec<Local>,
    scripts: Vec<ScriptRule>,
    tasks: Vec<super::tasks::Task>,
    pub invalid: Vec<(String, String)>,
}

impl PartialEq for Rules {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}
impl Eq for Rules {}
impl std::fmt::Debug for Rules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rules").field("source", &self.source).field("invalid", &self.invalid).finish()
    }
}

fn regex(pattern: &str) -> Result<Regex, String> {
    Regex::new(pattern).map_err(|e| format!("正则无效：{e}"))
}

/// Reads `request-head X` / `response-head X` pairs from `words[at..]`.
fn conditions(words: &[String], mut at: usize, matcher: &mut Matcher) -> Result<usize, String> {
    while at + 1 < words.len() {
        match words[at].to_ascii_lowercase().as_str() {
            "request-head" => matcher.request_head = Some(regex(&words[at + 1])?),
            "response-head" => matcher.response_head = Some(regex(&words[at + 1])?),
            _ => break,
        }
        at += 2;
    }
    Ok(at)
}

fn matcher(pattern: &str) -> Result<Matcher, String> {
    Ok(Matcher { url: regex(pattern)?, request_head: None, response_head: None })
}

fn reject(kind: &str) -> bool {
    matches!(kind, "reject" | "reject-200" | "reject-img" | "reject-dict" | "reject-array")
}

fn url_rule(line: &str) -> Result<(Matcher, UrlAction), String> {
    let words = super::module::words(line).ok_or("引号不完整")?;
    let mut m = matcher(words.first().ok_or("空行")?)?;
    let mut at = 1;
    if words.len() > 3 && words[2].eq_ignore_ascii_case("url-and-header") {
        m.request_head = Some(regex(&words[1])?);
        at = 3;
    } else if words.get(1).is_some_and(|w| matches!(w.as_str(), "url" | "-" | "_")) && words.len() > 2 {
        at = 2;
    }
    let rest: Vec<String> = words[at..].to_vec();
    let lower: Vec<String> = rest.iter().map(|w| w.to_ascii_lowercase()).collect();
    let typed = |kind: &str, target: &str| match kind {
        "302" => Some(UrlAction::Redirect(302, target.into())),
        "307" => Some(UrlAction::Redirect(307, target.into())),
        "header" => Some(UrlAction::Header(target.into())),
        _ => None,
    };
    let action = match lower.as_slice() {
        [kind] if reject(kind) => Some(UrlAction::Reject(kind.clone())),
        [kind, _] if typed(kind, "").is_some() => typed(kind, &rest[1]),
        [_, kind] if typed(kind, "").is_some() => typed(kind, &rest[0]),
        [_] => Some(UrlAction::Header(rest[0].clone())),
        _ => None,
    };
    Ok((m, action.ok_or("无法识别的 URL 重写类型")?))
}

fn header_rule(line: &str) -> Result<(bool, Matcher, HeaderOp, String), String> {
    let words = super::module::words(line).ok_or("引号不完整")?;
    let response = match words.first().map(|w| w.to_ascii_lowercase()).as_deref() {
        Some("http-request") => false,
        Some("http-response") => true,
        _ => return Err("缺少 http-request / http-response".into()),
    };
    let mut m = matcher(words.get(1).ok_or("缺少 URL 模式")?)?;
    let at = conditions(&words, 2, &mut m)?;
    let op = words.get(at).map(|w| w.to_ascii_lowercase()).ok_or("缺少操作")?;
    let args = &words[at + 1..];
    let op = match (op.as_str(), args) {
        ("header-add", [name, value]) => HeaderOp::Add(name.clone(), value.clone()),
        ("header-del", [name]) => HeaderOp::Del(name.clone()),
        ("header-replace", [name, value]) => HeaderOp::Replace(name.clone(), value.clone()),
        ("header-replace-regex", [name, pattern, value]) => HeaderOp::ReplaceRegex(name.clone(), regex(pattern)?, value.clone()),
        ("header-text-replace", [pattern, value]) => HeaderOp::Text(regex(pattern)?, value.clone()),
        _ => return Err("无法识别的头部重写".into()),
    };
    let detail = match &op {
        HeaderOp::Add(n, _) | HeaderOp::Del(n) | HeaderOp::Replace(n, _) | HeaderOp::ReplaceRegex(n, _, _) => {
            format!("{} {n}", words[at].to_ascii_lowercase())
        }
        HeaderOp::Text(..) => "header-text-replace".into(),
    };
    Ok((response, m, op, detail))
}

fn body_rule(line: &str) -> Result<(bool, Matcher, BodyOp), String> {
    let words = super::module::words(line).ok_or("引号不完整")?;
    let kind = words.first().map(|w| w.to_ascii_lowercase()).unwrap_or_default();
    let (response, jq) = match kind.as_str() {
        "http-request" => (false, false),
        "http-response" => (true, false),
        "http-request-jq" => (false, true),
        "http-response-jq" => (true, true),
        _ => return Err("缺少 http-request / http-response".into()),
    };
    let mut m = matcher(words.get(1).ok_or("缺少 URL 模式")?)?;
    let at = conditions(&words, 2, &mut m)?;
    let rest = &words[at..];
    let op = if jq {
        let filter = rest.join(" ");
        jq_check(&filter)?;
        BodyOp::Jq(filter)
    } else {
        if rest.is_empty() || rest.len() % 2 == 1 {
            return Err("正文重写需要成对的正则与替换".into());
        }
        BodyOp::Regex(rest.chunks(2).map(|p| Ok((regex(&p[0])?, p[1].clone()))).collect::<Result<_, String>>()?)
    };
    Ok((response, m, op))
}

fn local_rule(line: &str, resources: &Path, request: bool) -> Result<Local, String> {
    let words = super::module::words(line).ok_or("引号不完整")?;
    let mut m = matcher(words.first().ok_or("空行")?)?;
    let at = conditions(&words, 1, &mut m)?;
    let mut params = std::collections::BTreeMap::new();
    for word in &words[at..] {
        if let Some((k, v)) = word.split_once('=') {
            params.insert(k.to_ascii_lowercase(), v.to_string());
        }
    }
    let kind = params.get("data-type").map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "file".into());
    let data = params.get("data").cloned().unwrap_or_default();
    let mut headers = Vec::new();
    let data = match kind.as_str() {
        "text" => Data::Bytes(data.into_bytes()),
        "base64" => Data::Bytes(super::base64::decode(&data)),
        "tiny-gif" => {
            headers.push(("Content-Type".to_string(), "image/gif".to_string()));
            Data::Bytes(TINY_GIF.to_vec())
        }
        "file" => {
            // module.rs resolves the file to a resource name, never a path.
            if data.is_empty() || data.contains(['/', '\\']) || data.starts_with('.') {
                return Err("本地映射文件无效".into());
            }
            if let Some(mime) = mime_of(&data) {
                headers.push(("Content-Type".to_string(), mime.to_string()));
            }
            Data::File(resources.join(&data))
        }
        _ => return Err("无法识别的 data-type".into()),
    };
    if let Some(list) = params.get("header") {
        for item in list.split('|') {
            if let Some((name, value)) = item.split_once(':').filter(|(n, _)| !n.trim().is_empty()) {
                headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name.trim()));
                headers.push((name.trim().to_string(), value.trim().to_string()));
            }
        }
    }
    let status = match params.get("status-code") {
        Some(code) if !request => code.parse().ok().filter(|c| (100..600).contains(c)).ok_or("状态码无效")?,
        _ => 200,
    };
    Ok(Local { matcher: m, status, headers, data, detail: kind })
}

fn mime_of(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "json" => "application/json",
        "html" | "htm" => "text/html; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "js" => "application/javascript",
        "css" => "text/css",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

fn reply_for_reject(kind: &str) -> Reply {
    let (status, mime, body): (u16, Option<&str>, &[u8]) = match kind {
        "reject" => (404, None, b""),
        "reject-img" => (200, Some("image/gif"), TINY_GIF),
        "reject-dict" => (200, Some("application/json"), b"{}"),
        "reject-array" => (200, Some("application/json"), b"[]"),
        _ => (200, None, b""),
    };
    Reply {
        status,
        headers: mime.map(|m| vec![("Content-Type".to_string(), m.to_string())]).unwrap_or_default(),
        body: body.to_vec(),
    }
}

fn action(kind: &str, phase: &str, detail: &str) -> MitmAction {
    MitmAction { kind: kind.into(), phase: phase.into(), detail: detail.into(), module: String::new() }
}

fn replace_first(re: &Regex, text: &str, replacement: &str) -> String {
    re.replace(text, replacement).into_owned()
}

fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    match headers.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        Some(slot) => slot.1 = value.into(),
        None => headers.push((name.into(), value.into())),
    }
}

/// Header lines back from a rewritten head text; the first line stays.
fn parse_headers(text: &str) -> Vec<(String, String)> {
    text.split("\r\n")
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .filter(|(n, _)| !n.trim().is_empty())
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect()
}

fn apply_header(op: &HeaderOp, line: &str, headers: &mut Vec<(String, String)>) -> bool {
    match op {
        HeaderOp::Add(name, value) => headers.push((name.clone(), value.clone())),
        HeaderOp::Del(name) => {
            let before = headers.len();
            headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            return headers.len() != before;
        }
        HeaderOp::Replace(name, value) => {
            let mut hit = false;
            for (_, v) in headers.iter_mut().filter(|(n, _)| n.eq_ignore_ascii_case(name)) {
                *v = value.clone();
                hit = true;
            }
            return hit;
        }
        HeaderOp::ReplaceRegex(name, re, value) => {
            let mut hit = false;
            for (_, v) in headers.iter_mut().filter(|(n, _)| n.eq_ignore_ascii_case(name)) {
                if re.is_match(v).unwrap_or(false) {
                    *v = re.replace_all(v, value.as_str()).into_owned();
                    hit = true;
                }
            }
            return hit;
        }
        HeaderOp::Text(re, value) => {
            let text = head_text(line, headers);
            if !re.is_match(&text).unwrap_or(false) {
                return false;
            }
            *headers = parse_headers(&re.replace_all(&text, value.as_str()));
        }
    }
    true
}

/// Compiles a jq program once to report a broken one when the rules load.
fn jq_check(filter: &str) -> Result<(), String> {
    jq_run(filter, b"null").map(|_| ()).or_else(|e| if e.starts_with("jq 程序") { Err(e) } else { Ok(()) })
}

fn jq_run(filter: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    use jaq_core::load::{Arena, File, Loader};
    use jaq_core::{data, unwrap_valr, Compiler, Ctx, Vars};
    let defs = jaq_core::defs().chain(jaq_std::defs()).chain(jaq_json::defs());
    let funs = jaq_core::funs().chain(jaq_std::funs()).chain(jaq_json::funs());
    let loader = Loader::new(defs);
    let arena = Arena::default();
    let modules = loader.load(&arena, File { code: filter, path: () }).map_err(|_| "jq 程序无法解析".to_string())?;
    let compiled = Compiler::default().with_funs(funs).compile(modules).map_err(|_| "jq 程序无法编译".to_string())?;
    let value = jaq_json::read::parse_single(input).map_err(|e| format!("正文不是 JSON：{e}"))?;
    let ctx = Ctx::<data::JustLut<jaq_json::Val>>::new(&compiled.lut, Vars::new([]));
    let out = compiled.id.run((ctx, value)).map(unwrap_valr).next().ok_or("jq 没有输出")?;
    let out = out.map_err(|e| format!("jq 运行失败：{e}"))?;
    Ok(out.to_string().into_bytes())
}

/// Decodes a body for rewriting; `None` for a coding this cannot undo.
pub fn decode(encoding: &str, body: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    match encoding.trim().to_ascii_lowercase().as_str() {
        "" | "identity" => return Some(body.to_vec()),
        "gzip" | "x-gzip" => flate2::read::MultiGzDecoder::new(body).read_to_end(&mut out).ok()?,
        "deflate" => match flate2::read::ZlibDecoder::new(body).read_to_end(&mut out) {
            Ok(n) => n,
            Err(_) => {
                out.clear();
                flate2::read::DeflateDecoder::new(body).read_to_end(&mut out).ok()?
            }
        },
        "br" => brotli::Decompressor::new(body, 4096).read_to_end(&mut out).ok()?,
        _ => return None,
    };
    Some(out)
}

impl Rules {
    pub fn compile(source: &MitmRules, resources: &Path) -> Self {
        let mut rules = Rules { source: source.clone(), ..Default::default() };
        let mut invalid = Vec::new();
        for line in &source.url_rewrite {
            match url_rule(line) {
                Ok(rule) => rules.url.push(rule),
                Err(e) => invalid.push((line.clone(), e)),
            }
        }
        for line in &source.header_rewrite {
            match header_rule(line) {
                Ok(rule) => rules.header.push(rule),
                Err(e) => invalid.push((line.clone(), e)),
            }
        }
        for line in &source.body_rewrite {
            match body_rule(line) {
                Ok(rule) => rules.body.push(rule),
                Err(e) => invalid.push((line.clone(), e)),
            }
        }
        for (lines, request) in [(&source.map_local, false), (&source.request_body_mock, true)] {
            for line in lines {
                match local_rule(line, resources, request) {
                    Ok(rule) if request => rules.mock.push(rule),
                    Ok(rule) => rules.local.push(rule),
                    Err(e) => invalid.push((line.clone(), e)),
                }
            }
        }
        for line in &source.script {
            match super::tasks::task(line, resources) {
                Ok(Some(task)) => {
                    rules.tasks.push(task);
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    invalid.push((line.clone(), e));
                    continue;
                }
            }
            match script_rule(line, resources) {
                Ok(Some(rule)) => rules.scripts.push(rule),
                Ok(None) => {}
                Err(e) => invalid.push((line.clone(), e)),
            }
        }
        rules.invalid = invalid;
        rules
    }

    pub fn is_empty(&self) -> bool {
        self.url.is_empty()
            && self.header.is_empty()
            && self.body.is_empty()
            && self.local.is_empty()
            && self.mock.is_empty()
            && self.scripts.is_empty()
    }

    /// The cron, event and generic scripts, in order.
    pub fn tasks(&self) -> &[super::tasks::Task] {
        &self.tasks
    }

    /// The request scripts that match, in order.
    pub fn request_scripts<'a>(&'a self, request: &Request) -> Vec<&'a ScriptRule> {
        let head = request.head();
        self.scripts.iter().filter(|s| !s.response && s.matcher.request(request, &head)).collect()
    }

    /// The response scripts that match, in order.
    pub fn response_scripts<'a>(&'a self, request: &Request, status_line: &str, headers: &[(String, String)]) -> Vec<&'a ScriptRule> {
        let head = request.head();
        let response_head = head_text(status_line, headers);
        self.scripts.iter().filter(|s| s.response && s.matcher.response(request, &head, &response_head)).collect()
    }

    /// The first URL rewrite and map local that match, then the request
    /// header rewrites. A `header` rewrite changes `request.url`.
    pub fn request(&self, request: &mut Request, actions: &mut Vec<MitmAction>) -> Step {
        let head = request.head();
        if let Some((m, rule)) = self.url.iter().find(|(m, _)| m.request(request, &head)) {
            match rule {
                UrlAction::Reject(kind) => {
                    actions.push(action("url-rewrite", "", kind));
                    return Step::Respond(reply_for_reject(kind));
                }
                UrlAction::Redirect(status, target) => {
                    actions.push(action("url-rewrite", "", &status.to_string()));
                    let location = replace_first(&m.url, &request.url, target);
                    return Step::Respond(Reply { status: *status, headers: vec![("Location".into(), location)], body: Vec::new() });
                }
                UrlAction::Header(target) => {
                    let next = replace_first(&m.url, &request.url, target);
                    if let Ok(url) = url::Url::parse(&next) {
                        actions.push(action("url-rewrite", "", "header"));
                        if let Some(host) = url.host_str() {
                            let host = match url.port() {
                                Some(port) => format!("{host}:{port}"),
                                None => host.to_string(),
                            };
                            set_header(&mut request.headers, "Host", &host);
                        }
                        request.url = next;
                    }
                }
            }
        }
        let head = request.head();
        if let Some(local) = self.local.iter().find(|l| l.matcher.request(request, &head)) {
            if let Some(body) = read_data(&local.data) {
                actions.push(action("map-local", "response", &local.detail));
                return Step::Respond(Reply { status: local.status, headers: local.headers.clone(), body });
            }
        }
        let line = head.split("\r\n").next().unwrap_or("").to_string();
        for (response, m, op, detail) in &self.header {
            if !response && m.request(request, &request.head()) && apply_header(op, &line, &mut request.headers) {
                actions.push(action("header-rewrite", "request", detail));
            }
        }
        Step::Forward
    }

    pub fn wants_request_body(&self, request: &Request) -> bool {
        let head = request.head();
        self.mock.iter().any(|l| l.matcher.request(request, &head))
            || self.body.iter().any(|(response, m, _)| !response && m.request(request, &head))
            || self.request_scripts(request).iter().any(|s| s.requires_body)
    }

    /// Request body mocks, then request body rewrites, over the whole body.
    pub fn request_body(&self, request: &mut Request, body: &mut Vec<u8>, actions: &mut Vec<MitmAction>) {
        let head = request.head();
        if let Some(mock) = self.mock.iter().find(|l| l.matcher.request(request, &head)) {
            if let Some(data) = read_data(&mock.data) {
                *body = data;
                for (name, value) in &mock.headers {
                    set_header(&mut request.headers, name, value);
                }
                actions.push(action("map-local", "request", &mock.detail));
            }
        }
        for (response, m, op) in &self.body {
            if !response && m.request(request, &head) {
                if let Some(detail) = apply_body(op, body) {
                    actions.push(action("body-rewrite", "request", detail));
                }
            }
        }
    }

    /// Response header rewrites, in order.
    pub fn response_head(&self, request: &Request, status_line: &str, headers: &mut Vec<(String, String)>, actions: &mut Vec<MitmAction>) {
        let head = request.head();
        for (response, m, op, detail) in &self.header {
            if *response && m.response(request, &head, &head_text(status_line, headers)) && apply_header(op, status_line, headers) {
                actions.push(action("header-rewrite", "response", detail));
            }
        }
    }

    pub fn wants_response_body(&self, request: &Request, status_line: &str, headers: &[(String, String)]) -> bool {
        let head = request.head();
        let response_head = head_text(status_line, headers);
        self.body.iter().any(|(response, m, _)| *response && m.response(request, &head, &response_head))
            || self.response_scripts(request, status_line, headers).iter().any(|s| s.requires_body)
    }

    /// Response body rewrites over a decoded body; the caller drops
    /// Content-Encoding when this returns true.
    pub fn response_body(
        &self,
        request: &Request,
        status_line: &str,
        headers: &[(String, String)],
        body: &mut Vec<u8>,
        actions: &mut Vec<MitmAction>,
    ) -> bool {
        let head = request.head();
        let response_head = head_text(status_line, headers);
        let mut changed = false;
        for (response, m, op) in &self.body {
            if *response && m.response(request, &head, &response_head) {
                if let Some(detail) = apply_body(op, body) {
                    actions.push(action("body-rewrite", "response", detail));
                    changed = true;
                }
            }
        }
        changed
    }
}

fn read_data(data: &Data) -> Option<Vec<u8>> {
    match data {
        Data::Bytes(bytes) => Some(bytes.clone()),
        Data::File(path) => std::fs::read(path).ok(),
    }
}

/// The detail to record when the body changed.
fn apply_body(op: &BodyOp, body: &mut Vec<u8>) -> Option<&'static str> {
    match op {
        BodyOp::Regex(pairs) => {
            let text = std::str::from_utf8(body).ok()?;
            let mut next = text.to_string();
            for (re, replacement) in pairs {
                next = re.replace_all(&next, replacement.as_str()).into_owned();
            }
            (next.as_bytes() != body.as_slice()).then(|| {
                *body = next.into_bytes();
                "regex"
            })
        }
        BodyOp::Jq(filter) => {
            let next = jq_run(filter, body).ok()?;
            *body = next;
            Some("jq")
        }
    }
}

#[cfg(test)]
#[path = "rewrite_tests.rs"]
mod tests;
