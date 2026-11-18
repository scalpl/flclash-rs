//! Wire-level regressions use in-memory readers/writers, independently of
//! intermittent Windows loopback resets. Raw capture headers stay unchanged.
use super::*;

fn headers(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    fields
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn connection_options_apply_to_all_lines_without_dropping_end_to_end_fields() {
    let raw = headers(&[
        ("X-Hop", "before its Connection field"),
        ("Connection", "  X-Hop , keep-alive,,"),
        ("cookie", "one=1"),
        ("cOnNeCtIoN", "x-SECOND\t, close"),
        ("X-Second", "private"),
        ("X-Hop-Longer", "end-to-end"),
        ("Cookie", "two=2"),
        ("Authorization", "synthetic-test-value"),
        ("Proxy-Authorization", "synthetic-proxy-value"),
        ("Content-Length", "2"),
    ]);
    let original = raw.clone();
    let sent: Vec<_> = forwarded_headers(&raw).cloned().collect();
    assert_eq!(
        sent,
        headers(&[
            ("cookie", "one=1"),
            ("X-Hop-Longer", "end-to-end"),
            ("Cookie", "two=2"),
            ("Authorization", "synthetic-test-value"),
            ("Content-Length", "2"),
        ])
    );
    assert_eq!(raw, original);
}

#[test]
fn buffered_response_strips_nominated_fields_but_retains_repeated_headers_and_body() {
    let original = headers(&[
        ("Connection", "X-Private"),
        ("X-Private", "not-forwarded"),
        ("Set-Cookie", "a=1"),
        ("set-cookie", "b=2"),
        ("Content-Type", "text/plain"),
        ("Content-Length", "999"),
    ]);
    let response = Response {
        status: 200,
        reason: "OK".into(),
        headers: original.clone(),
        body: b"ok".to_vec(),
        request_body: Vec::new(),
        request_total: 0,
        bodyless: false,
        streamed: false,
        total: 2,
    };
    let mut wire = Vec::new();
    write_response(&mut wire, &response).unwrap();
    let mut received = BufReader::new(wire.as_slice());
    let head = read_head(&mut received).unwrap().unwrap();
    assert_eq!(head.line, "HTTP/1.1 200 OK");
    assert_eq!(
        head.headers,
        headers(&[
            ("Set-Cookie", "a=1"),
            ("set-cookie", "b=2"),
            ("Content-Type", "text/plain"),
            ("Content-Length", "2"),
            ("Connection", "close"),
        ])
    );
    assert_eq!(read_body(&mut received, &head, 1024, true).unwrap(), b"ok");
    assert_eq!(response.headers, original);
}

#[test]
fn every_streaming_response_path_filters_options_without_changing_wire_body() {
    for (framing, upstream) in [
        (Some(("Content-Length", "6")), b"abcdef".as_slice()),
        (
            Some(("Transfer-Encoding", "chunked")),
            b"3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n".as_slice(),
        ),
        (None, b"abcdef".as_slice()),
    ] {
        let mut original = headers(&[
            ("X-Private", "hop-only"),
            ("Connection", "X-Private"),
            ("connection", "X-Other"),
            ("x-other", "also-hop-only"),
            ("Content-Type", "text/plain"),
        ]);
        if let Some((name, value)) = framing {
            original.push((name.into(), value.into()));
        }
        let head = Head {
            line: "HTTP/1.1 200 OK".into(),
            headers: original.clone(),
        };
        let mut wire = Vec::new();
        let (captured, streamed, total) =
            response_body(&mut &upstream[..], &mut wire, &head, "GET", 2).unwrap();
        assert!(streamed);
        assert_eq!(total, 6);
        assert_eq!(captured, b"abc"); // limit + 1 retains the truncation marker.
        let mut received = BufReader::new(wire.as_slice());
        let sent = read_head(&mut received).unwrap().unwrap();
        assert!(sent
            .headers
            .iter()
            .all(|(name, _)| !name.eq_ignore_ascii_case("x-private")
                && !name.eq_ignore_ascii_case("x-other")
                && !name.eq_ignore_ascii_case("transfer-encoding")));
        assert!(sent
            .headers
            .contains(&("Content-Type".into(), "text/plain".into())));
        let mut body = Vec::new();
        received.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"abcdef");
        assert_eq!(head.headers, original);
    }
}
