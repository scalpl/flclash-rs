//! FlClash v0.9.4 `plugins/rust_api/rust/src/proxy/{mod,pac}.rs` (7633c3c):
//! what the system proxy points at, and the PAC script served from a
//! loopback listener with `%mixed-port%` replaced. Writing it into the
//! Windows settings stays in `platform.rs`.
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const PAC_PATH: &str = "/flclash.pac";
pub const PAC_PORT_PLACEHOLDER: &str = "%mixed-port%";
const MAX_REQUEST_BYTES: usize = 16 * 1024;

/// models/config.dart defaultPacScript.
pub const DEFAULT_PAC_SCRIPT: &str = r#"function FindProxyForURL(url, host) {
  if (isPlainHostName(host)) {
    return "DIRECT";
  }
  return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT";
}
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The proxy server and the WinINet bypass list.
    Manual { server: String, bypass: String },
    Pac { url: String },
}

/// proxyState: PAC mode serves the script, otherwise the port and the
/// bypass domains.
pub fn target(network: &crate::network::Network, port: u16) -> anyhow::Result<Target> {
    if network.pac_mode {
        let script = network.pac_script.replace(PAC_PORT_PLACEHOLDER, &port.to_string());
        let url = serve(script).ok_or_else(|| anyhow::anyhow!("无法启动 PAC 脚本服务"))?;
        return Ok(Target::Pac { url });
    }
    Ok(Target::Manual { server: format!("127.0.0.1:{port}"), bypass: network.windows_bypass() })
}

static SCRIPT: Mutex<String> = Mutex::new(String::new());
static REVISION: AtomicU64 = AtomicU64::new(0);

/// pac.rs serve: the listener stays up for the life of the process; each
/// call gets a fresh query so a system that caches the file by URL fetches
/// the new script.
pub fn serve(script: String) -> Option<String> {
    *SCRIPT.lock().unwrap_or_else(|p| p.into_inner()) = script;
    let address = (*listener_address())?;
    let revision = REVISION.fetch_add(1, Ordering::SeqCst);
    Some(format!("http://{address}{PAC_PATH}?v={revision}"))
}

fn listener_address() -> &'static Option<SocketAddr> {
    static ADDRESS: OnceLock<Option<SocketAddr>> = OnceLock::new();
    ADDRESS.get_or_init(|| {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        let address = listener.local_addr().ok()?;
        std::thread::Builder::new()
            .name("system-proxy-pac".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = std::thread::Builder::new().name("system-proxy-pac-request".into()).spawn(move || respond(stream));
                }
            })
            .ok()?;
        Some(address)
    })
}

fn respond(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(read) if read > 0 && head.len() + read <= MAX_REQUEST_BYTES => head.extend_from_slice(&buffer[..read]),
            _ => return,
        }
    }
    let script = SCRIPT.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let _ = stream.write_all(&response(&String::from_utf8_lossy(&head), &script));
}

fn response(head: &str, script: &str) -> Vec<u8> {
    let mut parts = head.lines().next().unwrap_or_default().split(' ');
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    let (status, body) = match method {
        "GET" | "HEAD" if path == PAC_PATH && !script.is_empty() => ("200 OK", script),
        "GET" | "HEAD" => ("404 Not Found", ""),
        _ => ("405 Method Not Allowed", ""),
    };
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    if method != "HEAD" {
        response.extend_from_slice(body.as_bytes());
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn serves_the_script_at_its_path_only() {
        let reply = text(response("GET /flclash.pac?v=3 HTTP/1.1\r\n", "function x() {}"));
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(reply.contains("Content-Length: 15\r\n"));
        assert!(reply.ends_with("\r\n\r\nfunction x() {}"));
        assert!(text(response("HEAD /flclash.pac HTTP/1.1\r\n", "abc")).ends_with("\r\n\r\n"));
        assert!(text(response("GET / HTTP/1.1\r\n", "abc")).starts_with("HTTP/1.1 404"));
        assert!(text(response("GET /flclash.pac HTTP/1.1\r\n", "")).starts_with("HTTP/1.1 404"));
        assert!(text(response("POST /flclash.pac HTTP/1.1\r\n", "abc")).starts_with("HTTP/1.1 405"));
    }

    #[test]
    fn pac_mode_serves_the_latest_script_with_the_port_over_loopback() {
        let mut network = crate::network::Network::default();
        assert_eq!(
            target(&network, 7890).unwrap(),
            Target::Manual { server: "127.0.0.1:7890".into(), bypass: network.windows_bypass() }
        );
        network.pac_mode = true;
        let Target::Pac { url: first } = target(&network, 7890).unwrap() else { panic!() };
        let Target::Pac { url } = target(&network, 7891).unwrap() else { panic!() };
        assert_ne!(first, url, "a fresh query per start");
        let address = url.strip_prefix("http://").and_then(|r| r.split_once('/')).map(|(a, _)| a.to_owned()).unwrap();
        assert!(address.starts_with("127.0.0.1:"));
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(b"GET /flclash.pac HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.contains("PROXY 127.0.0.1:7891; SOCKS5 127.0.0.1:7891; DIRECT"), "{reply}");
        assert!(!reply.contains(PAC_PORT_PLACEHOLDER));
    }
}
