//! FlClash MITM contracts: `lib/models/core.dart` (MitmCertificate .. MitmBody),
//! `lib/models/clash_config.dart` (Mitm / MitmRules / limits) and
//! `lib/core/interface.dart` (the eight `mitm.*` methods).
//!
//! The bundled core answers `not_implemented` for every one of those methods
//! (`core/common_test.go:mitmAbsent`), so this module models the protocol and
//! tells a missing method apart from a failed one instead of pretending the
//! feature works. Progress and open core work: docs/MITM_PLAN.md.
pub mod base64;
pub mod backup;
pub mod body;
pub mod ca;
pub mod export;
pub mod feed;
pub mod detail;
pub mod list;
pub mod hex;
pub mod host_change;
pub mod find;
pub mod exchange_rule;
pub mod manager;
#[cfg(test)]
mod manager_tests;
pub mod module;
pub mod modules;
pub mod network;
pub mod owner;
pub mod protobuf;
pub mod proxy;
pub mod reader;
pub mod requirement;
pub mod rewrite;
pub mod script;
pub mod tasks;
pub mod runtime;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const CERTIFICATE: &str = "mitm.certificate";
pub const GENERATE_CERTIFICATE: &str = "mitm.generateCertificate";
pub const VALIDATE: &str = "mitm.validate";
pub const ISSUE_CERTIFICATE: &str = "mitm.issueCertificate";
pub const RUN_SCRIPT: &str = "mitm.runScript";
pub const EXCHANGES: &str = "mitm.exchanges";
pub const EXCHANGE: &str = "mitm.exchange";
pub const BODY: &str = "mitm.body";

/// Every MITM method of the fixed upstream commit, in protocol.go order.
pub const METHODS: [&str; 8] = [
    CERTIFICATE,
    GENERATE_CERTIFICATE,
    VALIDATE,
    ISSUE_CERTIFICATE,
    RUN_SCRIPT,
    EXCHANGES,
    EXCHANGE,
    BODY,
];

/// The host platform chooses the Core's MITM limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Desktop,
    Android,
}

const DESKTOP_LIMITS: [(&str, u64); 7] = [
    ("max-body-size", 4 << 20),
    ("body-buffer", 32 << 20),
    ("certificate-cache", 1024),
    ("script-concurrency", 4),
    ("script-memory", 256 << 20),
    ("capture-entries", 2000),
    ("capture-bytes", 64 << 20),
];

const ANDROID_LIMITS: [(&str, u64); 8] = [
    ("max-body-size", 2 << 20),
    ("body-buffer", 8 << 20),
    ("certificate-cache", 256),
    ("max-sessions", 256),
    ("script-concurrency", 2),
    ("script-memory", 64 << 20),
    ("capture-entries", 500),
    ("capture-bytes", 16 << 20),
];

/// Past the top option the byte limit drops records before the count does.
const DESKTOP_CAPTURE_OPTIONS: [usize; 6] = [500, 1000, 2000, 5000, 10000, 20000];
const ANDROID_CAPTURE_OPTIONS: [usize; 5] = [200, 500, 1000, 2000, 5000];

pub fn limits(platform: Platform) -> &'static [(&'static str, u64)] {
    match platform {
        Platform::Desktop => &DESKTOP_LIMITS,
        Platform::Android => &ANDROID_LIMITS,
    }
}

pub fn limit(platform: Platform, key: &str) -> u64 {
    limits(platform)
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
        .unwrap_or(0)
}

pub fn capture_options(platform: Platform) -> &'static [usize] {
    match platform {
        Platform::Desktop => &DESKTOP_CAPTURE_OPTIONS,
        Platform::Android => &ANDROID_CAPTURE_OPTIONS,
    }
}

pub fn max_body_size(platform: Platform) -> u64 {
    limit(platform, "max-body-size")
}

pub fn capture_bytes(platform: Platform) -> u64 {
    limit(platform, "capture-bytes")
}

/// The six rewrite lists, keyed as the Core's `mitm` section keys them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MitmList {
    Hostname,
    UrlRewrite,
    HeaderRewrite,
    BodyRewrite,
    MapLocal,
    RequestBodyMock,
    Script,
}

