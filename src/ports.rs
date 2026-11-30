//! general.dart PortItem and general/port_form.dart: the owned core's
//! mixed port (this app's managed port) and the HTTP, SOCKS, redir and
//! TProxy ports, 0 when off.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

const MIN: u16 = 1024;
const MAX: u16 = 49151;
/// _handleReset: defaultMixedPort and the others off.
pub const DEFAULT_MIXED: u16 = 7890;
pub const LABELS: [&str; 5] = ["混合端口", "端口", "Socks端口", "Redir端口", "Tproxy端口"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InboundPorts {
    pub http: u16,
    pub socks: u16,
    pub redir: u16,
    pub tproxy: u16,
}

impl InboundPorts {
    /// task.dart inboundConfigOf's port keys.
    pub fn keys(&self) -> [(&'static str, u16); 4] {
        [("port", self.http), ("socks-port", self.socks), ("redir-port", self.redir), ("tproxy-port", self.tproxy)]
    }
}

/// _PortFormState.validatePort over every field, plus the controller's
/// port, which the core also listens on: the first field at fault and why.
pub fn issue(values: &[&str; 5], controller: Option<u16>) -> Option<(usize, String)> {
    let parsed: Vec<Option<u32>> = values.iter().map(|v| v.trim().parse::<u32>().ok()).collect();
    for (i, value) in values.iter().enumerate() {
        let label = LABELS[i];
        let value = value.trim();
        if value.is_empty() {
            return Some((i, format!("{label}不能为空")));
        }
        let Some(port) = parsed[i] else {
            return Some((i, format!("{label}必须为数字")));
        };
        if i > 0 && port == 0 {
            continue;
        }
        if port < u32::from(MIN) || port > u32::from(MAX) {
            return Some((i, format!("{label} 必须在 {MIN} 到 {MAX} 之间")));
        }
        let taken = parsed.iter().enumerate().any(|(j, other)| j != i && *other == Some(port));
        if taken || controller.map(u32::from) == Some(port) {
            return Some((i, "请输入不同的端口".into()));
        }
    }
    None
}

/// The five ports once [`issue`] passes: (mixed, the others).
pub fn parse(values: &[&str; 5], controller: Option<u16>) -> Result<(u16, InboundPorts)> {
    if let Some((_, message)) = issue(values, controller) {
        bail!(message);
    }
    let n = |i: usize| values[i].trim().parse::<u16>().unwrap_or(0);
    Ok((n(0), InboundPorts { http: n(1), socks: n(2), redir: n(3), tproxy: n(4) }))
}

/// mihomo keeps running when a listener cannot bind, so a port that is
/// newly chosen must be free now.
pub fn ensure_free(label: &str, port: u16) -> Result<()> {
    if port != 0 && std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        bail!("{label} {port} 已被占用");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_validate_as_the_upstream_form() {
        assert_eq!(issue(&["7890", "0", "0", "0", "0"], Some(9090)), None);
        assert_eq!(issue(&["", "0", "0", "0", "0"], None), Some((0, "混合端口不能为空".into())));
        assert_eq!(issue(&["7890", "x", "0", "0", "0"], None), Some((1, "端口必须为数字".into())));
        assert_eq!(issue(&["0", "0", "0", "0", "0"], None), Some((0, "混合端口 必须在 1024 到 49151 之间".into())));
        assert_eq!(issue(&["7890", "80", "0", "0", "0"], None), Some((1, "端口 必须在 1024 到 49151 之间".into())));
        assert_eq!(issue(&["7890", "7891", "7891", "0", "0"], None), Some((1, "请输入不同的端口".into())));
        assert_eq!(issue(&["9090", "0", "0", "0", "0"], Some(9090)), Some((0, "请输入不同的端口".into())));
        let (mixed, ports) = parse(&["17890", "17891", "0", "0", " 17892 "], None).unwrap();
        assert_eq!((mixed, ports.http, ports.tproxy), (17890, 17891, 17892));
        let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(ensure_free("端口", busy.local_addr().unwrap().port()).is_err());
        assert!(ensure_free("端口", 0).is_ok());
    }
}
