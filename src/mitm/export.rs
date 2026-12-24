//! Port of lib/common/mitm_export.dart at the pinned FlClash reference.
use super::{base64, body, MitmBody, MitmExchange};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Same-directory replacement; a failed write leaves the chosen file intact.
pub fn save(path: &std::path::Path, text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let temporary = parent.join(format!(
        ".flclash-har-{}.tmp",
        crate::configuration::fresh_id()
    ));
    let mut created = false;
    let result = (|| -> anyhow::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        created = true;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() && created {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// _exportHar: the name offered to save under, with nothing a file name
/// cannot hold, as an IPv6 address would.
pub fn har_name(id: &str, url: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
    let host = host.trim_matches(['[', ']']).replace(':', "-");
    format!("{}-{id}.har", if host.is_empty() { "FlClash RS" } else { &host })
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// POSIX shell syntax, matching the original export (not a PowerShell command).
pub fn curl(exchange: &MitmExchange, captured: Option<&MitmBody>) -> String {
    let bytes = captured
        .map(|b| base64::decode(&b.data))
        .unwrap_or_default();
    let has_body = !bytes.is_empty();
    let authority = url::Url::parse(&exchange.url)
        .ok()
        .map(|u| u[url::Position::BeforeHost..url::Position::AfterPort].to_string());
    let mut args = vec![quote(&exchange.url)];
    if exchange.method == "HEAD" {
        args.push("--head".into());
    } else if exchange.method != if has_body { "POST" } else { "GET" } {
        args.push(format!("-X {}", quote(&exchange.method)));
    }
    let mut compressed = false;
    for (name, values) in &exchange.request_header {
        let lower = name.to_ascii_lowercase();
        for value in values {
            if lower == "content-length"
                || (lower == "host" && authority.as_deref() == Some(value))
                || (lower == "content-encoding"
                    && has_body
                    && captured.is_some_and(|b| b.encoding.is_empty()))
            {
                continue;
            }
            compressed |= lower == "accept-encoding";
            args.push(format!("-H {}", quote(&format!("{name}: {value}"))));
        }
    }
    if compressed {
        args.push("--compressed".into());
    }
    let mut input = String::new();
    if has_body {
        if let Some(text) = body::text_of(&bytes, false) {
            args.push(format!("--data-raw {}", quote(&text)));
        } else {
            input = format!(
                "printf '%s' '{}' | base64 --decode | ",
                base64::encode(&bytes)
            );
            args.push("--data-binary @-".into());
        }
    }
    format!("{input}curl {}", args.join(" \\\n  "))
}

fn raw(
    start: String,
    headers: &BTreeMap<String, Vec<String>>,
    captured: Option<&MitmBody>,
) -> String {
    let mut out = start;
    for (name, values) in headers {
        for value in values {
            out.push_str(&format!("\n{name}: {value}"));
        }
    }
    if let Some(b) = captured.filter(|b| !b.data.is_empty()) {
        out.push_str("\n\n");
        out.push_str(&body::copy_text(b));
    }
    out
}
pub fn request(exchange: &MitmExchange, captured: Option<&MitmBody>) -> String {
    let target = url::Url::parse(&exchange.url)
        .map(|u| {
            let mut target = u.path().to_string();
            if target.is_empty() {
                target.push('/');
            }
            if let Some(query) = u.query() {
                target.push('?');
                target.push_str(query);
            }
            target
        })
        .unwrap_or_else(|_| exchange.url.clone());
    raw(
        format!("{} {target} {}", exchange.method, exchange.proto),
        &exchange.request_header,
        captured,
    )
}
pub fn response(exchange: &MitmExchange, captured: Option<&MitmBody>) -> String {
    raw(
        format!("{} {}", exchange.proto, exchange.status),
        &exchange.response_header,
        captured,
    )
}
fn headers(values: &BTreeMap<String, Vec<String>>) -> Vec<Value> {
    values
        .iter()
        .flat_map(|(name, values)| {
            values
                .iter()
                .map(move |value| json!({"name":name,"value":value}))
        })
        .collect()
}
fn text(captured: &MitmBody) -> Value {
    let bytes = base64::decode(&captured.data);
    let readable = if captured.encoding.is_empty() {
        body::text_of(&bytes, false)
    } else {
        None
    };
    let mut out = json!({"text":readable.as_deref().unwrap_or(&captured.data)});
    if readable.is_none() {
        out["encoding"] = "base64".into();
    }
    if captured.truncated {
        out["comment"] = "truncated".into();
    }
    out
}
pub fn har(
    exchange: &MitmExchange,
    request: Option<&MitmBody>,
    response: Option<&MitmBody>,
    version: &str,
) -> String {
    let request_type = body::header_value(&exchange.request_header, "Content-Type");
    let response_type = body::header_value(&exchange.response_header, "Content-Type");
    let wait = if exchange.ttfb > 0 {
        exchange.ttfb
    } else {
        exchange.duration
    };
    let mut content = json!({"size":response.map(|b|base64::decode(&b.data).len() as i64).unwrap_or(exchange.response_size),"mimeType":if response_type.is_empty(){"x-unknown"}else{response_type}});
    if let Some(b) = response {
        for (k, v) in text(b).as_object().unwrap() {
            content[k] = v.clone();
        }
    }
    let mut query: Vec<(String, Vec<String>)> = Vec::new();
    if let Ok(url) = url::Url::parse(&exchange.url) {
        for (key, value) in url.query_pairs() {
            if let Some((_, values)) = query.iter_mut().find(|(k, _)| k == key.as_ref()) {
                values.push(value.into());
            } else {
                query.push((key.into(), vec![value.into()]));
            }
        }
    }
    let query: Vec<_> = query
        .iter()
        .flat_map(|(name, values)| {
            values
                .iter()
                .map(move |value| json!({"name":name,"value":value}))
        })
        .collect();
    let started = chrono::DateTime::parse_from_rfc3339(&exchange.start)
        .map(|d| {
            d.with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        })
        .unwrap_or_else(|_| exchange.start.clone());
    let mut entry = json!({"startedDateTime":started,"time":exchange.duration,
        "request":{"method":exchange.method,"url":exchange.url,"httpVersion":exchange.proto,"cookies":[],"headers":headers(&exchange.request_header),"queryString":query,"headersSize":-1,"bodySize":exchange.request_size},
        "response":{"status":exchange.status,"statusText":"","httpVersion":exchange.proto,"cookies":[],"headers":headers(&exchange.response_header),"content":content,"redirectURL":body::header_value(&exchange.response_header,"Location"),"headersSize":-1,"bodySize":exchange.response_size},
        "cache":{},"timings":{"send":0,"wait":wait,"receive":(exchange.duration-wait).max(0)}});
    if !exchange.connection.is_empty() {
        entry["connection"] = exchange.connection.clone().into();
    }
    if let Some(b) = request.filter(|b| !b.data.is_empty()) {
        let text = text(b);
        let mut post = json!({"mimeType":request_type,"text":text["text"]});
        if let Some(encoding) = text.get("encoding") {
            post["_encoding"] = encoding.clone();
        }
        entry["request"]["postData"] = post;
    }
    serde_json::to_string_pretty(&json!({"log":{"version":"1.2","creator":{"name":"FlClash RS","version":version},"entries":[entry]}})).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn exchange() -> MitmExchange {
        serde_json::from_value(json!({"id":1,"start":"2026-10-28T01:02:03.456Z","duration":50,"ttfb":20,"method":"POST","url":"https://a.test:8443/api?q=1&q=2","proto":"HTTP/2.0","status":200,"request-size":9,"response-size":7,"connection":"connection-1","request-header":{"Accept-Encoding":["gzip, br"],"Content-Length":["9"],"Content-Type":["application/json"],"Host":["a.test:8443"],"X-Note":["it's"]},"response-header":{"Content-Type":["text/plain"]}})).unwrap()
    }
    fn captured(bytes: &[u8]) -> MitmBody {
        MitmBody {
            data: base64::encode(bytes),
            ..Default::default()
        }
    }
    #[test]
    fn a_har_is_named_by_host_and_id() {
        assert_eq!(har_name("7", "https://api.example.com:8443/a"), "api.example.com-7.har");
        assert_eq!(har_name("8", "https://[::1]/a"), "--1-8.har");
        assert_eq!(har_name("9", "nonsense"), "FlClash RS-9.har");
    }
    #[test]
    fn raw_and_curl_follow_the_original_text_binary_and_quoting_rules() {
        let e = exchange();
        assert!(request(&e, Some(&captured(b"a=1"))).starts_with("POST /api?q=1&q=2 HTTP/2.0\n"));
        assert!(response(&e, Some(&captured(&[0, 1]))).ends_with("\n\nAAE="));
        let curl = curl(&e, Some(&captured(br#"{"a":"'"}"#)));
        assert!(curl.contains("-H 'X-Note: it'\\''s'"));
        assert!(curl.contains("--compressed"));
        assert!(!curl.contains("Content-Length"));
        assert!(!curl.contains("-H 'Host:"));
        let mut e = e;
        e.method = "PUT".into();
        e.request_header.clear();
        assert!(super::curl(&e, Some(&captured(&[0, 1, 2])))
            .starts_with("printf '%s' 'AAEC' | base64 --decode | curl "));
        e.method = "HEAD".into();
        assert!(super::curl(&e, None).ends_with("--head"));
    }
    #[test]
    fn har_keeps_query_duplicates_timings_binary_and_truncation() {
        let mut b = captured(b"ok");
        b.truncated = true;
        let value: Value = serde_json::from_str(&har(
            &exchange(),
            Some(&captured(br#"{"a":1}"#)),
            Some(&b),
            "test",
        ))
        .unwrap();
        let e = &value["log"]["entries"][0];
        assert_eq!(value["log"]["version"], "1.2");
        assert_eq!(e["timings"], json!({"send":0,"wait":20,"receive":30}));
        assert_eq!(
            e["request"]["queryString"],
            json!([{"name":"q","value":"1"},{"name":"q","value":"2"}])
        );
        assert_eq!(
            e["response"]["content"],
            json!({"size":2,"mimeType":"text/plain","text":"ok","comment":"truncated"})
        );
        let value: Value =
            serde_json::from_str(&har(&exchange(), None, Some(&captured(&[0, 255])), "test"))
                .unwrap();
        assert_eq!(
            value["log"]["entries"][0]["response"]["content"]["encoding"],
            "base64"
        );
        assert_eq!(
            value["log"]["entries"][0]["response"]["content"]["text"],
            "AP8="
        );
    }

    #[test]
    fn export_save_replaces_only_the_selected_file_and_cleans_failed_temporary_files() {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let target = fixture.0.dir.join("exchange.har");
        std::fs::write(&target, "old").unwrap();
        save(&target, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        let directory = fixture.0.dir.join("not-a-file");
        std::fs::create_dir(&directory).unwrap();
        assert!(save(&directory, "must fail").is_err());
        assert!(directory.is_dir());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert!(!std::fs::read_dir(&fixture.0.dir)
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().starts_with(".flclash-har-")));
    }
}