impl MitmList {
    pub const ALL: [MitmList; 7] = [
        MitmList::Hostname,
        MitmList::UrlRewrite,
        MitmList::HeaderRewrite,
        MitmList::BodyRewrite,
        MitmList::MapLocal,
        MitmList::RequestBodyMock,
        MitmList::Script,
    ];

    pub fn key(self) -> &'static str {
        match self {
            MitmList::Hostname => "hostname",
            MitmList::UrlRewrite => "url-rewrite",
            MitmList::HeaderRewrite => "header-rewrite",
            MitmList::BodyRewrite => "body-rewrite",
            MitmList::MapLocal => "map-local",
            MitmList::RequestBodyMock => "request-body-mock",
            MitmList::Script => "script",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|list| list.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            MitmList::Hostname => "主机名",
            MitmList::UrlRewrite => "URL 重写",
            MitmList::HeaderRewrite => "Header 重写",
            MitmList::BodyRewrite => "Body 重写",
            MitmList::MapLocal => "本地映射",
            MitmList::RequestBodyMock => "请求体替换",
            MitmList::Script => "脚本",
        }
    }
}

/// `lib/models/clash_config.dart:Mitm`, written over every profile's section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Mitm {
    pub enable: bool,
    pub hostname: Vec<String>,
    pub skip_server_cert_verify: bool,
    pub auto_quic_block: bool,
    pub h2: bool,
    pub decrypt_untrusted: bool,
    pub trusted_fingerprint: Option<String>,
    pub capture: bool,
    pub capture_entries: Option<usize>,
}

impl Default for Mitm {
    fn default() -> Self {
        Self {
            enable: false,
            hostname: Vec::new(),
            skip_server_cert_verify: false,
            auto_quic_block: true,
            h2: false,
            decrypt_untrusted: false,
            trusted_fingerprint: None,
            capture: false,
            capture_entries: None,
        }
    }
}

impl Mitm {
    /// Both an explicitly trusted CA and an untrusted one decrypt TLS.
    pub fn decrypt_tls(&self) -> bool {
        self.decrypt_untrusted || self.trusted_fingerprint.is_some()
    }

    /// Empty when the Core may use any CA it signs with.
    pub fn ca_fingerprint(&self) -> &str {
        match (self.decrypt_untrusted, self.trusted_fingerprint.as_deref()) {
            (true, _) => "",
            (false, Some(fingerprint)) => fingerprint,
            (false, None) => "",
        }
    }

    pub fn capture_limit(&self, platform: Platform) -> usize {
        self.capture_entries
            .unwrap_or_else(|| limit(platform, "capture-entries") as usize)
    }

    /// Ahead of the list, since the first match decides.
    pub fn decrypting_host(&self, host: &str) -> Self {
        let mut next = self.clone();
        next.hostname = host_lines(&self.hostname, host.to_string(), host);
        next
    }

    /// Ahead of the list, since the first match decides.
    pub fn excluding_host(&self, host: &str) -> Self {
        let mut next = self.clone();
        next.hostname = host_lines(&self.hostname, format!("-{host}"), host);
        next
    }

    /// The Core's own `mitm` section: hostnames and rewrites come from `rules`
    /// alone, and the capture switch never reaches it.
    pub fn core_json(&self, rules: &MitmRules, platform: Platform) -> Value {
        let mut section = match serde_json::to_value(self) {
            Ok(Value::Object(section)) => section,
            _ => Map::new(),
        };
        for key in [
            "hostname",
            "decrypt-untrusted",
            "trusted-fingerprint",
            "capture",
            "capture-entries",
        ] {
            section.remove(key);
        }
        if let Value::Object(rewrites) = serde_json::to_value(rules).unwrap_or_default() {
            for (key, lines) in rewrites {
                section.insert(key, lines);
            }
        }
        section.insert("decrypt-tls".into(), json!(self.decrypt_tls()));
        section.insert("ca-fingerprint".into(), json!(self.ca_fingerprint()));
        let mut limit_map = Map::new();
        for (key, value) in limits(platform).iter().copied() {
            limit_map.insert(key.into(), json!(value));
        }
        if let Some(entries) = self.capture_entries {
            limit_map.insert("capture-entries".into(), json!(entries));
        }
        section.insert("limits".into(), Value::Object(limit_map));
        Value::Object(section)
    }
}

