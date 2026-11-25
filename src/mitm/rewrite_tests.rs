use super::*;

fn rules(f: impl FnOnce(&mut MitmRules)) -> Rules {
    let mut source = MitmRules::default();
    f(&mut source);
    Rules::compile(&source, Path::new("resources"))
}

fn request(method: &str, url: &str, headers: &[(&str, &str)]) -> Request {
    Request {
        method: method.into(),
        url: url.into(),
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
    }
}

fn reply(rules: &Rules, req: &mut Request) -> Option<Reply> {
    match rules.request(req, &mut Vec::new()) {
        Step::Respond(reply) => Some(reply),
        Step::Forward => None,
    }
}

#[test]
fn url_rewrites_reject_redirect_and_forward_elsewhere() {
    let r = rules(|s| {
        s.url_rewrite = vec![
            r"^https://a\.test/ad reject".into(),
            r"^https://a\.test/img reject-img".into(),
            r"^https://a\.test/dict reject-dict".into(),
            r"^https://a\.test/old/(\w+) https://b.test/new/$1 302".into(),
            r"^https://a\.test/api https://c.test:8443/api header".into(),
            r#"^https?:// "\r\nUser-Agent: httpdns[^\r\n]*\r\n" url-and-header reject-200"#.into(),
            r"^http://e\.test/ ^POST url-and-header 307 http://e.test/post".into(),
            r"^https://q\.test/ url reject-array".into(),
        ];
    });
    assert!(r.invalid.is_empty(), "{:?}", r.invalid);
    assert_eq!(reply(&r, &mut request("GET", "https://a.test/ad/1", &[])).unwrap().status, 404);
    let img = reply(&r, &mut request("GET", "https://a.test/img", &[])).unwrap();
    assert_eq!((img.status, img.body.len()), (200, 43));
    assert_eq!(reply(&r, &mut request("GET", "https://a.test/dict", &[])).unwrap().body, b"{}");
    let moved = reply(&r, &mut request("GET", "https://a.test/old/page?x=1", &[])).unwrap();
    assert_eq!((moved.status, moved.headers[0].1.as_str()), (302, "https://b.test/new/page?x=1"));
    let mut api = request("GET", "https://a.test/api/v1", &[("Host", "a.test")]);
    let mut actions = Vec::new();
    assert!(matches!(r.request(&mut api, &mut actions), Step::Forward));
    assert_eq!(api.url, "https://c.test:8443/api/v1");
    assert_eq!(api.headers, [("Host".to_string(), "c.test:8443".to_string())]);
    assert_eq!(actions[0].detail, "header");
    let ua = [("Host", "x.test"), ("User-Agent", "httpdns/1.0")];
    assert_eq!(reply(&r, &mut request("GET", "https://x.test/", &ua)).unwrap().status, 200);
    assert!(reply(&r, &mut request("GET", "https://x.test/", &[("User-Agent", "Safari")])).is_none());
    assert!(reply(&r, &mut request("GET", "http://e.test/", &[])).is_none());
    assert_eq!(reply(&r, &mut request("POST", "http://e.test/", &[])).unwrap().status, 307);
    assert_eq!(reply(&r, &mut request("GET", "https://q.test/", &[])).unwrap().body, b"[]");
}

#[test]
fn map_local_answers_with_data_status_and_headers() {
    let r = rules(|s| {
        s.map_local = vec![
            r#"^https://a\.test/text data-type=text data="hi" status-code=201 header="Content-Type:text/plain|X-A:1""#.into(),
            r#"^https://a\.test/gif data-type=tiny-gif"#.into(),
            r#"^https://a\.test/b64 request-head ^POST data-type=base64 data="aGk=""#.into(),
            r#"^https://a\.test/bad data-type="file" data="../x""#.into(),
        ];
    });
    assert_eq!(r.invalid.len(), 1);
    let text = reply(&r, &mut request("GET", "https://a.test/text", &[])).unwrap();
    assert_eq!(text.status, 201);
    assert_eq!(text.body, b"hi");
    assert_eq!(text.headers, [("Content-Type".to_string(), "text/plain".to_string()), ("X-A".to_string(), "1".to_string())]);
    assert_eq!(reply(&r, &mut request("GET", "https://a.test/gif", &[])).unwrap().headers[0].1, "image/gif");
    assert!(reply(&r, &mut request("GET", "https://a.test/b64", &[])).is_none());
    assert_eq!(reply(&r, &mut request("POST", "https://a.test/b64", &[])).unwrap().body, b"hi");
}

