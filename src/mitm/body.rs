//! FlClash `lib/common/mitm_body.dart`: a captured body made ready to show.
//! Protobuf / gRPC formatting follows `lib/common/mitm_protobuf.dart`.
use super::base64;
use super::MitmBody;
use regex::Regex;
use std::sync::OnceLock;

const PREVIEW_LINES: usize = 30;
const PREVIEW_CHARS: usize = 3000;
const MAX_CONTROL_SHARE: f64 = 0.01;
const CHARSET_SNIFF_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
    Binary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Plain,
    Protobuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Text,
    Json,
    JavaScript,
    Xml,
}

/// A captured body made ready to show: text, indented when it is JSON, or the
/// bytes of an image or of anything that does not read as text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub kind: Kind,
    pub bytes: Vec<u8>,
    pub text: String,
    /// The start of `text` a detail page shows in place.
    pub preview: String,
    pub language: Option<Language>,
    pub truncated: bool,
    /// The coding the Core could not undo, empty when it was decoded.
    pub encoding: String,
    pub format: Option<Format>,
    /// A charset the text is declared in, which only the Core can read.
    pub charset: String,
}

impl Default for Kind {
    fn default() -> Self {
        Kind::Binary
    }
}

impl Content {
    pub fn is_cut(&self) -> bool {
        self.preview.chars().count() < self.text.chars().count()
    }
}

pub fn read(body: &MitmBody, content_type: &str) -> Content {
    let bytes = base64::decode(&body.data);
    let mime = mime_of(content_type);
    if !body.encoding.is_empty() {
        return Content {
            kind: Kind::Binary,
            bytes,
            truncated: body.truncated,
            encoding: body.encoding.clone(),
            ..Content::default()
        };
    }
    if mime.starts_with("image/") && !mime.contains("svg") {
        return Content {
            kind: Kind::Image,
            bytes,
            truncated: body.truncated,
            ..Content::default()
        };
    }
    let parsed = if mime.starts_with("application/grpc") {
        super::protobuf::grpc(&bytes, body.truncated)
    } else if mime.contains("proto") {
        super::protobuf::text(&bytes, body.truncated, false)
    } else {
        None
    };
    if let Some(text) = parsed {
        return protobuf_content(bytes, text, body.truncated);
    }
    let charset = declared_charset(&bytes, content_type, &mime);
    match utf8_text(&bytes, body.truncated).and_then(|text| readable_text(&text)) {
        Some(text) => text_content(bytes, &text, &mime, body.truncated, &charset),
        None if !charset.is_empty() => Content {
            kind: Kind::Binary,
            bytes,
            truncated: body.truncated,
            charset,
            ..Content::default()
        },
        None => {
            if !body.truncated && (mime.is_empty() || mime == "application/octet-stream") {
                if let Some(text) = super::protobuf::text(&bytes, false, true) {
                    protobuf_content(bytes, text, false)
                } else {
                    Content {
                        kind: Kind::Binary,
                        bytes,
                        truncated: body.truncated,
                        ..Content::default()
                    }
                }
            } else {
                Content {
                    kind: Kind::Binary,
                    bytes,
                    truncated: body.truncated,
                    ..Content::default()
                }
            }
        }
    }
}
fn protobuf_content(bytes: Vec<u8>, text: String, truncated: bool) -> Content {
    Content {
        kind: Kind::Text,
        bytes,
        preview: preview_of(&text),
        text,
        language: Some(Language::Text),
        truncated,
        format: Some(Format::Protobuf),
        ..Content::default()
    }
}

/// `content` once the Core has read its declared charset into UTF-8.
pub fn read_charset_text(content: &Content, utf8_bytes: &[u8], content_type: &str) -> Content {
    let text = String::from_utf8_lossy(utf8_bytes).into_owned();
    let Some(text) = readable_text(&text) else {
        return content.clone();
    };
    let mut next = text_content(
        content.bytes.clone(),
        &text,
        &mime_of(content_type),
        content.truncated,
        "",
    );
    next.kind = Kind::Text;
    next
}

fn mime_of(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn text_content(bytes: Vec<u8>, text: &str, mime: &str, truncated: bool, charset: &str) -> Content {
    let language = language_of(mime, text);
    let shown = if language == Language::Json {
        indented(text)
    } else {
        text.to_string()
    };
    Content {
        kind: Kind::Text,
        bytes,
        preview: preview_of(&shown),
        text: shown,
        language: Some(language),
        truncated,
        charset: charset.to_string(),
        ..Content::default()
    }
}

fn charset_in_type() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r#"(?i)charset\s*=\s*["']?([\w.:-]+)"#).unwrap())
}