/// `[$line, ...existing]` without the other form of the same host.
fn host_lines(existing: &[String], line: String, host: &str) -> Vec<String> {
    let excluded = format!("-{host}");
    let mut lines = Vec::with_capacity(existing.len() + 1);
    lines.push(line);
    lines.extend(
        existing
            .iter()
            .filter(|current| current.as_str() != host && current.as_str() != excluded)
            .cloned(),
    );
    lines
}

/// `MitmRules`: the rewrite lines the user's own config leads with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MitmRules {
    pub hostname: Vec<String>,
    pub url_rewrite: Vec<String>,
    pub header_rewrite: Vec<String>,
    pub body_rewrite: Vec<String>,
    pub map_local: Vec<String>,
    /// v0.9.4: request bodies a module replaces, as Map Local lines.
    pub request_body_mock: Vec<String>,
    pub script: Vec<String>,
}

impl MitmRules {
    pub fn lines(&self, list: MitmList) -> &[String] {
        match list {
            MitmList::Hostname => &self.hostname,
            MitmList::UrlRewrite => &self.url_rewrite,
            MitmList::HeaderRewrite => &self.header_rewrite,
            MitmList::BodyRewrite => &self.body_rewrite,
            MitmList::MapLocal => &self.map_local,
            MitmList::RequestBodyMock => &self.request_body_mock,
            MitmList::Script => &self.script,
        }
    }

    pub fn lines_mut(&mut self, list: MitmList) -> &mut Vec<String> {
        match list {
            MitmList::Hostname => &mut self.hostname,
            MitmList::UrlRewrite => &mut self.url_rewrite,
            MitmList::HeaderRewrite => &mut self.header_rewrite,
            MitmList::BodyRewrite => &mut self.body_rewrite,
            MitmList::MapLocal => &mut self.map_local,
            MitmList::RequestBodyMock => &mut self.request_body_mock,
            MitmList::Script => &mut self.script,
        }
    }

    /// Every list is sent, empty ones included.
    pub fn to_json(&self) -> Value {
        let mut section = Map::new();
        for list in MitmList::ALL {
            section.insert(list.key().into(), json!(self.lines(list)));
        }
        Value::Object(section)
    }
}

/// The CA the Core signs decrypted hosts' certificates with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct MitmCertificate {
    pub pem: String,
    pub fingerprint: String,
    pub subject: String,
    pub not_before: String,
    pub not_after: String,
}

/// Times are in milliseconds, sizes those of the client's bodies.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct MitmExchangeSummary {
    pub id: i64,
    pub start: String,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub duration: i64,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub status: i64,
    #[serde(default)]
    pub request_size: i64,
    #[serde(default)]
    pub response_size: i64,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub path: String,
    /// `1xx` to `5xx`, `failed` or `pending`; empty when not told.
    #[serde(default)]
    pub status_class: String,
    /// What the response holds, by `content_kind`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub rewritten: bool,
    /// MitmExchangeSummary.actionKinds: each kind of rewrite applied, in order.
    #[serde(default)]
    pub action_kinds: Vec<String>,
    /// MitmExchangeSummary.app: the process that sent it, where known.
    #[serde(default)]
    pub app: Option<MitmApp>,
    /// MitmExchangeSummary.answer: what answered without the origin —
    /// `reject`, `redirect`, `map-local` or `script` — or empty.
    #[serde(default)]
    pub answer: String,
    /// The connection it went out on, as Concord numbers it.
    #[serde(default)]
    pub connection_id: Option<u64>,
}

/// What a response holds, read from its `Content-Type`, as Concord's
/// `ContentKind` names it.
pub fn content_kind(content_type: &str) -> &'static str {
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let (top, sub) = mime.split_once('/').unwrap_or((&mime, ""));
    match (top, sub) {
        (_, "json") => "json",
        (_, sub) if sub.ends_with("+json") => "json",
        ("text", "html") | ("application", "xhtml+xml") => "html",
        ("text" | "application", "javascript" | "ecmascript" | "x-javascript" | "x-ecmascript") => "script",
        ("text", "css") => "css",
        ("image", _) => "image",
        ("font", _) | ("application", "vnd.ms-fontobject") => "font",
        ("application", sub) if sub.starts_with("font-") || sub.starts_with("x-font-") => "font",
        ("audio" | "video", _) => "media",
        ("text", _) | ("application", "xml") => "text",
        (_, sub) if sub.ends_with("+xml") => "text",
        _ => "other",
    }
}

