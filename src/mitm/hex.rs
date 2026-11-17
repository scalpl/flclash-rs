//! Frozen body data for upstream mitm_body.dart::_MitmHexView.
use super::{body, MitmBody, MitmExchange};
use anyhow::{ensure, Result};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct View {
    pub sequence: u64,
    pub title: String,
    pub footer: String,
    pub bytes: Arc<[u8]>,
}

impl View {
    pub fn new(
        sequence: u64,
        exchange: &MitmExchange,
        data: &MitmBody,
        response: bool,
    ) -> Result<Self> {
        ensure!(!exchange.pending, "交换仍在进行中，请结束后查看正文");
        let headers = if response {
            &exchange.response_header
        } else {
            &exchange.request_header
        };
        let content = body::read(data, body::header_value(headers, "content-type"));
        ensure!(!content.bytes.is_empty(), "正文未被保留或为空");
        let mut footer = Vec::new();
        if !content.encoding.is_empty() {
            footer.push(format!("正文尚未解码：{}", content.encoding));
        } else if content.truncated {
            footer.push("正文已截断；这里只能查看和复制已捕获的字节。".into());
        }
        if content.format == Some(body::Format::Protobuf) {
            footer.push("Protobuf 结构为无 schema 推测，十六进制保留实际字节。".into());
        }
        Ok(Self {
            sequence,
            title: if response {
                "响应正文"
            } else {
                "请求正文"
            }
            .into(),
            footer: footer.join("\n"),
            bytes: content.bytes.into(),
        })
    }

    pub fn base64(&self, sequence: &str) -> Result<String> {
        ensure!(
            sequence == self.sequence.to_string(),
            "正文已切换，请重新确认复制"
        );
        Ok(super::base64::encode(&self.bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_uses_frozen_wire_bytes_instead_of_formatted_json_and_rejects_stale_confirmation() {
        let exchange: MitmExchange = serde_json::from_value(serde_json::json!({
            "id":1,"start":"2026-11-18","response-header":{"Content-Type":["application/json"]}
        }))
        .unwrap();
        let wire = b"{\"raw\":1}";
        let body = MitmBody {
            data: super::super::base64::encode(wire),
            truncated: true,
            encoding: String::new(),
        };
        let view = View::new(7, &exchange, &body, true).unwrap();
        assert_eq!(&*view.bytes, wire);
        assert_eq!(view.base64("7").unwrap(), body.data);
        assert!(view.footer.contains("截断"));
        assert!(view.base64("8").is_err());
        let mut pending = exchange;
        pending.pending = true;
        assert!(View::new(8, &pending, &body, true).is_err());
    }
}
