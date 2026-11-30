//! The module rewrites through the proxy, against local origins.
use super::*;
use crate::mitm::MitmRules;
use std::path::Path;

fn temporary() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "flclash-mitm-rewrite-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read_all(stream: &mut impl Read) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
            Err(e) => panic!("读取代理响应失败：{e}"),
        }
    }
    bytes
}

fn split(answer: &[u8]) -> (String, Vec<u8>) {
    let at = answer.windows(4).position(|w| w == b"\r\n\r\n").expect("响应没有头部结尾");
    (String::from_utf8_lossy(&answer[..at]).into_owned(), answer[at + 4..].to_vec())
}

fn proxy(data: PathBuf, decrypt: Vec<String>, extra_roots: Vec<CertificateDer<'static>>) -> Proxy {
    Proxy::start(Config {
        data,
        listen: "127.0.0.1:0".parse().unwrap(),
        upstream: None,
        upstream_auth: None,
        decrypt,
        capture: true,
        capture_entries: 20,
        capture_bytes: 16 << 20,
        max_body: 1 << 20,
        extra_roots,
    })
    .unwrap()
}

fn with_rules(proxy: &Proxy, data: &Path, f: impl FnOnce(&mut MitmRules)) {
    let mut lists = MitmRules::default();
    f(&mut lists);
    let rules = rewrite::Rules::compile(&lists, &data.join("resources"));
    assert!(rules.invalid.is_empty(), "{:?}", rules.invalid);
    proxy.set_module(ModuleSettings { rewrites: Arc::new(rules), ..Default::default() }).unwrap();
}

fn finished(proxy: &Proxy, count: usize) -> Vec<MitmExchangeSummary> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let rows = proxy.capture().summaries();
        if rows.iter().filter(|r| !r.pending).count() >= count {
            return rows;
        }
        assert!(Instant::now() < deadline, "代理没有记录完成的请求");
        thread::sleep(Duration::from_millis(10));
    }
}

/// An origin answering each request by its path, until `stop`.
fn origin(handle: fn(&Head, &[u8]) -> Vec<u8>) -> (u16, std::sync::mpsc::Sender<()>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let thread = thread::spawn(move || loop {
        if stopped.try_recv().is_ok() {
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let head = read_head(&mut reader).unwrap().unwrap();
                let body = read_body(&mut reader, &head, 1 << 20, false).unwrap();
                let mut stream = stream;
                stream.write_all(&handle(&head, &body)).unwrap();
                stream.flush().unwrap();
                let _ = stream.shutdown(std::net::Shutdown::Write);
                thread::sleep(Duration::from_millis(100));
            }
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    });
    (port, stop, thread)
}

fn header<'a>(head: &'a Head, name: &str) -> Option<&'a str> {
    head.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn respond(head: &Head, body: &[u8]) -> Vec<u8> {
    let path = head.line.split_whitespace().nth(1).unwrap_or("");
    match path {
        "/api" => {
            assert_eq!(header(head, "X-Test"), Some("1"));
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gzip.write_all(br#"{"ads":[1],"keep":true}"#).unwrap();
            let gzip = gzip.finish().unwrap();
            let mut out = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nSet-Cookie: s=1\r\nContent-Length: {}\r\n\r\n",
                gzip.len()
            )
            .into_bytes();
            out.extend_from_slice(&gzip);
            out
        }
        "/chunked" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n".to_vec(),
        "/new" => b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nnew".to_vec(),
        "/post" => {
            let echo = body.to_vec();
            let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", echo.len()).into_bytes();
            out.extend_from_slice(&echo);
            out
        }
        "/big" => {
            let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for _ in 0..3 {
                out.extend_from_slice(format!("{:x}\r\n", 600 * 1024).as_bytes());
                out.extend(std::iter::repeat_n(b'a', 600 * 1024));
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b"0\r\n\r\n");
            out
        }
        other => panic!("意外的请求 {other}"),
    }
}

