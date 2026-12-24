//! One captured request for its detail (mitm_exchange_detail.dart,
//! mitm_timing.dart, mitm_body.dart, mitm_texts.dart): the head, the overview
//! and both sides as upstream's sections.
//! Read a single capture snapshot so eviction cannot mix headers and bodies.
use super::{body, feed::CoreFeed, hex::PreviewImage, MitmAction, MitmBody, MitmExchange};
use crate::http_ui::{action_label, millis_text, path_of, status_tone};
use crate::i18n::{t, tf};
use std::collections::BTreeMap;

/// intl_zh_CN.arb:httpRequestCleared.
pub const CLEARED_MESSAGE: &str = "这条请求的记录已清除";

/// DetailRow: `stacked` sets the value under the title, and a tap copies it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub title: String,
    pub value: String,
    pub stacked: bool,
    /// "error", "success" or neutral.
    pub tone: &'static str,
}

/// _MatchedRuleRow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub title: String,
    pub detail: String,
    pub labels: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BodyState {
    /// Still being sent.
    Pending,
    /// httpBodyNotKept.
    #[default]
    NotKept,
    Text,
    Image,
    Binary,
}

/// MitmBodySection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    pub state: BodyState,
    /// The size over the wire, then the type.
    pub caption: String,
    pub preview: String,
    /// The preview is not the whole text.
    pub cut: bool,
    /// How much was kept.
    pub kept: String,
    pub image: Option<PreviewImage>,
    pub footer: String,
}

/// _MitmSideView.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub headers: Vec<Row>,
    pub body: Option<Body>,
    /// Shown alone where the side has neither.
    pub empty: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub method: String,
    pub path: String,
    /// outcomeLabels: (text, tone).
    pub labels: Vec<(String, &'static str)>,
    pub info: Vec<Row>,
    /// TimingCard: the wait for the first byte, then all of it, in ms.
    pub timing: Option<(i64, i64)>,
    pub rules: Vec<Rule>,
    pub request: Side,
    pub response: Side,
}

impl Detail {
    pub fn load(capture: &CoreFeed, id: i64) -> Option<(MitmExchange, Self)> {
        let (exchange, request, response) = capture.snapshot(id)?;
        let view = Self::from_exchange(&exchange, &request, &response);
        Some((exchange, view))
    }

    pub fn from_exchange(e: &MitmExchange, request: &MitmBody, response: &MitmBody) -> Self {
        Self {
            method: e.method.clone(),
            path: path_of(&e.url),
            labels: outcome_labels(e),
            info: info(e),
            timing: (e.status != 0 && !e.pending).then(|| (e.ttfb.clamp(0, e.duration.max(0)), e.duration.max(0))),
            rules: e
                .actions
                .iter()
                .map(|a| Rule {
                    title: t(&action_label(&a.kind)).into_owned(),
                    detail: action_detail(a),
                    labels: [phase_label(&a.phase), if a.module.is_empty() { String::new() } else { tf("来自 {}", &[&a.module]) }]
                        .into_iter()
                        .filter(|l| !l.is_empty())
                        .collect(),
                })
                .collect(),
            request: side(e, request, false),
            response: side(e, response, true),
        }
    }
}

/// httpStatusText.
fn status_text(e: &MitmExchange) -> String {
    format!("{} {}", e.status, e.reason).trim_end().to_owned()
}

/// outcomeLabels, finished with the time and the response's size.
fn outcome_labels(e: &MitmExchange) -> Vec<(String, &'static str)> {
    let mut labels = Vec::new();
    if e.status != 0 {
        labels.push((status_text(e), status_tone(e.status)));
    }
    if !e.error.is_empty() {
        labels.push((e.error.clone(), "error"));
    } else if e.pending {
        labels.push((t("进行中").into_owned(), ""));
    } else {
        labels.push((millis_text(e.duration), ""));
        labels.push((size(e.response_size), ""));
    }
    labels
}

fn size(bytes: i64) -> String {
    crate::api::bytes(bytes.max(0) as u64)
}

fn info(e: &MitmExchange) -> Vec<Row> {
    let mut rows = vec![Row { title: "URL".into(), value: e.url.clone(), stacked: true, tone: "" }];
    if !e.original_url.is_empty() && e.original_url != e.url {
        rows.push(Row { title: "原 URL".into(), value: e.original_url.clone(), stacked: true, tone: "" });
    }
    let mut text = |title: &str, value: String, tone: &'static str| {
        rows.push(Row { title: title.into(), value, stacked: title == "错误", tone });
    };
    text("方法", e.method.clone(), "");
    if !e.proto.is_empty() {
        text("协议", e.proto.clone(), "");
    }
    if e.status != 0 {
        text("状态", status_text(e), status_tone(e.status));
    } else if e.pending {
        text("状态", t("进行中").into_owned(), "");
    }
    if !e.error.is_empty() {
        text("错误", e.error.clone(), "");
    }
    if let Some(route) = &e.route {
        if !route.rule.is_empty() {
            let rule = if route.rule_payload.is_empty() { route.rule.clone() } else { format!("{}({})", route.rule, route.rule_payload) };
            text("规则", rule, "");
        }
        if !route.chains.is_empty() {
            text("代理链", route.chains.iter().rev().map(String::as_str).collect::<Vec<_>>().join(" → "), "");
        }
    }
    let start = chrono::DateTime::parse_from_rfc3339(&e.start)
        .map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| e.start.clone());
    text("创建时间", start, "");
    if e.request_size > 0 {
        text("请求体", size(e.request_size), "");
    }
    if !e.pending {
        text("响应体", size(e.response_size), "");
    }
    rows
}

