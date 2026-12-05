//! FlClash `lib/common/webdav.dart` (DAVTransport, _DigestChallenge) and
//! `lib/common/dav_client.dart` (DAVClient): the account's address is a
//! base under which the backup lives at `/FlClash/<file name>`; MKCOL
//! creates that directory (405 means it is there), OPTIONS checks the
//! connection, redirects are followed by hand so a PUT stays a PUT, and
//! credentials never follow a redirect to another origin. Basic is sent
//! first; a 401 with a Digest (MD5) challenge is answered once.
//!
//! Adaptations: reqwest's blocking client in place of Dio, with the app's
//! certificate setting; a download is capped at the backup size limit.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// constant.dart appName: the directory the backup goes in.
pub const ROOT: &str = "/FlClash";
/// models/common.dart defaultDavFileName.
pub const DEFAULT_FILE_NAME: &str = "backup.zip";
const MAX_REDIRECTS: usize = 5;
const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

/// models/common.dart DAVProps. The password is kept as a DPAPI blob for
/// this user and machine, like a profile's age key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dav {
    pub uri: String,
    pub user: String,
    #[serde(rename = "password_dpapi", with = "crate::store::protected_key", skip_serializing_if = "String::is_empty")]
    pub password: String,
    pub file_name: String,
}

/// input_limits.dart TextInputLimits.uri / userName / password / fileName.
pub const URI_MAX: usize = 2048;

/// common.dart _encodeDavPassword / _decodeDavPassword: config.json keeps the
/// password lightly masked ("v1.<nonce>.<bytes>", base64url), which only
/// avoids showing it in plain text.
const PASSWORD_MASK: [u8; 16] = [0x9d, 0x42, 0xe7, 0x1b, 0x68, 0xb4, 0x35, 0xca, 0x7f, 0x20, 0xd1, 0x56, 0x83, 0xfa, 0x0c, 0xa9];
fn mask(bytes: &[u8], nonce: &[u8]) -> Vec<u8> {
    bytes.iter().enumerate().map(|(i, b)| b ^ nonce[i % nonce.len()] ^ PASSWORD_MASK[i % PASSWORD_MASK.len()]).collect()
}
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
fn b64url(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}
fn unb64url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut n, mut bits) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        n = n << 6 | B64.iter().position(|b| *b == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}
pub fn encode_password(password: &str) -> String {
    if password.is_empty() {
        return String::new();
    }
    let mut nonce = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce);
    format!("v1.{}.{}", b64url(&nonce), b64url(&mask(password.as_bytes(), &nonce)))
}
pub fn decode_password(value: &str) -> String {
    let parts: Vec<_> = value.split('.').collect();
    if parts.len() != 3 || parts[0] != "v1" {
        return value.into();
    }
    match (unb64url(parts[1]), unb64url(parts[2])) {
        (Some(nonce), Some(bytes)) if nonce.len() == 16 => String::from_utf8(mask(&bytes, &nonce)).unwrap_or_default(),
        _ => String::new(),
    }
}
pub const FILE_NAME_MAX: usize = 255;

impl Dav {
    /// _WebDAVFormState._issue: the first field that is not right, and why.
    pub fn issue(uri: &str, user: &str, password: &str) -> Option<(&'static str, &'static str)> {
        let url_ok = uri.chars().count() <= URI_MAX
            && url::Url::parse(uri.trim()).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty()));
        if uri.is_empty() || !url_ok {
            return Some(("uri", "请输入有效的WebDAV地址"));
        }
        if user.is_empty() || user.chars().count() > crate::network::USERNAME_MAX {
            return Some(("user", "账号不能为空"));
        }
        if password.is_empty() || password.chars().count() > crate::network::PASSWORD_MAX {
            return Some(("password", "密码不能为空"));
        }
        None
    }
    pub fn file_name_issue(name: &str) -> Option<&'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Some("文件不能为空");
        }
        if name.chars().count() > FILE_NAME_MAX || name.contains(['/', '\\']) || name == "." || name == ".." {
            return Some("文件名无效");
        }
        None
    }
    pub fn client(&self) -> Result<Client> {
        Ok(Client {
            transport: Transport::new(&self.uri, &self.user, &self.password)?,
            file_name: if self.file_name.trim().is_empty() { DEFAULT_FILE_NAME.into() } else { self.file_name.trim().into() },
        })
    }
}