/// What answered an exchange without the origin, read from its actions.
pub fn answer_of(actions: &[MitmAction]) -> String {
    for a in actions {
        match (a.kind.as_str(), a.phase.as_str()) {
            ("url-rewrite", _) if a.detail.starts_with("reject") => return "reject".into(),
            ("url-rewrite", _) if a.detail == "302" || a.detail == "307" => return "redirect".into(),
            ("map-local", "response") => return "map-local".into(),
            ("script", "answer") => return "script".into(),
            _ => {}
        }
    }
    String::new()
}

/// Every request that started after `since` is still kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MitmExchangeList {
    pub capturing: bool,
    pub since: Option<String>,
    pub exchanges: Vec<MitmExchangeSummary>,
    pub closed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct MitmAction {
    pub kind: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub detail: String,
    /// The module whose line it was, where the core tells.
    #[serde(default)]
    pub module: String,
}

/// models/core.dart:MitmRoute: the rule that decided a request and the chain
/// it left through, exit first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MitmRoute {
    pub rule: String,
    pub rule_payload: String,
    pub chains: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct MitmExchange {
    pub id: i64,
    pub start: String,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub duration: i64,
    #[serde(default)]
    pub ttfb: i64,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub original_url: String,
    #[serde(default)]
    pub proto: String,
    #[serde(default)]
    pub status: i64,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub request_size: i64,
    #[serde(default)]
    pub response_size: i64,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub connection: String,
    /// The connection it ran on, where the core tells.
    #[serde(default)]
    pub connection_id: Option<u64>,
    #[serde(default, deserialize_with = "headers")]
    pub request_header: BTreeMap<String, Vec<String>>,
    #[serde(default, deserialize_with = "headers")]
    pub response_header: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub actions: Vec<MitmAction>,
    #[serde(default)]
    pub route: Option<MitmRoute>,
    #[serde(default)]
    pub app: Option<MitmApp>,
}

/// models/core.dart:MitmApp.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MitmApp {
    #[serde(default)]
    pub process: String,
    #[serde(default, rename = "process-path")]
    pub process_path: String,
}

fn headers<'de, D>(deserializer: D) -> Result<BTreeMap<String, Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<BTreeMap<String, Vec<String>>>::deserialize(deserializer)?.unwrap_or_default())
}

/// One side of a request as kept, decoded unless `encoding` names the coding
/// the Core could not undo; `data` is base64.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MitmBody {
    pub data: String,
    pub truncated: bool,
    pub encoding: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MitmScriptOutput {
    pub logs: Vec<String>,
    pub result: String,
    pub error: String,
}

fn parse<T: for<'de> Deserialize<'de>>(value: &Value, what: &str) -> anyhow::Result<T> {
    serde_json::from_value(value.clone())
        .map_err(|error| anyhow::anyhow!("MITM {what} 响应格式不符：{error}"))
}

/// `_find` answers null while the CA does not exist.
pub fn read_certificate(value: &Value) -> anyhow::Result<Option<MitmCertificate>> {
    if value.is_null() {
        return Ok(None);
    }
    parse(value, "证书").map(Some)
}

pub fn read_exchange_list(value: &Value) -> anyhow::Result<MitmExchangeList> {
    parse(value, "交换列表")
}

/// `_find` answers null once the Core no longer keeps the request.
pub fn read_exchange(value: &Value) -> anyhow::Result<Option<MitmExchange>> {
    if value.is_null() {
        return Ok(None);
    }
    parse(value, "交换详情").map(Some)
}

pub fn read_body(value: &Value) -> anyhow::Result<Option<MitmBody>> {
    if value.is_null() {
        return Ok(None);
    }
    parse(value, "body").map(Some)
}

pub fn read_script_output(value: &Value) -> anyhow::Result<MitmScriptOutput> {
    parse(value, "脚本结果")
}

