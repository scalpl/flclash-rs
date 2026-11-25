use super::*;
use std::io::{BufRead, BufReader, Read, Write};

fn env() -> Arc<Env> {
    let dir = std::env::temp_dir().join(format!(
        "flclash-mitm-script-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    Arc::new(Env::new(dir.join("store.json"), None))
}

fn input<'a>(source: &'a str, headers: &'a [(String, String)]) -> Input<'a> {
    Input {
        name: "test",
        kind: "http-request",
        source,
        argument: "a=1",
        timeout: Duration::from_secs(5),
        binary: false,
        method: "GET",
        url: "https://a.test/x",
        request_headers: headers,
        request_body: None,
        response: None,
        event: None,
    }
}

#[test]
fn a_response_script_changes_status_headers_and_body() {
    let env = env();
    let headers = vec![("Host".to_string(), "a.test".to_string())];
    let response_headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    let source = r#"
        const body = JSON.parse($response.body);
        body.ads = [];
        console.log('argument', $argument, $request.method, $request.headers.Host);
        $done({ status: 201, headers: { ...$response.headers, 'X-Script': 1 }, body: JSON.stringify(body) });
    "#;
    let out = run(
        &env,
        &Input {
            kind: "http-response",
            response: Some((200, &response_headers, Some(br#"{"ads":[1],"keep":true}"#))),
            ..input(source, &headers)
        },
    );
    assert_eq!(out.error, None);
    assert_eq!(out.logs, ["argument a=1 GET a.test"]);
    let done = out.done.unwrap();
    assert_eq!(done.status, Some(201));
    assert_eq!(done.body.unwrap(), br#"{"ads":[],"keep":true}"#);
    assert!(done.headers.unwrap().contains(&("X-Script".to_string(), "1".to_string())));
}

#[test]
fn a_request_script_can_answer_after_timers_and_promises() {
    let env = env();
    let source = r#"
        new Promise((resolve) => setTimeout(() => resolve('late'), 30))
            .then((text) => $done({ response: { status: 200, headers: { 'Content-Type': 'text/plain' }, body: text } }));
    "#;
    let out = run(&env, &input(source, &[]));
    assert_eq!(out.error, None);
    let response = out.done.unwrap().response.unwrap();
    assert_eq!((response.status, response.body.unwrap()), (Some(200), b"late".to_vec()));
}

#[test]
fn errors_timeouts_and_a_missing_done_are_reported() {
    let env = env();
    let out = run(&env, &input("throw new Error('boom')", &[]));
    assert!(out.error.unwrap().contains("boom"));
    let out = run(&env, &Input { timeout: Duration::from_millis(300), ..input("while (true) {}", &[]) });
    assert!(out.error.is_some());
    let out = run(&env, &Input { timeout: Duration::from_millis(300), ..input("setInterval(() => {}, 10)", &[]) });
    assert!(out.error.unwrap().contains("未完成"));
    let out = run(&env, &input("console.log('no done')", &[]));
    assert!(out.error.is_none() && out.done.is_none());
    assert_eq!(run(&env, &input("$done()", &[])).done, Some(Done::default()));
}

#[test]
fn the_persistent_store_keeps_values_between_runs() {
    let env = env();
    let out = run(&env, &input("$done({ body: String($persistentStore.write('v1', 'k') && $persistentStore.write('mine')) })", &[]));
    assert_eq!(out.done.unwrap().body.unwrap(), b"true");
    let out = run(&env, &input("$done({ body: $persistentStore.read('k') + ',' + $persistentStore.read() + ',' + $persistentStore.read('none') })", &[]));
    assert_eq!(out.done.unwrap().body.unwrap(), b"v1,mine,null");
    // A fresh environment reads what was saved.
    let again = Arc::new(Env::new(env.store_path.clone(), None));
    let out = run(&again, &input("$persistentStore.write(null, 'k'); $done({ body: String($persistentStore.read('k')) })", &[]));
    assert_eq!(out.done.unwrap().body.unwrap(), b"null");
}

#[test]
fn binary_bodies_pass_as_bytes() {
    let env = env();
    let source = "const b = $response.body; b[0] = 0xff; $done({ body: b });";
    let out = run(
        &env,
        &Input { kind: "http-response", binary: true, response: Some((200, &[], Some(&[0, 1, 2]))), ..input(source, &[]) },
    );
    assert_eq!(out.done.unwrap().body.unwrap(), [0xff, 1, 2]);
}

#[test]
fn the_http_client_calls_back_with_the_response() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        let mut length = 0usize;
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(body, b"ping");
        let mut stream = stream;
        stream.write_all(b"HTTP/1.1 200 OK\r\nX-A: b\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong").unwrap();
    });
    let env = env();
    let source = format!(
        "$httpClient.post({{ url: 'http://127.0.0.1:{port}/', body: 'ping' }}, (error, response, data) => \
         $done({{ body: [error, response.status, response.headers['x-a'], data].join(',') }}));"
    );
    let out = run(&env, &input(&source, &[]));
    assert_eq!(out.error, None);
    assert_eq!(out.done.unwrap().body.unwrap(), b",200,b,pong");
    server.join().unwrap();
}
