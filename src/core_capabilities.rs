//! Port of FlClash v0.9.6 `lib/models/capabilities.dart` (CoreCapabilities)
//! and `providers/actions/core.dart:_loadCapabilities`: what the running core
//! can do, read once from Concord's `core.capabilities` when it starts. A
//! core that does not answer it (the Go event core, mihomo) supports
//! everything.
//!
//! Adaptation: upstream keeps it in a Riverpod provider; here one value
//! shared by the worker (custom import) and the UI thread (node form,
//! overrides), set when a core starts.
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::RwLock;

// Assumed for a core that reports no `ss-plugins` or `congestion-controllers`.
const UNSUPPORTED_SS_PLUGINS: [&str; 4] = ["restls", "gost-plugin", "kcptun", "jls"];
const SUPPORTED_TUN_CONGESTION: [&str; 2] = ["cubic", "reno"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// False for a core that reported nothing, which supports everything.
    pub restricted: bool,
    pub implementation: String,
    pub version: String,
    pub proxy_types: BTreeSet<String>,
    pub transports: BTreeSet<String>,
    pub rule_types: BTreeSet<String>,
    pub ss_plugins: Option<BTreeSet<String>>,
    pub congestion_controllers: Option<BTreeSet<String>>,
}

static CURRENT: RwLock<Option<Capabilities>> = RwLock::new(None);

impl Capabilities {
    /// CoreCapabilities.everything.
    pub fn everything() -> Self {
        Self::default()
    }

    /// rpc_core_api.dart CapabilitiesInfo.fromJson with mapping.dart
    /// capabilitiesOf: Concord always reports the plugin and controller lists.
    pub fn from_reply(reply: &Value) -> Self {
        let names = |key: &str| -> BTreeSet<String> {
            reply[key].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
        };
        Self {
            restricted: true,
            implementation: reply["implementation"].as_str().unwrap_or("").into(),
            version: reply["version"].as_str().unwrap_or("").into(),
            proxy_types: names("proxyTypes"),
            transports: names("transports"),
            rule_types: names("ruleTypes"),
            ss_plugins: Some(names("ssPlugins")),
            congestion_controllers: Some(names("congestionControllers")),
        }
    }

    pub fn supports_proxy_type(&self, kind: &str) -> bool {
        !self.restricted || self.proxy_types.contains(kind)
    }

    pub fn supports_network(&self, network: &str) -> bool {
        !self.restricted || network == "tcp" || self.transports.contains(network)
    }

    pub fn supports_ss_plugin(&self, plugin: &str) -> bool {
        if !self.restricted {
            return true;
        }
        match &self.ss_plugins {
            Some(reported) => reported.contains(plugin),
            None => !UNSUPPORTED_SS_PLUGINS.contains(&plugin),
        }
    }

    pub fn supports_tun_congestion_controller(&self, name: &str) -> bool {
        if !self.restricted {
            return true;
        }
        match &self.congestion_controllers {
            Some(reported) => reported.contains(name),
            None => SUPPORTED_TUN_CONGESTION.contains(&name),
        }
    }

    /// supportedChoices: the network and plugin choices the core can run;
    /// other fields keep all theirs.
    pub fn supported_choices<'a>(&self, field: crate::proxy_schema::ProxyField, choices: &[&'a str]) -> Vec<&'a str> {
        use crate::proxy_schema::ProxyField;
        choices
            .iter()
            .copied()
            .filter(|c| match field {
                ProxyField::Network => self.supports_network(c),
                ProxyField::Plugin => self.supports_ss_plugin(c),
                _ => true,
            })
            .collect()
    }
}

/// coreCapabilitiesStateProvider: everything until a core reports less.
pub fn current() -> Capabilities {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or_default()
}

pub fn set(capabilities: Capabilities) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(capabilities);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy_schema::ProxyField;
    use serde_json::json;

    /// capabilities_test.dart: an unreported core supports everything, a
    /// reporting one only what it lists, TCP always.
    #[test]
    fn a_core_supports_what_it_reports() {
        let all = Capabilities::everything();
        assert!(all.supports_proxy_type("ssr") && all.supports_network("kcp") && all.supports_ss_plugin("restls"));
        assert!(all.supports_tun_congestion_controller("bbr"));
        let concord = Capabilities::from_reply(&json!({
            "implementation": "concord", "version": "0.1.0",
            "proxyTypes": ["ss", "vmess"], "transports": ["ws", "grpc"], "ruleTypes": ["DOMAIN"],
            "ssPlugins": ["obfs"], "congestionControllers": ["cubic"],
        }));
        assert!(concord.supports_proxy_type("ss") && !concord.supports_proxy_type("ssr"));
        assert!(concord.supports_network("tcp") && concord.supports_network("ws") && !concord.supports_network("h2"));
        assert!(concord.supports_ss_plugin("obfs") && !concord.supports_ss_plugin("v2ray-plugin"));
        assert!(concord.supports_tun_congestion_controller("cubic") && !concord.supports_tun_congestion_controller("reno"));
        assert_eq!(concord.supported_choices(ProxyField::Network, &["tcp", "ws", "h2"]), ["tcp", "ws"]);
        assert_eq!(concord.supported_choices(ProxyField::Plugin, &["obfs", "kcptun"]), ["obfs"]);
        assert_eq!(concord.supported_choices(ProxyField::Protocol, &["udp", "faketcp"]), ["udp", "faketcp"]);
        // An empty report means none, not the assumed ones.
        let empty = Capabilities::from_reply(&json!({"ssPlugins": [], "congestionControllers": []}));
        assert!(!empty.supports_ss_plugin("obfs") && !empty.supports_tun_congestion_controller("cubic"));
        // Without the lists, the assumed ones.
        let unlisted = Capabilities { ss_plugins: None, congestion_controllers: None, ..concord };
        assert!(unlisted.supports_ss_plugin("obfs") && !unlisted.supports_ss_plugin("kcptun"));
        assert!(unlisted.supports_tun_congestion_controller("reno") && !unlisted.supports_tun_congestion_controller("bbr"));
    }
}