fn charset_in_markup() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?i)<(?:meta[^>]+charset|\?xml[^>]+encoding)\s*=\s*["']?([\w.:-]+)"#).unwrap()
    })
}

/// Empty for UTF-8. Pages often declare it only in their markup, which HTML
/// keeps to the first 1024 bytes.
fn declared_charset(bytes: &[u8], content_type: &str, mime: &str) -> String {
    let mut captured = charset_in_type()
        .captures(content_type)
        .and_then(|captures| captures.get(1))
        .map(|found| found.as_str().to_ascii_lowercase());
    if captured.is_none() && (mime.is_empty() || mime.contains("ml")) {
        let head = &bytes[..bytes.len().min(CHARSET_SNIFF_BYTES)];
        let latin1: String = head.iter().map(|byte| *byte as char).collect();
        captured = charset_in_markup()
            .captures(&latin1)
            .and_then(|captures| captures.get(1))
            .map(|found| found.as_str().to_ascii_lowercase());
    }
    match captured.as_deref() {
        Some("utf-8" | "utf8" | "us-ascii" | "ascii") | None => String::new(),
        Some(charset) => charset.to_string(),
    }
}

/// Null for bytes that are not UTF-8 or carry control characters.
pub fn text_of(bytes: &[u8], truncated: bool) -> Option<String> {
    let text = utf8_text(bytes, truncated)?;
    if text.chars().any(is_control) {
        return None;
    }
    Some(text)
}

/// A body whose text `text_of` would not hand back is copied as base64.
pub fn copy_text(body: &MitmBody) -> String {
    if !body.encoding.is_empty() {
        return body.data.clone();
    }
    text_of(&base64::decode(&body.data), body.truncated).unwrap_or_else(|| body.data.clone())
}

fn utf8_text(bytes: &[u8], truncated: bool) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        // A body cut at the limit can end inside a character.
        Err(_) if truncated => Some(String::from_utf8_lossy(bytes).into_owned()),
        Err(_) => None,
    }
}

fn is_control(character: char) -> bool {
    (character as u32) < 0x20 && !matches!(character, '\t' | '\n' | '\r')
}

/// Logs carry stray colour codes; a NUL or a denser run is a binary format that
/// happens to be valid UTF-8.
fn readable_text(text: &str) -> Option<String> {
    let mut controls = 0usize;
    for character in text.chars() {
        if character == '\0' {
            return None;
        }
        if is_control(character) {
            controls += 1;
        }
    }
    if controls == 0 {
        return Some(text.to_string());
    }
    let length = text.chars().count();
    if controls as f64 > length as f64 * MAX_CONTROL_SHARE {
        return None;
    }
    Some(
        text.chars()
            .map(|character| if is_control(character) { '\u{fffd}' } else { character })
            .collect(),
    )
}

pub fn header_value<'a>(header: &'a std::collections::BTreeMap<String, Vec<String>>, name: &str) -> &'a str {
    let lower = name.to_lowercase();
    header
        .iter()
        .find(|(key, values)| key.to_lowercase() == lower && !values.is_empty())
        .map(|(_, values)| values[0].as_str())
        .unwrap_or("")
}

fn language_of(mime: &str, text: &str) -> Language {
    if mime.contains("json") {
        return Language::Json;
    }
    if mime.contains("javascript") || mime.contains("ecmascript") {
        return Language::JavaScript;
    }
    if mime.contains("xml") || mime.contains("html") {
        return Language::Xml;
    }
    let start = text.trim_start();
    if mime.is_empty() && (start.starts_with('{') || start.starts_with('[')) {
        return Language::Json;
    }
    Language::Text
}

fn indented(text: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string()),
        Err(_) => text.to_string(),
    }
}

fn preview_of(text: &str) -> String {
    let mut end = text.chars().count().min(PREVIEW_CHARS);
    let mut lines = 0;
    for (index, character) in text.chars().enumerate().take(end) {
        if character == '\n' {
            lines += 1;
            if lines == PREVIEW_LINES {
                end = index;
                break;
            }
        }
    }
    text.chars().take(end).collect()
}

