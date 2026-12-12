use anyhow::{bail, Context, Result};
use reqwest::{blocking::Client, Method};
use serde_json::Value;
use std::time::Duration;
use url::Url;

#[derive(Clone)]
pub struct Api {
    event_core: Option<crate::event_core::Client>,
    client: Client,
    base: Url,
    secret: String,
}

impl Api {
    pub fn proxy_definition(&self, name: &str) -> Result<Value> {
        let core = self
            .event_core
            .as_ref()
            .context("读取完整节点定义需要原版事件内核")?;
        let value = core.call("proxy.definition", serde_json::json!({"name":name}))?;
        if !value.is_object() {
            bail!("该节点没有可导入的定义");
        }
        Ok(value)
    }
    pub fn new(endpoint: &str, secret: &str) -> Result<Self> {
        let mut base = Url::parse(endpoint.trim()).context("控制器地址格式错误")?;
        if !matches!(base.scheme(), "http" | "https")
            || base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || !matches!(base.path(), "" | "/")
        {
            bail!("请输入 http://主机:端口 格式的控制器地址");
        }
        base.set_path("/");
        Ok(Self {
            event_core: None,
            client: Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(8))
                .build()?,
            base,
            secret: secret.to_owned(),
        })
    }

    pub fn with_events(mut self, client: crate::event_core::Client) -> Self {
        self.event_core = Some(client);
        self
    }

    pub fn url(&self, parts: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP URL")
            .clear()
            .extend(parts);
        url
    }

    pub fn request(&self, method: Method, parts: &[&str], body: Option<Value>) -> Result<Value> {
        if let Some(core) = &self.event_core {
            if parts == ["configs"] && method == Method::PATCH {
                return core.call("config.update", body.unwrap_or_default());
            }
            if parts == ["configs"] && method == Method::PUT {
                let body = body.context("缺少配置")?;
                let payload = body["payload"].as_str().context("缺少配置内容")?;
                if let Some(selected) = body.get("selected-map") {
                    return core.reload_with_rollback(
                        payload,
                        selected.clone(),
                        body["rollback-selected-map"].clone(),
                    );
                }
                let proxies = self.get(&["proxies"])?;
                let selected: serde_json::Map<String, Value> = proxies["proxies"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(name, p)| {
                        if p["type"]
                            .as_str()
                            .is_some_and(|t| t.eq_ignore_ascii_case("Selector"))
                        {
                            p["now"].as_str().map(|n| (name.clone(), n.into()))
                        } else {
                            None
                        }
                    })
                    .collect();
                return core.reload(payload, Value::Object(selected));
            }
            if method == Method::PUT && parts.first() == Some(&"providers") && parts.len() == 3 {
                return core.call("provider.update", serde_json::json!({"name":parts[2]}));
            }
            if method == Method::POST && parts == ["configs", "geo"] {
                for kind in ["GEOIP", "GEOSITE", "MMDB", "ASN"] {
                    core.call("geo.update", serde_json::json!({"type":kind}))?;
                }
                return Ok(Value::Null);
            }
        }
        let updating_resource = parts == ["configs", "geo"]
            || (parts.first() == Some(&"providers") && method == Method::PUT);
        let mut req = self.client.request(method, self.url(parts));
        if updating_resource {
            req = req.timeout(Duration::from_secs(60));
        }
        if !self.secret.is_empty() {
            req = req.bearer_auth(&self.secret);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let mut response = req.send().map_err(|error| {
            let message=if error.is_connect() {
                format!("无法连接控制器 {}。该地址没有可用的管理接口；代理端口不能用作控制器。请点击“一键初始化并连接”，或在原版客户端开启外部控制后填写其地址。", self.base)
            } else if error.is_timeout() {
                format!("控制器 {} 响应超时，请检查内核状态和地址。", self.base)
            } else {
                "控制器请求失败，请检查地址、证书和连接设置。".into()
            };
            anyhow::Error::new(error).context(message)
        })?;
        let status = response.status();
        // Bound every response, including error bodies, to keep memory predictable.
        let mut bytes = Vec::new();
        use std::io::Read;
        response
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            bail!("内核响应超过 4 MiB，请减少记录或规则数量");
        }
        if !status.is_success() {
            if status.as_u16() == 401 {
                bail!("控制器认证失败，请检查 Secret");
            }
            bail!("内核请求失败：HTTP {}", status.as_u16());
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).context("内核返回了无效 JSON")
    }
    pub fn get(&self, parts: &[&str]) -> Result<Value> {
        self.request(Method::GET, parts, None)
    }
    pub fn patch(&self, body: Value) -> Result<Value> {
        self.request(Method::PATCH, &["configs"], Some(body))
    }
    pub fn select(&self, group: &str, node: &str) -> Result<Value> {
        if let Some(core) = &self.event_core {
            let response = core.call(
                "proxy.select",
                serde_json::json!({"group-name":group,"proxy-name":node}),
            )?;
            if let Some(message) = response["message"].as_str().filter(|m| !m.is_empty()) {
                bail!("{message}");
            }
            return Ok(response);
        }
        self.request(
            Method::PUT,
            &["proxies", group],
            Some(serde_json::json!({"name":node})),
        )
    }
    pub fn after_selection(&self, close: bool) -> Result<()> {
        if let Some(core) = &self.event_core {
            core.call(
                if close {
                    "connection.closeAll"
                } else {
                    "connection.reset"
                },
                Value::Null,
            )?;
        } else if close {
            self.request(Method::DELETE, &["connections"], None)?;
        }
        // HTTP has no equivalent of resolver.ResetConnection. Keeping existing
        // connections here is intentional; do not substitute closeAll.
        Ok(())
    }
    pub fn set_probe_timeout(&self, timeout: u64) -> Result<()> {
        if let Some(core) = &self.event_core {
            core.set_probe_timeout(timeout)?;
        }
        Ok(())
    }
    pub fn restore_selections(
        &self,
        selected: &std::collections::HashMap<String, String>,
    ) -> Result<()> {
        if selected.is_empty() {
            return Ok(());
        }
        let data = self.get(&["proxies"])?;
        for (group, node) in selected {
            let p = &data["proxies"][group];
            if !crate::proxies::selectable(p["type"].as_str().unwrap_or("")) {
                continue;
            }
            if node.is_empty() && crate::proxies::computed(p["type"].as_str().unwrap_or("")) {
                self.select(group, node)?;
            } else if p["all"]
                .as_array()
                .is_some_and(|members| members.iter().any(|n| n.as_str() == Some(node)))
            {
                self.select(group, node)?;
            }
        }
        Ok(())
    }
    pub fn reload_profile(
        &self,
        payload: &str,
        selected: &std::collections::HashMap<String, String>,
        rollback: &std::collections::HashMap<String, String>,
    ) -> Result<()> {
        // Native setup restores names before provider loading (upstream
        // patchSelectGroup); stale names safely fall through inside the core.
        self.request(Method::PUT, &["configs"], Some(serde_json::json!({"payload":payload,"selected-map":selected,"rollback-selected-map":rollback})))?;
        if self.event_core.is_none() {
            self.restore_selections(selected)?;
        }
        Ok(())
    }
    pub fn probe(&self, name: &str, target: &str, timeout: u64) -> Result<Option<i64>> {
        if let Some(core) = &self.event_core {
            match core.call(
                "proxy.testDelay",
                serde_json::json!({"proxy-name":name,"test-url":target,"timeout":timeout}),
            ) {
                Ok(v) => {
                    if v.is_null() {
                        return Ok(None);
                    }
                    return v["value"]
                        .as_i64()
                        .filter(|n| (-2..=65535).contains(n))
                        .map(Some)
                        .context("内核未返回有效测速结果");
                }
                Err(e) if e.to_string().contains("unknown method") => {}
                Err(_) => bail!("原版内核测速调用失败"),
            }
        }
        let mut url = self.url(&["proxies", name, "delay"]);
        url.query_pairs_mut()
            .append_pair("url", target)
            .append_pair("timeout", &timeout.to_string());
        let mut req = self
            .client
            .get(url)
            .timeout(Duration::from_millis(timeout + 2000));
        if !self.secret.is_empty() {
            req = req.bearer_auth(&self.secret);
        }
        let response = match req.send() {
            Ok(r) => r,
            Err(e) if e.is_connect() => bail!("控制器测速接口无法连接"),
            Err(e) => return Ok(Some(if e.is_timeout() { -1 } else { -2 })),
        };
        if !response.status().is_success() {
            return Ok(Some(if response.status().as_u16() == 504 {
                -1
            } else {
                -2
            }));
        }
        use std::io::Read;
        let mut body = Vec::new();
        response.take(16 * 1024 + 1).read_to_end(&mut body)?;
        anyhow::ensure!(body.len() <= 16 * 1024, "测速响应超过 16 KiB");
        let value: Value = serde_json::from_slice(&body).context("测速返回无效 JSON")?;
        let n = value["delay"].as_i64().context("测速未返回有效延迟")?;
        Ok(Some(if n > 0 { n } else { -1 }))
    }
    pub fn clear_dns_cache(&self) -> Result<()> {
        let core = self
            .event_core
            .as_ref()
            .context("清除 DNS 缓存需要原版事件内核")?;
        core.call("dns.clearCache", Value::Null)?;
        Ok(())
    }
    /// The current rates and the totals, upload first.
    pub fn traffic(&self, only_proxy: bool) -> Result<Option<[u64; 4]>> {
        let Some(core) = &self.event_core else {
            return Ok(None);
        };
        let current = core.call(
            "traffic.current",
            serde_json::json!({"only-proxy":only_proxy}),
        )?;
        let total = core.call(
            "traffic.total",
            serde_json::json!({"only-proxy":only_proxy}),
        )?;
        let read = |v: &Value, k: &str| v[k].as_u64().context("内核流量计数无效");
        Ok(Some([
            read(&current, "up")?,
            read(&current, "down")?,
            read(&total, "up")?,
            read(&total, "down")?,
        ]))
    }
    pub fn logs(&self) -> Result<reqwest::blocking::Response> {
        let mut req = self
            .client
            .get(self.url(&["logs"]))
            .query(&[("level", "info")]);
        if !self.secret.is_empty() {
            req = req.bearer_auth(&self.secret);
        }
        Ok(req.send()?.error_for_status()?)
    }
    /// getMemoryStats; an external controller only tells what it has in use.
    pub fn memory_stats(&self) -> Result<MemoryStats> {
        match &self.event_core {
            Some(core) => Ok(serde_json::from_value(core.call("core.memory", Value::Null)?)?),
            None => Ok(MemoryStats { rss: self.memory()?, ..MemoryStats::default() }),
        }
    }
    pub fn memory(&self) -> Result<u64> {
        use std::io::{BufRead, BufReader, Read};
        let mut req = self.client.get(self.url(&["memory"]));
        if !self.secret.is_empty() {
            req = req.bearer_auth(&self.secret);
        }
        let response = req.send()?.error_for_status()?;
        let mut line = Vec::new();
        BufReader::new(response)
            .take(16 * 1024)
            .read_until(b'\n', &mut line)?;
        let value: Value = serde_json::from_slice(&line)?;
        value["inuse"].as_u64().context("内核未提供内存数据")
    }
}