fn plain(proxy: &Proxy, port: u16, method: &str, path: &str, extra: &str, body: &str) -> (String, Vec<u8>) {
    let mut client = TcpStream::connect(proxy.address()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let length = if body.is_empty() { String::new() } else { format!("Content-Length: {}\r\n", body.len()) };
    write!(client, "{method} http://127.0.0.1:{port}{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}{length}\r\n{body}").unwrap();
    split(&read_all(&mut client))
}

#[test]
fn plain_requests_are_rejected_rewritten_and_recorded() {
    let data = temporary();
    let (port, stop, origin) = origin(respond);
    let proxy = proxy(data.clone(), Vec::new(), Vec::new());
    with_rules(&proxy, &data, |r| {
        r.url_rewrite = vec![
            r"^http://127\.0\.0\.1:\d+/ad reject-dict".into(),
            r"^(http://127\.0\.0\.1:\d+)/old $1/new header".into(),
        ];
        r.header_rewrite = vec![
            r"http-request ^http://127\.0\.0\.1:\d+/api header-add X-Test 1".into(),
            r"http-response ^http://127\.0\.0\.1:\d+/api header-del Set-Cookie".into(),
        ];
        r.body_rewrite = vec![
            r"http-response-jq ^http://127\.0\.0\.1:\d+/api '.ads = []'".into(),
            r"http-response ^http://127\.0\.0\.1:\d+/chunked world there".into(),
            r"http-request-jq ^http://127\.0\.0\.1:\d+/post '.debug = false'".into(),
            r"http-response ^http://127\.0\.0\.1:\d+/big a b".into(),
        ];
    });

    let (head, body) = plain(&proxy, port, "GET", "/ad", "", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, b"{}");

    let (head, body) = plain(&proxy, port, "GET", "/api", "", "");
    assert!(!head.to_ascii_lowercase().contains("content-encoding"), "{head}");
    assert!(!head.contains("Set-Cookie"), "{head}");
    assert_eq!(body, br#"{"ads":[],"keep":true}"#);

    let (_, body) = plain(&proxy, port, "GET", "/chunked", "", "");
    assert_eq!(body, b"hello there");

    let (_, body) = plain(&proxy, port, "GET", "/old", "", "");
    assert_eq!(body, b"new");

    let (_, body) = plain(&proxy, port, "POST", "/post", "Content-Type: application/json\r\n", r#"{"debug":true}"#);
    assert_eq!(body, br#"{"debug":false}"#);

    // Over the 1 MiB limit the body streams through unchanged.
    let (_, body) = plain(&proxy, port, "GET", "/big", "", "");
    assert_eq!(body.len(), 3 * 600 * 1024);
    assert!(body.iter().all(|b| *b == b'a'));

    let rows = finished(&proxy, 6);
    let capture = proxy.capture();
    let find = |suffix: &str| capture.exchange(rows.iter().find(|r| r.url.ends_with(suffix)).unwrap().id).unwrap();
    let kinds = |e: &MitmExchange| e.actions.iter().map(|a| format!("{}/{}/{}", a.kind, a.phase, a.detail)).collect::<Vec<_>>();
    assert_eq!(kinds(&find("/ad")), ["url-rewrite//reject-dict"]);
    assert_eq!(
        kinds(&find("/api")),
        ["header-rewrite/request/header-add X-Test", "header-rewrite/response/header-del Set-Cookie", "body-rewrite/response/jq"]
    );
    let moved = find("/new");
    assert!(moved.original_url.ends_with("/old"), "{}", moved.original_url);
    assert_eq!(kinds(&moved), ["url-rewrite//header"]);
    assert_eq!(kinds(&find("/post")), ["body-rewrite/request/jq"]);
    assert!(kinds(&find("/big")).is_empty());
    stop.send(()).unwrap();
    origin.join().unwrap();
    drop(proxy);
    thread::sleep(Duration::from_millis(300));
}

#[test]
fn a_decrypted_host_is_answered_by_map_local_without_the_origin() {
    let data = temporary();
    let authority = Authority::load_or_create(&data).unwrap();
    let info = authority.info();
    // A port nothing listens on: map local must not dial it.
    let unused = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::create_dir_all(data.join("mitm/resources")).unwrap();
    std::fs::write(data.join("mitm/resources/fixture.json"), br#"{"local":true}"#).unwrap();
    let proxy = proxy(data.clone(), vec!["127.0.0.1".into()], vec![CertificateDer::from(pem_der(&info.pem))]);
    with_rules(&proxy, &data.join("mitm"), |r| {
        r.map_local = vec![r#"^https://127\.0\.0\.1:\d+/feed data-type=file data="fixture.json" status-code=203"#.into()];
    });
    let mut client = TcpStream::connect(proxy.address()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(client, "CONNECT 127.0.0.1:{unused} HTTP/1.1\r\nHost: 127.0.0.1:{unused}\r\n\r\n").unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    assert!(read_head(&mut reader).unwrap().unwrap().line.contains("200"));
    drop(reader);
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(pem_der(&info.pem))).unwrap();
    let config = ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    let mut tls = StreamOwned::new(
        ClientConnection::new(Arc::new(config), ServerName::IpAddress("127.0.0.1".parse::<IpAddr>().unwrap().into())).unwrap(),
        client,
    );
    write!(tls, "GET /feed HTTP/1.1\r\nHost: 127.0.0.1:{unused}\r\nConnection: close\r\n\r\n").unwrap();
    tls.flush().unwrap();
    let (head, body) = split(&read_all(&mut tls));
    assert!(head.starts_with("HTTP/1.1 203"), "{head}");
    assert!(head.contains("Content-Type: application/json"), "{head}");
    assert_eq!(body, br#"{"local":true}"#);
    let rows = finished(&proxy, 1);
    let exchange = proxy.capture().exchange(rows[0].id).unwrap();
    assert_eq!(exchange.status, 203);
    assert_eq!(exchange.actions[0].kind, "map-local");
    drop(tls);
    drop(proxy);
    thread::sleep(Duration::from_millis(300));
}

fn scripted(head: &Head, _body: &[u8]) -> Vec<u8> {
    match head.line.split_whitespace().nth(1).unwrap_or("") {
        "/feed" => {
            assert_eq!(header(head, "X-Signed"), Some("yes"));
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gzip.write_all(br#"{"items":[1,2],"ad":{"x":1}}"#).unwrap();
            let gzip = gzip.finish().unwrap();
            let mut out = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                gzip.len()
            )
            .into_bytes();
            out.extend_from_slice(&gzip);
            out
        }
        "/head" => b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec(),
        other => panic!("意外的请求 {other}"),
    }
}

#[test]
fn module_scripts_sign_answer_and_rewrite_requests() {
    let data = temporary();
    std::fs::create_dir_all(data.join("resources")).unwrap();
    let write = |name: &str, source: &str| std::fs::write(data.join("resources").join(name), source).unwrap();
    write("sign.js", "$done({ headers: { ...$request.headers, 'X-Signed': 'yes' } });");
    write("answer.js", "$done({ response: { status: 200, headers: { 'Content-Type': 'text/plain' }, body: 'from script ' + $argument } });");
    write("feed.js", "const b = JSON.parse($response.body); delete b.ad; $done({ body: JSON.stringify(b) });");
    write("status.js", "$done({ status: 202, headers: { ...$response.headers, 'X-Script': '1' } });");
    write("broken.js", "throw new Error('nope');");
    let (port, stop, origin) = origin(scripted);
    let proxy = proxy(data.clone(), Vec::new(), Vec::new());
    with_rules(&proxy, &data, |r| {
        r.script = vec![
            r"sign = type=http-request,pattern=^http://127\.0\.0\.1:\d+/feed,script-path=sign.js".into(),
            r"answer = type=http-request,pattern=^http://127\.0\.0\.1:\d+/answer,script-path=answer.js,argument=hi".into(),
            r"feed = type=http-response,pattern=^http://127\.0\.0\.1:\d+/feed,requires-body=true,script-path=feed.js".into(),
            r"status = type=http-response,pattern=^http://127\.0\.0\.1:\d+/head,script-path=status.js".into(),
            r"broken = type=http-response,pattern=^http://127\.0\.0\.1:\d+/head,script-path=broken.js".into(),
            r#"night = type=cron,cronexp="0 0 * * *",script-path=sign.js"#.into(),
        ];
    });
    let (head, body) = plain(&proxy, port, "GET", "/answer", "", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, b"from script hi");
    let (head, body) = plain(&proxy, port, "GET", "/feed", "", "");
    assert!(!head.to_ascii_lowercase().contains("content-encoding"), "{head}");
    assert_eq!(body, br#"{"items":[1,2]}"#);
    let (head, body) = plain(&proxy, port, "GET", "/head", "", "");
    assert!(head.starts_with("HTTP/1.1 202"), "{head}");
    assert!(head.contains("X-Script: 1"), "{head}");
    assert_eq!(body, b"ok");
    let rows = finished(&proxy, 3);
    let capture = proxy.capture();
    let find = |suffix: &str| capture.exchange(rows.iter().find(|r| r.url.ends_with(suffix)).unwrap().id).unwrap();
    let scripts = |e: &MitmExchange| e.actions.iter().map(|a| format!("{}/{}", a.phase, a.detail)).collect::<Vec<_>>();
    assert_eq!(scripts(&find("/answer")), ["answer/answer"]);
    assert_eq!(rows.iter().find(|r| r.url.ends_with("/answer")).unwrap().answer, "script");
    assert_eq!(scripts(&find("/feed")), ["request/sign", "response/feed"]);
    assert_eq!(scripts(&find("/head")), ["response/status", "response/broken：nope"]);
    assert_eq!(find("/head").status, 202);
    stop.send(()).unwrap();
    origin.join().unwrap();
    drop(proxy);
    thread::sleep(Duration::from_millis(300));
}