#[test]
fn header_rewrites_follow_their_phase_and_conditions() {
    let r = rules(|s| {
        s.header_rewrite = vec![
            r"http-request ^https://a\.test/ header-add X-A 1".into(),
            r"http-request ^https://a\.test/ header-del Cookie".into(),
            r"http-request ^https://a\.test/ header-replace User-Agent Bot".into(),
            r"http-request ^https://a\.test/ header-replace Missing x".into(),
            r"http-request ^https://a\.test/ header-replace-regex Accept json xml".into(),
            r"http-request ^https://a\.test/h request-head ^POST header-text-replace (\r\n)X-Ad:[^\r]*(\r\n) $1$2".into(),
            r"http-response ^https://a\.test/ response-head ^HTTP/1\.1\x20200 header-del Set-Cookie".into(),
            r"http-response ^https://a\.test/ bad-op x".into(),
        ];
    });
    assert_eq!(r.invalid.len(), 1);
    let mut req = request("GET", "https://a.test/", &[("Cookie", "c"), ("User-Agent", "Safari"), ("Accept", "application/json")]);
    let mut actions = Vec::new();
    r.request(&mut req, &mut actions);
    assert_eq!(
        req.headers,
        [
            ("User-Agent".to_string(), "Bot".to_string()),
            ("Accept".to_string(), "application/xml".to_string()),
            ("X-A".to_string(), "1".to_string()),
        ]
    );
    assert_eq!(actions.len(), 4);
    assert_eq!(actions[0].phase, "request");
    let mut post = request("POST", "https://a.test/h", &[("X-Ad", "1"), ("Host", "a.test")]);
    r.request(&mut post, &mut Vec::new());
    assert!(!post.headers.iter().any(|(n, _)| n == "X-Ad"));
    let mut headers = vec![("Set-Cookie".to_string(), "s".to_string()), ("Server".to_string(), "x".to_string())];
    let mut actions = Vec::new();
    r.response_head(&req, "HTTP/1.1 404 Not Found", &mut headers, &mut actions);
    assert_eq!(headers.len(), 2);
    r.response_head(&req, "HTTP/1.1 200 OK", &mut headers, &mut actions);
    assert_eq!(headers, [("Server".to_string(), "x".to_string())]);
    assert_eq!(actions[0].phase, "response");
}

#[test]
fn body_rewrites_replace_text_and_run_jq() {
    let r = rules(|s| {
        s.body_rewrite = vec![
            r#"http-response ^https://a\.test/ "\"ad\":true" "\"ad\":false" x y"#.into(),
            r"http-response-jq ^https://a\.test/j '.ads = [] | del(.track)'".into(),
            r"http-request-jq ^https://a\.test/post '.debug = false'".into(),
            r"http-response-jq ^https://a\.test/ 'not valid ('".into(),
        ];
    });
    assert_eq!(r.invalid.len(), 1, "{:?}", r.invalid);
    let req = request("GET", "https://a.test/x", &[]);
    assert!(r.wants_response_body(&req, "HTTP/1.1 200 OK", &[]));
    let mut body = br#"{"ad":true,"x":1}"#.to_vec();
    let mut actions = Vec::new();
    assert!(r.response_body(&req, "HTTP/1.1 200 OK", &[], &mut body, &mut actions));
    assert_eq!(body, br#"{"ad":false,"y":1}"#);
    let req = request("GET", "https://a.test/j", &[]);
    let mut body = br#"{"ads":[1,2],"track":"t","keep":true}"#.to_vec();
    r.response_body(&req, "HTTP/1.1 200 OK", &[], &mut body, &mut Vec::new());
    assert_eq!(body, br#"{"ads":[],"keep":true}"#);
    // A body that is not JSON is left as it is.
    let mut text = b"plain".to_vec();
    r.response_body(&req, "HTTP/1.1 200 OK", &[], &mut text, &mut Vec::new());
    assert_eq!(text, b"plain");
    let mut post = request("POST", "https://a.test/post", &[]);
    assert!(r.wants_request_body(&post));
    let mut body = br#"{"debug":true}"#.to_vec();
    let mut actions = Vec::new();
    r.request_body(&mut post, &mut body, &mut actions);
    assert_eq!(body, br#"{"debug":false}"#);
    assert_eq!((actions[0].kind.as_str(), actions[0].phase.as_str()), ("body-rewrite", "request"));
}

#[test]
fn request_body_mocks_replace_the_body_and_bodies_decode() {
    let r = rules(|s| {
        s.request_body_mock = vec![r#"^https://a\.test/m data-type=text data="{}" header="Content-Type:application/json""#.into()];
    });
    let mut req = request("POST", "https://a.test/m", &[("Content-Type", "text/plain")]);
    let mut body = b"old".to_vec();
    let mut actions = Vec::new();
    r.request_body(&mut req, &mut body, &mut actions);
    assert_eq!(body, b"{}");
    assert_eq!(req.headers[0].1, "application/json");
    assert_eq!((actions[0].kind.as_str(), actions[0].phase.as_str()), ("map-local", "request"));

    use std::io::Write;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(b"hello").unwrap();
    assert_eq!(decode("gzip", &gzip.finish().unwrap()).unwrap(), b"hello");
    let mut br = Vec::new();
    brotli::CompressorWriter::new(&mut br, 4096, 5, 20).write_all(b"hello").unwrap();
    assert_eq!(decode("br", &br).unwrap(), b"hello");
    assert!(decode("zstd", b"x").is_none());
}