/// dav_client.dart DAVClient.
pub struct Client {
    transport: Transport,
    file_name: String,
}
impl Client {
    pub fn backup_file(&self) -> String {
        format!("{ROOT}/{}", self.file_name)
    }
    pub fn ping(&mut self) -> bool {
        self.transport.send("OPTIONS", "/", true, None, &[200, 204]).is_ok()
    }
    pub fn upload(&mut self, local: &Path) -> Result<()> {
        self.transport.send("MKCOL", ROOT, true, None, &[200, 201, 204, 405])?;
        let bytes = std::fs::read(local)?;
        let path = self.backup_file();
        self.transport.send("PUT", &path, false, Some(bytes), &[200, 201, 204])?;
        Ok(())
    }
    /// Writes a new file at `local`.
    pub fn download(&mut self, local: &Path) -> Result<()> {
        let path = self.backup_file();
        let response = self.transport.send("GET", &path, false, None, &[200, 206])?;
        let status = response.status().as_u16();
        let range = response.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v| v.to_str().ok()).map(String::from);
        let mut bytes = Vec::new();
        response.take(MAX_DOWNLOAD + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DOWNLOAD {
            bail!("远程备份超过 64 MiB");
        }
        if status == 206 && !covers_whole(range.as_deref(), bytes.len()) {
            bail!("WebDAV GET {path} failed: 206");
        }
        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(local)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        Ok(())
    }
}

/// _coversWhole: some servers answer a plain GET with a 206 spanning it all.
fn covers_whole(range: Option<&str>, length: usize) -> bool {
    let Some(rest) = range.map(str::trim).and_then(|r| r.get(..6).filter(|p| p.eq_ignore_ascii_case("bytes ")).map(|_| &r[6..])) else {
        return false;
    };
    let parse = || -> Option<(usize, usize, usize)> {
        let (span, total) = rest.trim().split_once('/')?;
        let (start, end) = span.split_once('-')?;
        Some((start.parse().ok()?, end.parse().ok()?, total.parse().ok()?))
    };
    matches!(parse(), Some((0, end, total)) if end + 1 == total && total == length)
}

struct Challenge {
    realm: String,
    nonce: String,
    qop: Option<String>,
    opaque: Option<String>,
    algorithm: Option<String>,
}
impl Challenge {
    /// _DigestChallenge.parse: MD5 only; anything else falls back to Basic.
    fn parse(header: &str) -> Option<Self> {
        let start = header.to_ascii_lowercase().find("digest")?;
        let mut values = std::collections::HashMap::new();
        let mut rest = &header[start + 6..];
        loop {
            rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
            let Some(eq) = rest.find('=') else { break };
            let key = rest[..eq].trim().to_ascii_lowercase();
            if key.is_empty() || !key.chars().all(|c| c.is_alphanumeric() || c == '_') {
                break;
            }
            rest = rest[eq + 1..].trim_start();
            let value;
            if let Some(quoted) = rest.strip_prefix('"') {
                let end = quoted.find('"')?;
                value = quoted[..end].to_string();
                rest = &quoted[end + 1..];
            } else {
                let end = rest.find(|c: char| c == ',' || c.is_whitespace()).unwrap_or(rest.len());
                value = rest[..end].to_string();
                rest = &rest[end..];
            }
            values.insert(key, value);
        }
        let nonce = values.get("nonce")?.clone();
        let algorithm = values.get("algorithm").cloned();
        if algorithm.as_deref().is_some_and(|a| !a.eq_ignore_ascii_case("MD5")) {
            return None;
        }
        let qop = values.get("qop").and_then(|raw| raw.split(',').map(|q| q.trim().to_ascii_lowercase()).find(|q| q == "auth"));
        Some(Self { realm: values.get("realm").cloned().unwrap_or_default(), nonce, qop, opaque: values.get("opaque").cloned(), algorithm })
    }
    fn authorize(&self, user: &str, password: &str, method: &str, url: &url::Url, count: u32) -> String {
        let md5 = |s: String| crate::tools::upstream_backup::md5_hex(s.as_bytes());
        let path = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };
        let ha1 = md5(format!("{user}:{}:{password}", self.realm));
        let ha2 = md5(format!("{method}:{path}"));
        let nc = format!("{count:08x}");
        let cnonce: String = (0..8).map(|_| format!("{:02x}", rand_byte())).collect();
        let response = match &self.qop {
            None => md5(format!("{ha1}:{}:{ha2}", self.nonce)),
            Some(qop) => md5(format!("{ha1}:{}:{nc}:{cnonce}:{qop}:{ha2}", self.nonce)),
        };
        let mut parts = vec![
            format!("username=\"{user}\""),
            format!("realm=\"{}\"", self.realm),
            format!("nonce=\"{}\"", self.nonce),
            format!("uri=\"{path}\""),
            format!("response=\"{response}\""),
        ];
        if let Some(a) = &self.algorithm {
            parts.push(format!("algorithm={a}"));
        }
        if let Some(o) = &self.opaque {
            parts.push(format!("opaque=\"{o}\""));
        }
        if let Some(q) = &self.qop {
            parts.push(format!("qop={q}"));
            parts.push(format!("nc={nc}"));
            parts.push(format!("cnonce=\"{cnonce}\""));
        }
        format!("Digest {}", parts.join(", "))
    }
}