/// `mitm.validate` answers `{list: [{index, message}]}` for the failing lines.
pub fn read_issues(value: &Value) -> BTreeMap<MitmList, BTreeMap<usize, String>> {
    let mut issues = BTreeMap::new();
    let Some(lists) = value.as_object() else {
        return issues;
    };
    for (key, lines) in lists {
        let Some(list) = MitmList::from_key(key) else {
            continue;
        };
        let Some(lines) = lines.as_array() else {
            continue;
        };
        let mut by_line = BTreeMap::new();
        for line in lines {
            let Some(index) = line["index"].as_u64() else {
                continue;
            };
            let message = line["message"].as_str().unwrap_or("无效");
            by_line.insert(index as usize, message.to_string());
        }
        issues.insert(list, by_line);
    }
    issues
}

pub fn exchanges_arguments(connection: &str) -> Value {
    json!({ "id": connection })
}

pub fn exchange_arguments(id: i64) -> Value {
    json!({ "id": id })
}

pub fn body_arguments(id: i64, response: bool) -> Value {
    json!({ "id": id, "response": response })
}

pub fn issue_arguments(host: &str) -> Value {
    json!({ "host": host })
}

pub fn script_arguments(name: &str) -> Value {
    json!({ "name": name })
}

/// What the running Core can answer about MITM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// The Core answered with a CA.
    Ready,
    /// The method exists and no CA was generated yet.
    NotGenerated,
    /// The Core has no MITM handler at all.
    Unsupported,
}

pub fn capability_of(
    result: Result<Value, crate::event_core::CallError>,
) -> Result<Capability, crate::event_core::CallError> {
    match result {
        Ok(value) if value.is_null() => Ok(Capability::NotGenerated),
        Ok(_) => Ok(Capability::Ready),
        Err(error) if error.not_implemented() => Ok(Capability::Unsupported),
        Err(error) => Err(error),
    }
}