pub fn hex_offset_digits(length: usize) -> usize {
    6.max(format!("{length:x}").len())
}

pub fn hex_line_length(length: usize, per_line: usize) -> usize {
    hex_offset_digits(length) + 2 + per_line * 3 + 1 + per_line
}

pub fn hex_line(bytes: &[u8], offset: usize, per_line: usize) -> String {
    let digits = hex_offset_digits(bytes.len());
    let end = (offset + per_line).min(bytes.len());
    let mut hex = String::with_capacity(per_line * 3);
    let mut ascii = String::with_capacity(per_line);
    for index in offset..offset + per_line {
        if index >= end {
            hex.push_str("   ");
            continue;
        }
        let byte = bytes[index];
        hex.push_str(&format!("{byte:02x} "));
        ascii.push(if (0x20..0x7f).contains(&byte) {
            byte as char
        } else {
            '.'
        });
    }
    format!("{offset:0digits$x}  {hex} {ascii}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(bytes: &[u8], truncated: bool, encoding: &str) -> MitmBody {
        MitmBody {
            data: base64::encode(bytes),
            truncated,
            encoding: encoding.into(),
        }
    }

    fn read_bytes(bytes: &[u8], content_type: &str) -> Content {
        read(&body(bytes, false, ""), content_type)
    }

    #[test]
    fn upstream_protobuf_mime_guessing_and_truncation_reach_body_previews() {
        let bytes = &[8, 0x96, 1, 0x12, 2, b'h', b'i', 0x1a, 2, 8, 2];
        let shown = "1: 150\n2: \"hi\"\n3 {\n  1: 2\n}";
        for mime in ["application/x-protobuf", "application/octet-stream", ""] {
            let content = read_bytes(bytes, mime);
            assert_eq!(content.format, Some(Format::Protobuf));
            assert_eq!(content.text, shown);
            assert_eq!(content.preview, shown);
        }
        assert_eq!(read_bytes(bytes, "font/woff2").kind, Kind::Binary);
        assert_eq!(read_bytes(&[255, 255, 255], "").kind, Kind::Binary);
        let cut = read(&body(&bytes[..6], true, ""), "application/protobuf");
        assert_eq!(cut.text, "1: 150");
        assert!(cut.truncated);
        assert_ne!(
            read(&body(bytes, true, ""), "application/octet-stream").format,
            Some(Format::Protobuf)
        );
        assert_eq!(
            read(&body(bytes, false, "gzip"), "application/protobuf").kind,
            Kind::Binary
        );
    }
    #[test]
    fn grpc_body_preview_is_decoded_while_copy_stays_original_wire_data() {
        let captured = body(&[0, 0, 0, 0, 2, 8, 1], false, "");
        let content = read(&captured, "application/grpc-web+proto");
        assert_eq!(content.format, Some(Format::Protobuf));
        assert_eq!(content.text, "# 1\n1: 1");
        assert_eq!(copy_text(&captured), captured.data);
    }

    #[test]
    fn json_is_indented_by_its_type_or_by_how_it_starts() {
        for content_type in ["application/json; charset=utf-8", ""] {
            let content = read_bytes(br#"{"a":[1]}"#, content_type);
            assert_eq!(content.kind, Kind::Text);
            assert_eq!(content.language, Some(Language::Json));
            assert_eq!(content.text, "{\n  \"a\": [\n    1\n  ]\n}");
        }
        let cut = read(&body(b"{\"a\":", true, ""), "application/json");
        assert_eq!(cut.text, "{\"a\":");
        assert!(cut.truncated);
    }

    #[test]
    fn text_takes_the_highlighting_of_its_type() {
        assert_eq!(
            read_bytes(b"<p/>", "text/html").language,
            Some(Language::Xml)
        );
        assert_eq!(
            read_bytes(b"f()", "application/javascript").language,
            Some(Language::JavaScript)
        );
        assert_eq!(
            read_bytes(b"a=1", "text/plain").language,
            Some(Language::Text)
        );
    }

    #[test]
    fn a_body_cut_inside_a_character_still_reads_as_text() {
        let bytes = "名字".as_bytes();
        let content = read(&body(&bytes[..4], true, ""), "");
        assert_eq!(content.kind, Kind::Text);
        assert!(content.text.starts_with('名'));
        assert_eq!(
            read_bytes(&bytes[..4], "").kind,
            Kind::Binary,
            "a whole body that is not UTF-8 is not text"
        );
    }

    #[test]
    fn images_control_bytes_and_undecoded_codings_keep_their_bytes() {
        assert_eq!(read_bytes(&[0x89, 0x50], "image/png").kind, Kind::Image);
        assert_eq!(read_bytes(b"<svg/>", "image/svg+xml").kind, Kind::Text);
        assert_eq!(read_bytes(b"A\0B", "").kind, Kind::Binary);
        let undecoded = read(&body(b"abc", false, "compress"), "");
        assert_eq!(undecoded.kind, Kind::Binary);
        assert_eq!(undecoded.encoding, "compress");
    }

    #[test]
    fn stray_control_characters_read_as_text_shown_replaced() {
        let mut log = vec![b'a'; 200];
        log.push(0x1b);
        log.extend(std::iter::repeat(b'b').take(200));
        let content = read_bytes(&log, "");
        assert_eq!(content.kind, Kind::Text);
        let expected = format!("{}\u{fffd}{}", "a".repeat(200), "b".repeat(200));
        assert_eq!(content.text, expected);
        assert_eq!(text_of(&log, false), None, "an export keeps exact bytes");
    }

    #[test]
    fn a_nul_or_a_dense_run_of_control_characters_is_binary() {
        let mut dense = vec![b'a'; 500];
        dense.push(0);
        assert_eq!(read_bytes(&dense, "").kind, Kind::Binary);
        assert_eq!(read_bytes(&[0x08, 0x01, 0x12, 0x03, 0x61], "").kind, Kind::Binary);
    }

    #[test]
    fn a_hex_line_lines_up_its_columns_a_short_last_line_included() {
        let bytes = [0x41, 0x00, 0xff, 0x7e, 0x20];
        assert_eq!(hex_line(&bytes, 0, 4), "000000  41 00 ff 7e  A..~");
        assert_eq!(
            hex_line(&bytes, 4, 4),
            format!("000004  20{}", " ".repeat(12))
        );
        assert_eq!(hex_line_length(bytes.len(), 4), 6 + 2 + 12 + 1 + 4);
        assert_eq!(hex_line_length(1 << 28, 4), 8 + 2 + 12 + 1 + 4);
    }

    #[test]
    fn a_declared_charset_is_left_for_the_core_to_read() {
        let gbk = [0xc4, 0xe3, 0xba, 0xc3];
        assert_eq!(read_bytes(&gbk, "text/plain; charset=GBK").charset, "gbk");
        assert_eq!(read_bytes(&gbk, "text/plain").charset, "");
        assert_eq!(read_bytes(b"a", "text/plain; charset=utf-8").charset, "");
        let meta = b"<meta charset=\"big5\">".to_vec();
        assert_eq!(read_bytes(&meta, "text/html").charset, "big5");
    }

    #[test]
    fn the_text_read_by_the_core_takes_the_place_of_the_bytes() {
        let gbk = [0xc4, 0xe3, 0xba, 0xc3];
        let content = read(&body(&gbk, false, ""), "text/plain; charset=gbk");
        let read = read_charset_text(&content, "你好".as_bytes(), "text/plain; charset=gbk");
        assert_eq!(read.kind, Kind::Text);
        assert_eq!(read.text, "你好");
        assert_eq!(read.bytes, gbk);
    }

    #[test]
    fn the_preview_stops_at_its_line_limit() {
        let text = (0..100)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let content = read_bytes(text.as_bytes(), "text/plain");
        assert_eq!(content.preview.split('\n').count(), 30);
        assert!(content.is_cut());
        assert!(!read_bytes(b"short", "").is_cut());
    }

    #[test]
    fn a_header_is_found_whatever_its_case() {
        let mut header = std::collections::BTreeMap::new();
        header.insert("content-type".to_string(), vec!["text/plain".to_string()]);
        assert_eq!(header_value(&header, "Content-Type"), "text/plain");
        assert_eq!(header_value(&header, "Content-Length"), "");
        assert_eq!(copy_text(&body(b"hi", false, "")), "hi");
        assert_eq!(
            copy_text(&body(&[0x41, 0x00], false, "")),
            base64::encode(&[0x41, 0x00])
        );
        assert_eq!(copy_text(&body(b"abc", false, "compress")), base64::encode(b"abc"));
    }
}