/// CoreMemoryStats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct MemoryStats {
    pub rss: u64,
    pub heap_inuse: u64,
    pub heap_idle: u64,
    pub stack_inuse: u64,
    pub runtime_other: u64,
}
impl MemoryStats {
    pub fn runtime_total(&self) -> u64 {
        self.heap_inuse + self.heap_idle + self.stack_inuse + self.runtime_other
    }
}

pub fn bytes(value: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut n = value as f64;
    let mut i = 0;
    while n >= 1024.0 && i < units.len() - 1 {
        n /= 1024.0;
        i += 1;
    }
    format!("{n:.1} {}", units[i])
}

#[cfg(test)]
mod tests {
    #[test]
    fn dns_cache_clear_requires_native_core_without_sending_http() {
        let api = super::Api::new("http://127.0.0.1:1", "").unwrap();
        assert!(api
            .clear_dns_cache()
            .unwrap_err()
            .to_string()
            .contains("原版事件内核"));
    }

    use super::*;
    #[test]
    fn encodes_node_names_as_one_path_segment() {
        let api = Api::new("http://127.0.0.1:9090", "").unwrap();
        assert_eq!(
            api.url(&["proxies", "香港/A #1"])
                .path_segments()
                .unwrap()
                .count(),
            2
        );
        assert!(api.url(&["proxies", "香港/A #1"]).as_str().contains("%2F"));
    }
    #[test]
    fn rejects_non_controller_urls() {
        for endpoint in [
            "file:///tmp/core",
            "http://user:secret@localhost",
            "http://localhost/path",
            "http://localhost?secret=x",
        ] {
            assert!(Api::new(endpoint, "").is_err());
        }
    }
    #[test]
    fn formats_memory() {
        assert_eq!(bytes(1048576), "1.0 MB");
    }
    #[test]
    fn closed_controller_has_an_actionable_chinese_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let api = Api::new(&format!("http://{address}"), "").unwrap();
        let error = api.get(&["version"]).unwrap_err().to_string();
        assert!(error.contains("管理接口"));
        assert!(error.contains("一键初始化"));
        assert!(!error.contains("error sending request"));
    }
    #[test]
    fn sends_authenticated_selection_and_handles_empty_response() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let (consumed, finished) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut raw = Vec::new();
            loop {
                let mut buf = [0; 1024];
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&raw[..end]).to_lowercase();
                    let len = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .unwrap_or("0")
                        .parse::<usize>()
                        .unwrap();
                    if raw.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
            // Hold the socket until the client has consumed the 204 headers. On Windows,
            // closing a fixture connection at this point can race the client's read.
            let _ = finished.recv_timeout(Duration::from_secs(5));
            String::from_utf8(raw).unwrap()
        });
        let api = Api::new(&endpoint, "test-secret").unwrap();
        let result = api.select("Group / A", "Node B");
        let _ = consumed.send(());
        assert!(result.unwrap().is_null());
        let request = server.join().unwrap();
        assert!(request.starts_with("PUT /proxies/Group%20%2F%20A HTTP/1.1"));
        assert!(request
            .to_lowercase()
            .contains("authorization: bearer test-secret"));
        assert!(request.contains(r#"{"name":"Node B"}"#));
    }
}
