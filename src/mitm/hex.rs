//! Frozen body data for upstream mitm_body.dart::MitmBodySection / _MitmHexView.
use super::{body, MitmBody, MitmExchange};
use anyhow::{ensure, Result};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct View {
    pub sequence: u64,
    /// UI request identity; empty retains direct-tool compatibility.
    pub ticket: String,
    pub title: String,
    pub footer: String,
    pub bytes: Arc<[u8]>,
    pub kind: body::Kind,
    pub text: Arc<str>,
    pub language: Option<body::Language>,
    pub image: Option<PreviewImage>,
    pub show_content: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

pub fn preview_image(bytes: &[u8]) -> Option<PreviewImage> {
    let reader = || {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()
    };
    let (width, height) = reader()?.into_dimensions().ok()?;
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || u64::from(width) * u64::from(height) > 16 * 1024 * 1024
    {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let mut reader = reader()?;
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    // Keep a two-times-density preview for the upstream 240px display height.
    // The original encoded bytes remain intact for hex and Base64.
    let decoded = if width > 2048 || height > 480 {
        decoded.thumbnail(2048, 480)
    } else {
        decoded
    };
    let rgba = decoded.into_rgba8();
    Some(PreviewImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw().into(),
    })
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
            ticket: String::new(),
            title: if response {
                "响应正文"
            } else {
                "请求正文"
            }
            .into(),
            footer: footer.join("\n"),
            kind: content.kind,
            image: if content.kind == body::Kind::Image {
                preview_image(&content.bytes)
            } else {
                None
            },
            bytes: content.bytes.into(),
            // EditorPage -> CodeForgeDocument normalizes CRLF before searching.
            // Keep bare CR and the captured bytes unchanged, like the source.
            text: if content.text.contains('\r') {
                content.text.replace("\r\n", "\n").into()
            } else {
                content.text.into()
            },
            language: content.language,
            show_content: false,
        })
    }

    /// A cancelled old UI request must not release a newer frozen body.
    pub fn discard_if_ticket(current: &mut Option<Arc<Self>>, ticket: &str) -> bool {
        if current.as_ref().is_some_and(|view| view.ticket==ticket) {
            *current=None;
            true
        } else {false}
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
    #[test]
    fn cancelling_an_old_sheet_body_does_not_discard_a_newer_snapshot() {
        let exchange:super::MitmExchange=serde_json::from_value(serde_json::json!({"id":1,"start":"fixture"})).unwrap();
        let body=super::MitmBody {data:super::super::base64::encode(b"frozen"),..Default::default()};
        let mut view=super::View::new(1,&exchange,&body,true).unwrap();view.ticket="new-request".into();
        let mut current=Some(std::sync::Arc::new(view));
        assert!(!super::View::discard_if_ticket(&mut current,"old-request"));
        assert_eq!(current.as_ref().unwrap().base64("1").unwrap(),body.data);
        assert!(super::View::discard_if_ticket(&mut current,"new-request"));
        assert!(current.is_none());
        assert!(!super::View::discard_if_ticket(&mut current,"new-request"));
    }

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
        assert!(
            view.text.contains("\n"),
            "JSON presentation should be formatted separately"
        );
        assert!(view.footer.contains("截断"));
        assert!(view.base64("8").is_err());
        let mut pending = exchange;
        pending.pending = true;
        assert!(View::new(8, &pending, &body, true).is_err());
    }

    #[test]
    fn full_text_is_not_limited_to_detail_preview_and_undecoded_data_stays_binary() {
        let exchange:MitmExchange = serde_json::from_value(serde_json::json!({"id":1,"start":"fixture","response-header":{"Content-Type":["text/plain; charset=utf-8"]}})).unwrap();
        let original = "正文\n".repeat(12_000);
        let mut data = MitmBody {
            data: super::super::base64::encode(original.as_bytes()),
            ..Default::default()
        };
        let view = View::new(1, &exchange, &data, true).unwrap();
        assert_eq!(&*view.text, original);
        assert!(view.text.chars().count() > 24_000);
        assert_eq!(view.kind, body::Kind::Text);
        data.encoding = "unknown-compression".into();
        let encoded = View::new(2, &exchange, &data, true).unwrap();
        assert_eq!(encoded.kind, body::Kind::Binary);
        assert!(encoded.text.is_empty());
        assert!(encoded.footer.contains("unknown-compression"));
    }

    #[test]
    fn image_preview_decodes_alpha_without_changing_source_and_corrupt_images_fall_back() {
        use image::ImageEncoder;
        let exchange:MitmExchange = serde_json::from_value(serde_json::json!({"id":1,"start":"fixture","response-header":{"Content-Type":["image/png"]}})).unwrap();
        let rgba = [255, 0, 0, 255, 0, 0, 255, 80];
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&rgba, 2, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let data = MitmBody {
            data: super::super::base64::encode(&png),
            ..Default::default()
        };
        let view = View::new(3, &exchange, &data, true).unwrap();
        let preview = view.image.as_ref().unwrap();
        assert_eq!((preview.width, preview.height), (2, 1));
        assert_eq!(&*preview.rgba, rgba);
        assert_eq!(&*view.bytes, png);
        assert_eq!(view.base64("3").unwrap(), data.data);
        let broken = MitmBody {
            data: super::super::base64::encode(b"not an image"),
            ..Default::default()
        };
        let view = View::new(4, &exchange, &broken, true).unwrap();
        assert!(view.image.is_none());
        assert_eq!(&*view.bytes, b"not an image");
    }

    #[test]
    fn oversized_preview_falls_back_and_thumbnail_keeps_original_bytes_for_export() {
        use image::ImageEncoder;
        let encode = |width, height| {
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(
                    &vec![200; (width * height * 4) as usize],
                    width,
                    height,
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
            png
        };
        assert!(preview_image(&encode(8193, 1)).is_none());
        let preview = preview_image(&encode(8, 960)).unwrap();
        assert_eq!(preview.height, 480);
        assert_eq!(preview.width, 4);
    }
}