fn phase_label(phase: &str) -> String {
    match phase {
        "request" => t("请求").into_owned(),
        "response" => t("响应").into_owned(),
        other => other.into(),
    }
}

/// mitmActionDetail: a header rewrite's detail leads with its line's keyword,
/// put in words here.
fn action_detail(action: &MitmAction) -> String {
    let detail = &action.detail;
    if action.kind != "header-rewrite" {
        return detail.clone();
    }
    let Some((keyword, rest)) = detail.split_once(' ') else { return detail.clone() };
    let verb = match keyword {
        "header-add" => "添加",
        "header-del" => "删除",
        "header-replace" => "替换",
        "header-replace-regex" | "header-text-replace" => "正则替换",
        _ => return detail.clone(),
    };
    format!("{} {rest}", t(verb))
}

/// _typeLabel.
fn type_label(content: &body::Content, content_type: &str) -> &'static str {
    if content.format == Some(body::Format::Protobuf) {
        return "Protobuf";
    }
    match (content.kind, content.language) {
        (body::Kind::Image, _) => "图片",
        (body::Kind::Binary, _) => "二进制数据",
        (body::Kind::Text, Some(body::Language::Json)) => "JSON",
        (body::Kind::Text, Some(body::Language::JavaScript)) => "JavaScript",
        (body::Kind::Text, Some(body::Language::Xml)) if content_type.to_lowercase().contains("html") => "HTML",
        (body::Kind::Text, Some(body::Language::Xml)) => "XML",
        (body::Kind::Text, _) => "文本",
    }
}

fn side(e: &MitmExchange, data: &MitmBody, response: bool) -> Side {
    let (headers, wire) = if response { (&e.response_header, e.response_size) } else { (&e.request_header, e.request_size) };
    let rows = header_rows(headers);
    // Upstream only reads a body once the request has ended with one.
    let body = if wire <= 0 {
        None
    } else if e.pending {
        Some(Body { state: BodyState::Pending, ..Default::default() })
    } else {
        body_section(data, wire, body::header_value(headers, "content-type"))
    };
    let empty = if !rows.is_empty() || body.is_some() {
        ""
    } else if e.pending {
        "进行中"
    } else if response {
        "暂无响应"
    } else {
        "暂无请求"
    };
    Side { headers: rows, body, empty: empty.into() }
}

fn header_rows(headers: &BTreeMap<String, Vec<String>>) -> Vec<Row> {
    headers
        .iter()
        .flat_map(|(name, values)| values.iter().map(move |value| Row { title: name.clone(), value: value.clone(), stacked: true, tone: "" }))
        .collect()
}