/// Asks the Core for its CA, which is the cheapest of the eight methods.
#[cfg(windows)]
pub fn capability(
    client: &crate::event_core::Client,
) -> Result<Capability, crate::event_core::CallError> {
    capability_of(client.call_checked(CERTIFICATE, Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_read_the_upstream_fixtures() {
        let certificate = read_certificate(&json!({
            "pem": "-----BEGIN CERTIFICATE-----",
            "fingerprint": "AB:CD",
            "subject": "FlClash CA 0000ABCD",
            "not-before": "2026-10-20T00:00:00Z",
            "not-after": "2036-10-22T00:00:00Z",
        }))
        .unwrap()
        .unwrap();
        assert_eq!(certificate.subject, "FlClash CA 0000ABCD");
        assert_eq!(certificate.not_after, "2036-10-22T00:00:00Z");
        assert!(read_certificate(&Value::Null).unwrap().is_none());

        let list = read_exchange_list(&json!({
            "capturing": true,
            "since": "2026-10-28T00:00:00Z",
            "closed": true,
            "exchanges": [{
                "id": 7,
                "start": "2026-10-28T00:00:01Z",
                "pending": true,
                "duration": 12,
                "method": "GET",
                "url": "https://a.test/x",
                "status": 0,
                "request-size": 0,
                "response-size": 0,
            }],
        }))
        .unwrap();
        assert!(list.capturing && list.closed);
        assert_eq!(list.since.as_deref(), Some("2026-10-28T00:00:00Z"));
        assert_eq!(list.exchanges.len(), 1);
        assert!(list.exchanges[0].pending);
        assert!(list.exchanges[0].error.is_empty());
    }

    #[test]
    fn an_exchange_reads_while_its_response_is_missing() {
        let exchange = read_exchange(&json!({
            "id": 3,
            "start": "2026-10-28T00:00:00Z",
            "pending": true,
            "duration": 40,
            "method": "POST",
            "url": "https://a.test/new",
            "status": 0,
            "request-size": 7,
            "response-size": 0,
            "connection": "connection-1",
            "original-url": "https://a.test/old",
            "proto": "HTTP/2.0",
            "ttfb": 0,
            "request-header": {
                "Host": ["a.test"],
                "Accept": ["a", "b"],
            },
            "response-header": null,
            "actions": [
                {"kind": "url-rewrite", "detail": "header"},
                {"kind": "script", "phase": "request", "detail": "sign"},
            ],
        }))
        .unwrap()
        .unwrap();
        assert_eq!(exchange.original_url, "https://a.test/old");
        assert_eq!(exchange.request_header["Accept"], vec!["a", "b"]);
        assert!(exchange.response_header.is_empty());
        assert_eq!(exchange.actions.last().unwrap().phase, "request");
        assert!(exchange.error.is_empty());
        assert!(read_exchange(&Value::Null).unwrap().is_none());
    }

    #[test]
    fn a_body_reads_with_its_flags_left_out() {
        let body = read_body(&json!({"data": "aGk="})).unwrap().unwrap();
        assert_eq!(body, MitmBody { data: "aGk=".into(), ..Default::default() });
        let cut = read_body(&json!({
            "data": "",
            "truncated": true,
            "encoding": "compress",
        }))
        .unwrap()
        .unwrap();
        assert!(cut.truncated);
        assert_eq!(cut.encoding, "compress");
        assert!(read_body(&Value::Null).unwrap().is_none());
        let output = read_script_output(&json!({"logs": ["a"], "result": "b"})).unwrap();
        assert_eq!(output.logs, vec!["a"]);
        assert_eq!(output.result, "b");
        assert!(output.error.is_empty());
    }

    #[test]
    fn the_config_defaults_and_keys_match_the_upstream_section() {
        let mitm = Mitm::default();
        assert!(!mitm.enable && mitm.auto_quic_block && !mitm.h2 && !mitm.capture);
        assert!(mitm.hostname.is_empty());
        assert_eq!(mitm.trusted_fingerprint, None);
        assert_eq!(mitm.capture_entries, None);
        let written = serde_json::to_value(&mitm).unwrap();
        for key in [
            "enable",
            "hostname",
            "skip-server-cert-verify",
            "auto-quic-block",
            "h2",
            "decrypt-untrusted",
            "trusted-fingerprint",
            "capture",
            "capture-entries",
        ] {
            assert!(written.get(key).is_some(), "missing {key}");
        }
        let read: Mitm = serde_json::from_value(json!({"enable": true, "capture-entries": 5000}))
            .unwrap();
        assert!(read.enable);
        assert_eq!(read.capture_entries, Some(5000));
        assert!(read.auto_quic_block);
    }

    #[test]
    fn limits_follow_the_host_platform() {
        assert_eq!(max_body_size(Platform::Desktop), 4 << 20);
        assert_eq!(capture_bytes(Platform::Desktop), 64 << 20);
        assert_eq!(limit(Platform::Desktop, "capture-entries"), 2000);
        assert_eq!(max_body_size(Platform::Android), 2 << 20);
        assert_eq!(capture_bytes(Platform::Android), 16 << 20);
        assert_eq!(limit(Platform::Android, "capture-entries"), 500);
        assert_eq!(limit(Platform::Android, "max-sessions"), 256);
        assert_eq!(capture_options(Platform::Desktop), [500, 1000, 2000, 5000, 10000, 20000]);
        assert_eq!(capture_options(Platform::Android), [200, 500, 1000, 2000, 5000]);
        let mut mitm = Mitm::default();
        assert_eq!(mitm.capture_limit(Platform::Desktop), 2000);
        mitm.capture_entries = Some(200);
        assert_eq!(mitm.capture_limit(Platform::Desktop), 200);
    }

    #[test]
    fn the_core_section_takes_its_rewrites_and_limits_from_the_app() {
        let mut mitm = Mitm {
            enable: true,
            hostname: vec!["ignored.test".into()],
            capture: true,
            capture_entries: Some(1000),
            ..Default::default()
        };
        let rules = MitmRules {
            hostname: vec!["a.test".into()],
            url_rewrite: vec!["^a _ reject".into()],
            ..Default::default()
        };
        let section = mitm.core_json(&rules, Platform::Desktop);
        assert_eq!(section["enable"], json!(true));
        assert_eq!(section["hostname"], json!(["a.test"]));
        assert_eq!(section["url-rewrite"], json!(["^a _ reject"]));
        for key in [
            "capture",
            "capture-entries",
            "decrypt-untrusted",
            "trusted-fingerprint",
        ] {
            assert!(section.get(key).is_none(), "leaked {key}");
        }
        assert_eq!(section["decrypt-tls"], json!(false));
        assert_eq!(section["ca-fingerprint"], json!(""));
        assert_eq!(section["limits"]["capture-entries"], json!(1000));
        assert_eq!(section["limits"]["max-body-size"], json!(4 << 20));
        assert_eq!(section["limits"]["body-buffer"], json!(32 << 20));

        mitm.decrypt_untrusted = true;
        let open = mitm.core_json(&rules, Platform::Android);
        assert_eq!(open["decrypt-tls"], json!(true));
        assert_eq!(open["ca-fingerprint"], json!(""));
        assert_eq!(open["limits"]["max-sessions"], json!(256));

        mitm.decrypt_untrusted = false;
        mitm.trusted_fingerprint = Some("AB:CD".into());
        let pinned = mitm.core_json(&rules, Platform::Desktop);
        assert_eq!(pinned["decrypt-tls"], json!(true));
        assert_eq!(pinned["ca-fingerprint"], json!("AB:CD"));

        let mixed = serde_json::from_value::<Mitm>(json!({
            "decrypt-untrusted": true,
            "trusted-fingerprint": "AB:CD",
        }))
        .unwrap();
        assert_eq!(mixed.ca_fingerprint(), "", "an untrusted CA signs by itself");
    }

    #[test]
    fn a_host_moves_ahead_of_the_list_in_either_form() {
        let mitm = Mitm {
            hostname: vec![
                "a.test".into(),
                "b.test".into(),
                "-a.test".into(),
                "-b.test".into(),
            ],
            ..Default::default()
        };
        assert_eq!(
            mitm.decrypting_host("b.test").hostname,
            vec!["b.test".to_string(), "a.test".to_string(), "-a.test".to_string()]
        );
        assert_eq!(
            mitm.excluding_host("a.test").hostname,
            vec!["-a.test".to_string(), "b.test".to_string(), "-b.test".to_string()]
        );
        assert_eq!(
            Mitm::default().decrypting_host("c.test").hostname,
            vec!["c.test".to_string()]
        );
    }

    #[test]
    fn validation_issues_are_read_by_list_and_line() {
        let issues = read_issues(&json!({
            "url-rewrite": [
                {"index": 1, "message": "unknown type \"x\""},
            ],
            "unknown-list": [{"index": 0, "message": "ignored"}],
        }));
        assert_eq!(issues.len(), 1);
        assert_eq!(
            issues[&MitmList::UrlRewrite][&1],
            "unknown type \"x\"".to_string()
        );
        assert!(read_issues(&Value::Null).is_empty());
        assert_eq!(MitmList::from_key("url-rewrite"), Some(MitmList::UrlRewrite));
        assert_eq!(MitmList::from_key("nope"), None);
    }

    #[test]
    fn arguments_match_the_upstream_method_params() {
        assert_eq!(exchanges_arguments("connection-1"), json!({"id": "connection-1"}));
        assert_eq!(exchange_arguments(7), json!({"id": 7}));
        assert_eq!(body_arguments(7, true), json!({"id": 7, "response": true}));
        assert_eq!(issue_arguments("check.invalid"), json!({"host": "check.invalid"}));
        assert_eq!(script_arguments("sign"), json!({"name": "sign"}));
        assert_eq!(
            MitmRules { url_rewrite: vec!["^a _ reject".into()], ..Default::default() }.to_json(),
            json!({
                "hostname": [],
                "url-rewrite": ["^a _ reject"],
                "header-rewrite": [],
                "body-rewrite": [],
                "map-local": [],
                "request-body-mock": [],
                "script": [],
            })
        );
        assert_eq!(METHODS.len(), 8);
        assert_eq!(METHODS[1], GENERATE_CERTIFICATE);
    }

    #[test]
    fn a_missing_core_handler_is_not_a_failure() {
        use crate::event_core::CallError;
        assert_eq!(
            capability_of(Ok(json!({"pem": "x", "fingerprint": "AB:CD", "subject": "s", "not-before": "a", "not-after": "b"}))),
            Ok(Capability::Ready)
        );
        assert_eq!(capability_of(Ok(Value::Null)), Ok(Capability::NotGenerated));
        assert_eq!(
            capability_of(Err(CallError {
                code: CallError::NOT_IMPLEMENTED.into(),
                message: "unknown method: mitm.certificate".into(),
            })),
            Ok(Capability::Unsupported)
        );
        let failed = capability_of(Err(CallError {
            code: "core_error".into(),
            message: "boom".into(),
        }));
        assert!(failed.is_err());
    }
}
