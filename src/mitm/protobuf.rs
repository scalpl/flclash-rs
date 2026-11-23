//! Schema-free Protobuf and framed gRPC previews, port of
//! lib/common/mitm_protobuf.dart at be847366.
use std::fmt::Write;
const MAX_DEPTH: usize = 16;
const MAX_HEX: usize = 256;
const MAX_GUESSED_FIELD: u64 = 1 << 16;
pub const GRPC_INFLATE_LIMIT: usize = 8 << 20;

pub fn text(bytes: &[u8], cut: bool, guessed: bool) -> Option<String> {
    let (text, max_field) = parse(bytes, 0, cut)?;
    if text.is_empty() || (guessed && max_field > MAX_GUESSED_FIELD) {
        None
    } else {
        Some(text.trim_end().into())
    }
}
fn varint(bytes: &[u8], offset: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..70).step_by(7) {
        let byte = *bytes.get(*offset)?;
        *offset += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}
fn printable(bytes: &[u8]) -> Option<&str> {
    if bytes
        .iter()
        .any(|b| *b < 0x20 && !matches!(*b, 9 | 10 | 13))
    {
        None
    } else {
        std::str::from_utf8(bytes).ok()
    }
}
fn hex(bytes: &[u8]) -> String {
    let mut out = String::from("<");
    for byte in bytes.iter().take(MAX_HEX) {
        write!(out, "{byte:02x}").unwrap();
    }
    if bytes.len() > MAX_HEX {
        write!(out, "… {} bytes", bytes.len()).unwrap();
    }
    out.push('>');
    out
}
fn parse(bytes: &[u8], depth: usize, cut: bool) -> Option<(String, u64)> {
    let mut offset = 0;
    let mut out = String::new();
    let mut max_field = 0;
    let indent = "  ".repeat(depth);
    while offset < bytes.len() {
        let field = (|| -> Option<(String, u64)> {
            let key = varint(bytes, &mut offset)?;
            let number = key >> 3;
            if number == 0 || number > 0x1fffffff {
                return None;
            }
            let shown = match key & 7 {
                0 => format!("{indent}{number}: {}\n", varint(bytes, &mut offset)?),
                1 => {
                    let end = offset.checked_add(8)?;
                    let value = u64::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?);
                    offset = end;
                    format!("{indent}{number}: 0x{value:016x}\n")
                }
                2 => {
                    let length: usize = varint(bytes, &mut offset)?.try_into().ok()?;
                    let end = offset.checked_add(length)?;
                    let body = bytes.get(offset..end)?;
                    offset = end;
                    if let Some(text) = printable(body) {
                        format!("{indent}{number}: {}\n", serde_json::to_string(text).ok()?)
                    } else if let Some((nested, _)) = (depth < MAX_DEPTH)
                        .then(|| parse(body, depth + 1, false))
                        .flatten()
                        .filter(|(text, _)| !text.is_empty())
                    {
                        format!("{indent}{number} {{\n{nested}{indent}}}\n")
                    } else {
                        format!("{indent}{number}: {}\n", hex(body))
                    }
                }
                5 => {
                    let end = offset.checked_add(4)?;
                    let value = u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?);
                    offset = end;
                    format!("{indent}{number}: 0x{value:08x}\n")
                }
                _ => return None,
            };
            Some((shown, number))
        })();
        match field {
            Some((shown, number)) => {
                out.push_str(&shown);
                max_field = max_field.max(number);
            }
            None => {
                return if cut && !out.is_empty() {
                    Some((out, max_field))
                } else {
                    None
                }
            }
        }
    }
    Some((out, max_field))
}
pub fn grpc(bytes: &[u8], truncated: bool) -> Option<String> {
    let mut offset = 0usize;
    let mut index = 0;
    let mut inflated = 0;
    let mut out = String::new();
    while bytes.len().saturating_sub(offset) >= 5 {
        let flag = bytes[offset];
        let length = u32::from_be_bytes(bytes[offset + 1..offset + 5].try_into().ok()?) as usize;
        let start = offset + 5;
        let end = start.checked_add(length)?;
        if end > bytes.len() {
            if truncated {
                break;
            } else {
                return None;
            }
        }
        let frame = &bytes[start..end];
        index += 1;
        writeln!(out, "# {index}").unwrap();
        if flag & 0x80 != 0 {
            let trailers: String = frame.iter().map(|b| char::from(*b)).collect();
            writeln!(out, "{}", trailers.trim()).unwrap();
        } else if flag & 1 != 0 {
            match gunzip(frame, GRPC_INFLATE_LIMIT - inflated) {
                Ok(message) => {
                    inflated += message.len();
                    writeln!(
                        out,
                        "{}",
                        text(&message, false, false).unwrap_or_else(|| hex(&message))
                    )
                    .unwrap();
                }
                Err(over_limit) => {
                    // v0.9.4 96b405f mitmGrpcOverLimit: set apart from a frame
                    // that is not gzip at all.
                    if over_limit {
                        writeln!(out, "解压后超过 {} MB，显示压缩数据", GRPC_INFLATE_LIMIT >> 20).unwrap();
                    }
                    writeln!(out, "{}", hex(frame)).unwrap();
                }
            }
        } else {
            writeln!(
                out,
                "{}",
                text(frame, false, false).unwrap_or_else(|| hex(frame))
            )
            .unwrap();
        }
        offset = end;
    }
    if index == 0 || (!truncated && offset != bytes.len()) {
        None
    } else {
        Some(out.trim_end().into())
    }
}
/// The inflated frame, or whether it failed by inflating past `limit`
/// rather than by not being gzip.
fn gunzip(frame: &[u8], limit: usize) -> Result<Vec<u8>, bool> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(frame)
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| false)?;
    if out.len() > limit {
        Err(true)
    } else {
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    const MESSAGE: &[u8] = &[8, 0x96, 1, 0x12, 2, b'h', b'i', 0x1a, 2, 8, 2];
    fn frame(flag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![flag];
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    }
    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }
    #[test]
    fn upstream_nested_message_and_cut_body_match() {
        assert_eq!(
            text(MESSAGE, false, false).as_deref(),
            Some("1: 150\n2: \"hi\"\n3 {\n  1: 2\n}")
        );
        assert_eq!(text(&MESSAGE[..6], true, false).as_deref(), Some("1: 150"));
        assert!(text(&MESSAGE[..6], false, false).is_none());
        assert!(text(&[0, 1], false, false).is_none());
        assert!(text(&[0xff; 11], false, false).is_none());
    }
    #[test]
    fn fixed_unsigned_text_first_and_hex_fallback_are_schema_free() {
        let mut bytes = vec![8];
        bytes.extend([0xff; 9]);
        bytes.push(1);
        bytes.extend([0x11, 1, 0, 0, 0, 0, 0, 0, 0, 0x1d, 0xff, 0, 0, 0]);
        assert_eq!(
            text(&bytes, false, false).as_deref(),
            Some("1: 18446744073709551615\n2: 0x0000000000000001\n3: 0x000000ff")
        );
        assert_eq!(
            text(&[0x0a, 2, b'h', b'i'], false, false).as_deref(),
            Some("1: \"hi\"")
        );
        assert_eq!(
            text(&[0x0a, 1, 0xff], false, false).as_deref(),
            Some("1: <ff>")
        );
        assert!(hex(&vec![0xff; 257]).ends_with("… 257 bytes>"));
        // Plausibility checks apply only when the MIME did not declare Protobuf.
        assert!(text(&[0x88, 0x80, 0x20, 1], false, true).is_none());
        assert!(text(&[0x88, 0x80, 0x20, 1], false, false).is_some());
    }
    #[test]
    fn grpc_reads_plain_gzip_and_web_trailers() {
        let mut bytes = frame(0, &[8, 1]);
        bytes.extend(frame(1, &gzip(&[8, 2])));
        bytes.extend(frame(0x80, b"grpc-status: 0"));
        assert_eq!(
            grpc(&bytes, false).as_deref(),
            Some("# 1\n1: 1\n# 2\n1: 2\n# 3\ngrpc-status: 0")
        );
        bytes.extend([0, 0, 0]);
        assert!(grpc(&bytes, false).is_none());
        assert!(grpc(&bytes, true).is_some());
    }
    #[test]
    fn grpc_inflate_bomb_is_bounded_without_suppressing_later_frames() {
        let mut bytes = frame(1, &gzip(&[8, 1]));
        bytes.extend(frame(1, &gzip(&vec![0; GRPC_INFLATE_LIMIT + 1])));
        bytes.extend(frame(1, &gzip(&[8, 1])));
        let shown = grpc(&bytes, false).unwrap();
        assert!(shown.starts_with("# 1\n1: 1\n# 2\n解压后超过 8 MB，显示压缩数据\n"), "{}", &shown[..80]);
        assert!(shown.ends_with("# 3\n1: 1"));
        assert!(shown.len() < GRPC_INFLATE_LIMIT);
    }
}