fn rand_byte() -> u8 {
    let mut b = [0u8; 1];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b[0]
}

/// webdav.dart DAVTransport.
struct Transport {
    base: url::Url,
    user: String,
    password: String,
    http: reqwest::blocking::Client,
    digest: Option<Challenge>,
    count: u32,
}
impl Transport {
    fn new(uri: &str, user: &str, password: &str) -> Result<Self> {
        let base = url::Url::parse(uri.trim()).context("请输入有效的WebDAV地址")?;
        if !matches!(base.scheme(), "http" | "https") || base.host_str().is_none() {
            bail!("请输入有效的WebDAV地址");
        }
        Ok(Self {
            base,
            user: user.into(),
            password: password.into(),
            http: reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(60))
                .redirect(reqwest::redirect::Policy::none())
                .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs())
                .build()?,
            digest: None,
            count: 0,
        })
    }
    /// resolve: the base's path segments, then the path's; a collection
    /// ends in `/`.
    fn resolve(&self, path: &str, collection: bool) -> url::Url {
        let mut url = self.base.clone();
        url.set_query(None);
        url.set_fragment(None);
        let _ = url.set_username("");
        let _ = url.set_password(None);
        let mut segments: Vec<&str> = self.base.path_segments().into_iter().flatten().filter(|s| !s.is_empty()).collect();
        segments.extend(path.split('/').filter(|s| !s.is_empty()));
        if let Ok(mut out) = url.path_segments_mut() {
            out.clear();
            out.extend(segments);
            if collection {
                out.push("");
            }
        }
        url
    }
    fn same_origin(a: &url::Url, b: &url::Url) -> bool {
        a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port_or_known_default() == b.port_or_known_default()
    }
    fn authorization(&mut self, method: &str, url: &url::Url, origin: &url::Url) -> Option<String> {
        if !Self::same_origin(url, origin) || (self.user.is_empty() && self.password.is_empty()) {
            return None;
        }
        match &self.digest {
            None => Some(format!(
                "Basic {}",
                crate::mitm::base64::encode(format!("{}:{}", self.user, self.password).as_bytes())
            )),
            Some(challenge) => {
                self.count += 1;
                Some(challenge.authorize(&self.user, &self.password, method, url, self.count))
            }
        }
    }
    fn send(&mut self, method: &str, path: &str, collection: bool, body: Option<Vec<u8>>, accept: &[u16]) -> Result<reqwest::blocking::Response> {
        let origin = self.resolve(path, collection);
        let mut url = origin.clone();
        let mut retried = false;
        let mut redirects = 0;
        loop {
            let mut request = self.http.request(reqwest::Method::from_bytes(method.as_bytes())?, url.clone());
            if let Some(auth) = self.authorization(method, &url, &origin) {
                request = request.header(reqwest::header::AUTHORIZATION, auth);
            }
            if let Some(bytes) = &body {
                request = request.header(reqwest::header::CONTENT_TYPE, "application/octet-stream").body(bytes.clone());
            }
            let response = request.send().with_context(|| format!("WebDAV {method} {path} failed: no response"))?;
            let status = response.status().as_u16();
            if accept.contains(&status) {
                return Ok(response);
            }
            if status == 401 && !retried {
                let challenge = response
                    .headers()
                    .get_all(reqwest::header::WWW_AUTHENTICATE)
                    .iter()
                    .filter_map(|v| v.to_str().ok())
                    .find_map(Challenge::parse);
                if let Some(challenge) = challenge {
                    self.digest = Some(challenge);
                    self.count = 0;
                    retried = true;
                    continue;
                }
            }
            if [301, 302, 303, 307, 308].contains(&status) && redirects < MAX_REDIRECTS {
                if let Some(next) = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .filter(|l| !l.is_empty())
                    .and_then(|l| url.join(l).ok())
                {
                    url = next;
                    redirects += 1;
                    continue;
                }
            }
            let reason = response.status().canonical_reason().unwrap_or("");
            bail!("WebDAV {method} {path} failed: {status} {reason}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn password_mask_matches_common_dart() {
        // _encodeDavPassword with the nonce 0..16, as Dart's base64UrlEncode writes it.
        let upstream = "v1.AAECAwQFBgcICQoLDA0ODw==.7YBBax_G8HsFTfZtvsUxkqh10iBV";
        assert_eq!(decode_password(upstream), "pässwörd-0123456789");
        let ours = encode_password("pässwörd-0123456789");
        assert!(ours.starts_with("v1.") && !ours.contains("pässwörd"));
        assert_eq!(decode_password(&ours), "pässwörd-0123456789");
        assert_eq!(b64url(&[0u8; 16]), "AAAAAAAAAAAAAAAAAAAAAA==");
        // A plain value is kept as it is; a broken one reads as empty.
        assert_eq!(decode_password("plain"), "plain");
        assert_eq!(decode_password("v1.AAAA.AAAA"), "");
        assert_eq!(encode_password(""), "");
    }
    use std::net::TcpListener;

    #[test]
    fn paths_join_under_the_address_and_ranges_cover_the_whole() {
        let t = Transport::new("https://dav.invalid/remote.php/dav/?x=1", "u", "p").unwrap();
        assert_eq!(t.resolve("/FlClash", true).as_str(), "https://dav.invalid/remote.php/dav/FlClash/");
        assert_eq!(t.resolve("/FlClash/backup.zip", false).as_str(), "https://dav.invalid/remote.php/dav/FlClash/backup.zip");
        assert_eq!(t.resolve("/", true).as_str(), "https://dav.invalid/remote.php/dav/");
        assert!(covers_whole(Some("bytes 0-9/10"), 10));
        assert!(!covers_whole(Some("bytes 0-4/10"), 5));
        assert!(Dav::issue("dav.invalid", "u", "p").is_some_and(|(f, _)| f == "uri"));
        assert!(Dav::issue("https://dav.invalid", "", "p").is_some_and(|(f, _)| f == "user"));
        assert!(Dav::issue("https://dav.invalid", "u", "p").is_none());
        assert!(Dav::file_name_issue("a/b.zip").is_some());
        assert!(Challenge::parse("Basic realm=\"x\"").is_none());
        let c = Challenge::parse("Digest realm=\"r\", nonce=\"n\", qop=\"auth,auth-int\", opaque=\"o\"").unwrap();
        assert_eq!((c.realm.as_str(), c.nonce.as_str(), c.qop.as_deref(), c.opaque.as_deref()), ("r", "n", Some("auth"), Some("o")));
        assert!(Challenge::parse("Digest realm=\"r\", nonce=\"n\", algorithm=SHA-256").is_none());
    }

    /// A WebDAV server that wants Digest, has the directory already (405)
    /// and keeps the uploaded file; the client pings, uploads and downloads.
    #[test]
    fn upload_and_download_through_digest_under_the_flclash_directory() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/dav", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut stored = Vec::new();
            let mut seen = Vec::new();
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut raw = Vec::new();
                let (head, body) = loop {
                    let mut buf = [0; 4096];
                    let n = stream.read(&mut buf).unwrap();
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..end]).to_string();
                        let len = head.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length: ").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                        if raw.len() >= end + 4 + len {
                            break (head, raw[end + 4..end + 4 + len].to_vec());
                        }
                    }
                    assert!(n > 0);
                };
                let line = head.lines().next().unwrap().to_string();
                let digest = head.to_lowercase().contains("authorization: digest");
                seen.push(format!("{line} {}", if digest { "digest" } else { "basic" }));
                let reply: Vec<u8> = if !digest {
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"r\", nonce=\"n\", qop=\"auth\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                } else if line.starts_with("OPTIONS") {
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                } else if line.starts_with("MKCOL") {
                    b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                } else if line.starts_with("PUT") {
                    stored = body;
                    b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                } else {
                    let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", stored.len()).into_bytes();
                    r.extend_from_slice(&stored);
                    r
                };
                stream.write_all(&reply).unwrap();
                stream.flush().unwrap();
                let _ = stream.read_to_end(&mut Vec::new());
            }
            seen
        });
        let dir = std::env::temp_dir().join(format!("flclash-webdav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let upload = dir.join("up.zip");
        let download = dir.join("down.zip");
        let _ = std::fs::remove_file(&download);
        std::fs::write(&upload, b"zip bytes").unwrap();
        let dav = Dav { uri: base, user: "user".into(), password: "pass".into(), file_name: "b.zip".into() };
        let mut client = dav.client().unwrap();
        assert!(client.ping());
        client.upload(&upload).unwrap();
        client.download(&download).unwrap();
        assert_eq!(std::fs::read(&download).unwrap(), b"zip bytes");
        let seen = server.join().unwrap();
        assert_eq!(
            seen,
            [
                "OPTIONS /dav/ HTTP/1.1 basic",
                "OPTIONS /dav/ HTTP/1.1 digest",
                "MKCOL /dav/FlClash/ HTTP/1.1 digest",
                "PUT /dav/FlClash/b.zip HTTP/1.1 digest",
                "GET /dav/FlClash/b.zip HTTP/1.1 digest",
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