fn body_section(data: &MitmBody, wire: i64, content_type: &str) -> Option<Body> {
    let content = body::read(data, content_type);
    if content.bytes.is_empty() {
        return content.truncated.then(Body::default);
    }
    let mut footer = Vec::new();
    if !content.encoding.is_empty() {
        footer.push(tf("无法解码 {}，显示的是传输时的原始数据。", &[&content.encoding]));
    } else if content.truncated {
        footer.push(t("只记录了这段内容的开头部分。").into_owned());
    }
    if content.format == Some(body::Format::Protobuf) {
        footer.push(t("按 Protobuf 解析，没有 .proto：只有字段编号，类型是推测的。").into_owned());
    }
    let image = (content.kind == body::Kind::Image).then(|| super::hex::preview_image(&content.bytes)).flatten();
    Some(Body {
        state: match content.kind {
            body::Kind::Text => BodyState::Text,
            body::Kind::Image => BodyState::Image,
            body::Kind::Binary => BodyState::Binary,
        },
        caption: format!("{} · {}", size(wire), t(type_label(&content, content_type))),
        cut: content.kind == body::Kind::Text && content.is_cut(),
        kept: size(content.bytes.len() as i64),
        preview: if content.kind == body::Kind::Text { content.preview } else { String::new() },
        image,
        footer: footer.join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn exchange() -> MitmExchange {
        serde_json::from_value(serde_json::json!({
            "id":1,"start":"2026-11-18T00:00:00Z","method":"POST",
            "url":"https://example.invalid/changed?a=1","original-url":"https://example.invalid/original",
            "proto":"HTTP/1.1","status":200,"reason":"OK","route":{"rule":"DOMAIN","rule-payload":"example.invalid","chains":["香港 01","Proxy"]},"ttfb":1100,"duration":1250,
            "request-size":3,"response-size":4,"connection-id":9,
            "request-header":{"Content-Type":["text/plain"],"X-Repeated":["one","two"]},
            "response-header":{"Content-Type":["text/plain"]},
            "actions":[{"kind":"map-local","phase":"response","detail":"fixture","module":"演示"},
                       {"kind":"header-rewrite","phase":"request","detail":"header-del Cookie"},
                       {"kind":"header-rewrite","phase":"answer","detail":"odd line"}]
        })).unwrap()
    }
    fn body(text: &[u8]) -> MitmBody {
        MitmBody { data: super::super::base64::encode(text), ..Default::default() }
    }
    fn value<'a>(view: &'a Detail, title: &str) -> Option<&'a str> {
        view.info.iter().find(|r| r.title == title).map(|r| r.value.as_str())
    }

    #[test]
    fn a_finished_request_reads_in_upstream_sections() {
        let e = exchange();
        assert_eq!(e.connection_id, Some(9));
        let view = Detail::from_exchange(&e, &body(b"req"), &body(b"resp"));
        assert_eq!((view.method.as_str(), view.path.as_str()), ("POST", "/changed?a=1"));
        assert_eq!(view.labels, [("200 OK".to_string(), "success"), ("1.2 s".into(), ""), ("4.0 B".into(), "")]);
        assert_eq!(value(&view, "原 URL"), Some("https://example.invalid/original"));
        assert_eq!(value(&view, "规则"), Some("DOMAIN(example.invalid)"));
        assert_eq!(value(&view, "代理链"), Some("Proxy → 香港 01"));
        assert_eq!(value(&view, "请求体"), Some("3.0 B"));
        assert_eq!(view.info.iter().find(|r| r.title == "状态").unwrap().tone, "success");
        assert_eq!(view.timing, Some((1100, 1250)));
        let rules: Vec<_> = view.rules.iter().map(|r| (r.title.as_str(), r.detail.as_str(), r.labels.join("|"))).collect();
        assert_eq!(
            rules,
            [
                ("本地映射", "fixture", "响应|来自 演示".to_string()),
                ("Header 重写", "删除 Cookie", "请求".into()),
                ("Header 重写", "odd line", "answer".into()),
            ]
        );
        let headers: Vec<_> = view.request.headers.iter().map(|r| (r.title.as_str(), r.value.as_str())).collect();
        assert_eq!(headers, [("Content-Type", "text/plain"), ("X-Repeated", "one"), ("X-Repeated", "two")]);
        let sent = view.request.body.unwrap();
        assert_eq!((sent.state, sent.preview.as_str(), sent.caption.as_str(), sent.kept.as_str()), (BodyState::Text, "req", "3.0 B · 文本", "3.0 B"));
        assert_eq!(view.response.body.unwrap().preview, "resp");
    }

    #[test]
    fn a_pending_request_shows_no_times_and_does_not_decode_its_body() {
        let mut e = exchange();
        (e.pending, e.status) = (true, 0);
        e.response_header.clear();
        e.response_size = 0;
        let view = Detail::from_exchange(&e, &MitmBody { data: "invalid-base64".into(), ..Default::default() }, &MitmBody::default());
        assert_eq!(value(&view, "状态"), Some("进行中"));
        assert_eq!((view.timing, value(&view, "响应体")), (None, None));
        assert_eq!(view.request.body.unwrap().state, BodyState::Pending);
        assert_eq!((view.response.body, view.response.empty.as_str()), (None, "进行中"));
    }

    #[test]
    fn a_body_tells_what_was_not_kept_or_not_decoded() {
        let mut e = exchange();
        let truncated = MitmBody { truncated: true, ..Default::default() };
        let coded = MitmBody { data: super::super::base64::encode(&[0, 1, 2, 255]), encoding: "zstd".into(), truncated: true };
        let view = Detail::from_exchange(&e, &truncated, &coded);
        assert_eq!(view.request.body.unwrap().state, BodyState::NotKept);
        let got = view.response.body.unwrap();
        assert_eq!((got.state, got.kept.as_str()), (BodyState::Binary, "4.0 B"));
        assert_eq!(got.footer, "无法解码 zstd，显示的是传输时的原始数据。");
        // Neither kept nor marked as cut: the headers stand alone.
        assert_eq!(Detail::from_exchange(&e, &MitmBody::default(), &MitmBody::default()).request.body, None);
        let long = "行\n".repeat(200);
        e.error = "reset".into();
        let view = Detail::from_exchange(&e, &body(long.as_bytes()), &MitmBody::default());
        assert!(view.request.body.unwrap().cut);
        assert_eq!(view.labels[1], ("reset".to_string(), "error"));
    }
}
