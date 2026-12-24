//! Presentation adapter for upstream mitm_exchanges.dart's three detail tabs.
//! Read a single capture snapshot so eviction cannot mix headers and bodies.
use super::{feed::Feed, MitmBody, MitmExchange};

/// intl_zh_CN.arb:httpRequestCleared.
pub const CLEARED_MESSAGE: &str = "这条请求的记录已清除";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub overview: String,
    pub request: String,
    pub response: String,
}

impl Detail {
    pub fn load(capture: &Feed, id: i64) -> Option<(MitmExchange, Self)> {
        let (exchange, request, response) = capture.snapshot(id)?;
        let view = Self::from_exchange(&exchange, request, response);
        Some((exchange, view))
    }

    fn from_exchange(exchange: &MitmExchange, request: MitmBody, response: MitmBody) -> Self {
        let mut overview = String::from("基本信息\n");
        let mut field = |name: &str, value: &str| {
            if !value.is_empty() {
                overview.push_str(&format!("{name}：{value}\n"));
            }
        };
        field("URL", &exchange.url);
        if exchange.original_url != exchange.url {
            field("原始 URL", &exchange.original_url);
        }
        field("方法", &exchange.method);
        field("协议", &exchange.proto);
        field(
            "状态",
            &if exchange.status != 0 {
                format!("{} {}", exchange.status, exchange.reason).trim_end().to_owned()
            } else if exchange.pending {
                "进行中".into()
            } else {
                String::new()
            },
        );
        field("错误", &exchange.error);
        if let Some(route) = &exchange.route {
            let rule = if route.rule_payload.is_empty() || route.rule.is_empty() {
                route.rule.clone()
            } else {
                format!("{}({})", route.rule, route.rule_payload)
            };
            field("规则", &rule);
            field("代理链", &route.chains.iter().rev().map(String::as_str).collect::<Vec<_>>().join(" → "));
        }
        field("创建时间", &exchange.start);
        if exchange.status != 0 {
            field("首字节耗时", &millis(exchange.ttfb));
        }
        if !exchange.pending {
            field("耗时", &millis(exchange.duration));
        }
        if exchange.request_size > 0 {
            field("请求正文", &format!("{} B", exchange.request_size));
        }
        field("响应正文", &format!("{} B", exchange.response_size));
        overview.push_str("\n匹配规则\n");
        if exchange.actions.is_empty() {
            overview.push_str("（无）\n");
        }
        for action in &exchange.actions {
            let kind = match action.kind.as_str() {
                "url-rewrite" => "URL 重写",
                "header-rewrite" => "头重写",
                "body-rewrite" => "正文重写",
                "request-body-mock" => "请求体替换",
                "map-local" => "本地映射",
                "script" => "脚本",
                other => other,
            };
            let phase = match action.phase.as_str() {
                "request" => "请求",
                "response" => "响应",
                "answer" => "应答",
                other => other,
            };
            overview.push_str(&format!("{kind}  {phase}  {}", action.detail));
            if !action.module.is_empty() {
                overview.push_str("  ");
                overview.push_str(&format!("来自 {}", action.module));
            }
            overview.push('\n');
        }
        Self {
            overview: bounded(overview),
            request: side(exchange, request, false),
            response: side(exchange, response, true),
        }
    }
}

pub(super) fn millis(value: i64) -> String {
    if value < 1000 {
        format!("{value} ms")
    } else {
        format!("{:.1} s", value as f64 / 1000.0)
    }
}

fn bounded(text: String) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(24_000).collect();
    if chars.next().is_some() {
        prefix + "\n（预览已截断；可通过复制 / 导出获取已捕获内容）"
    } else {
        prefix
    }
}

fn side(exchange: &MitmExchange, body: MitmBody, response: bool) -> String {
    let (label, headers, size) = if response {
        ("响应", &exchange.response_header, exchange.response_size)
    } else {
        ("请求", &exchange.request_header, exchange.request_size)
    };
    let mut text = format!("{label}头\n");
    super::proxy::append_headers(&mut text, headers);
    // Upstream only fetches a body after the exchange has ended and size > 0.
    if size > 0 {
        text.push_str(&format!("\n{label}正文\n"));
        if exchange.pending {
            text.push_str("进行中\n");
        } else {
            super::proxy::append_body(&mut text, Some(body), headers);
        }
    } else if headers.is_empty() {
        text = if exchange.pending {
            "进行中".into()
        } else {
            format!("暂无{label}")
        };
    }
    bounded(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn exchange() -> MitmExchange {
        serde_json::from_value(serde_json::json!({
            "id":1,"start":"2026-11-18T00:00:00Z","method":"POST",
            "url":"https://example.invalid/changed","original-url":"https://example.invalid/original",
            "proto":"HTTP/1.1","status":200,"reason":"OK","route":{"rule":"DOMAIN","rule-payload":"example.invalid","chains":["香港 01","Proxy"]},"ttfb":1100,"duration":1250,
            "request-size":3,"response-size":4,
            "request-header":{"Content-Type":["text/plain"],"X-Repeated":["one","two"]},
            "response-header":{"Content-Type":["text/plain"]},
            "actions":[{"kind":"map-local","phase":"response","detail":"fixture","module":"演示"}]
        })).unwrap()
    }
    #[test]
    fn tabs_keep_overview_headers_and_bodies_separate_and_repeat_header_values() {
        let view = Detail::from_exchange(
            &exchange(),
            MitmBody {
                data: super::super::base64::encode(b"req"),
                ..Default::default()
            },
            MitmBody {
                data: super::super::base64::encode(b"resp"),
                ..Default::default()
            },
        );
        assert!(view
            .overview
            .contains("原始 URL：https://example.invalid/original"));
        assert!(view.overview.contains("首字节耗时：1.1 s"));
        assert!(view.overview.contains("本地映射  响应  fixture  来自 演示"));
        assert!(view.overview.contains("状态：200 OK"));
        assert!(view.overview.contains("规则：DOMAIN(example.invalid)\n代理链：Proxy → 香港 01"));
        assert!(!view.overview.contains("X-Repeated"));
        assert!(view.request.contains("X-Repeated: one\nX-Repeated: two"));
        assert!(view.request.contains("\nreq\n"));
        assert!(!view.request.contains("\nresp\n"));
        assert!(view.response.contains("\nresp\n"));
    }
    #[test]
    fn pending_body_is_not_decoded_and_finished_times_are_not_invented() {
        let mut e = exchange();
        e.pending = true;
        e.status = 0;
        let view = Detail::from_exchange(
            &e,
            MitmBody {
                data: "invalid-base64".into(),
                ..Default::default()
            },
            MitmBody::default(),
        );
        assert!(view.overview.contains("状态：进行中"));
        assert!(!view.overview.contains("耗时："));
        assert!(view.request.contains("请求正文\n进行中"));
        assert!(!view.request.contains("invalid-base64"));
    }
    #[test]
    fn preview_boundaries_are_unicode_safe_and_explicit() {
        let text = bounded("测".repeat(24_001));
        assert!(text.starts_with(&"测".repeat(24_000)));
        assert!(text.ends_with("（预览已截断；可通过复制 / 导出获取已捕获内容）"));
    }
}
