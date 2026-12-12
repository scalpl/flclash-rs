//! common/network_error.dart: what a failed HTTP request tells the user. The
//! URL never appears in it, since a subscription's may carry a token.
use std::error::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Timeout,
    HostLookup,
    Connection,
    Tls,
    Unknown,
}

/// _fromTransport: the cause under a request that got no answer. Schannel,
/// rustls and the resolver have no common type, so their words decide.
fn kind_of(error: &(dyn Error + 'static), timeout: bool, connect: bool) -> Kind {
    if timeout {
        return Kind::Timeout;
    }
    let mut next = Some(error);
    while let Some(cause) = next {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            if io.kind() == std::io::ErrorKind::TimedOut {
                return Kind::Timeout;
            }
        }
        let text = cause.to_string().to_ascii_lowercase();
        // SEC_E_* and CERT_E_* / TRUST_E_*: native-tls hides the io::Error it
        // wraps, and the message itself is in Windows' language.
        let code = text.rsplit_once("(os error ").and_then(|(_, rest)| rest.trim_end_matches(')').parse::<i32>().ok());
        if code.is_some_and(|code| matches!((code as u32) >> 16, 0x8009 | 0x800B)) {
            return Kind::Tls;
        }
        if text.contains("dns error") || text.contains("failed to lookup address") {
            return Kind::HostLookup;
        }
        if ["certificate", "handshake", "tls", "ssl"].iter().any(|word| text.contains(word)) {
            return Kind::Tls;
        }
        next = cause.source();
    }
    if connect { Kind::Connection } else { Kind::Unknown }
}

/// A request that got no answer, or lost it half way.
pub fn transport(error: reqwest::Error) -> anyhow::Error {
    if let Some(code) = error.status() {
        return status(code.as_u16());
    }
    let error = error.without_url();
    anyhow::anyhow!(match kind_of(&error, error.is_timeout(), error.is_connect() || error.is_body()) {
        Kind::Timeout => "请求超时，请检查网络或代理后重试".to_string(),
        Kind::HostLookup => "无法解析服务器地址，请确认链接正确且 DNS 可用".into(),
        Kind::Connection => "无法连接到服务器，请检查网络连接或代理设置".into(),
        Kind::Tls => "安全连接失败，服务器证书可能无效，或连接被拦截".into(),
        Kind::Unknown => format!("网络请求失败：{error}"),
    })
}

/// _httpStatusMessage.
pub fn status(code: u16) -> anyhow::Error {
    anyhow::anyhow!(match code {
        401 | 403 | 407 => format!("服务器拒绝访问（HTTP {code}），链接可能已过期或凭据有误"),
        404 | 410 => format!("该地址下没有内容（HTTP {code}），请确认链接是否正确"),
        429 => "请求过于频繁（HTTP 429），请稍后再试".into(),
        500..=599 => format!("服务器出现问题（HTTP {code}），请稍后再试"),
        _ => format!("服务器拒绝了请求（HTTP {code}）"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn statuses_say_what_to_do_about_them() {
        for (code, part) in [(403, "凭据有误"), (410, "没有内容"), (429, "过于频繁"), (502, "稍后再试"), (418, "拒绝了请求")] {
            let text = status(code).to_string();
            assert!(text.contains(part) && text.contains(&code.to_string()), "{text}");
        }
    }

    #[test]
    #[ignore = "isolated loopback sockets"]
    fn a_refused_or_broken_connection_is_told_apart_and_never_shows_its_url() {
        let client = reqwest::blocking::Client::builder().no_proxy().timeout(std::time::Duration::from_millis(400)).build().unwrap();
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        // A refusal that takes Windows its retries may run into the timeout.
        let text = transport(client.get(format!("http://{free}/?token=secret")).send().unwrap_err()).to_string();
        assert!(text.contains("无法连接到服务器") || text.contains("请求超时"), "{text}");
        assert!(!text.contains("secret"));
        // Plain text where a TLS handshake is expected.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let answer = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let _ = socket.read(&mut [0; 512]);
            let _ = socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        });
        let text = transport(client.get(format!("https://{address}/?token=secret")).send().unwrap_err()).to_string();
        assert!(text.contains("安全连接失败"), "{text}");
        assert!(!text.contains("secret"));
        answer.join().unwrap();
        // Accepted and then silent.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let error = client.get(format!("http://{}/?token=secret", silent.local_addr().unwrap())).send().unwrap_err();
        assert!(transport(error).to_string().contains("请求超时"));
    }
}
