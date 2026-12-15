//! The desktop rows of FlClash be847366 `lib/views/config/network.dart`
//! (NetworkListView on Windows): the system proxy's bypass domains
//! (NetworkProps.bypassDomain, plugins/proxy windowsBypassList), the stack
//! and interface name options, the TUN section's private-route bypass and
//! the outbound keep-alive numbers, applied to the runtime the way
//! `common/task.dart` does.
//!
//! Adaptations: the system proxy and TUN switches stay the app's live
//! actions; the TUN override keys are the 虚拟网卡 override page.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

/// models/config.dart defaultBypassDomain.
pub const DEFAULT_BYPASS_DOMAIN: &[&str] = &[
    "*zhihu.com",
    "*zhimg.com",
    "*jd.com",
    "100ime-iat-api.xfyun.cn",
    "*360buyimg.com",
    "localhost",
    "*.local",
    "127.*",
    "10.*",
    "172.16.*",
    "172.17.*",
    "172.18.*",
    "172.19.*",
    "172.2*",
    "172.30.*",
    "172.31.*",
    "192.168.*",
];

/// constant.dart windowsLocalBypass: WinINet's entry for every host
/// without a dot.
pub const WINDOWS_LOCAL_BYPASS: &str = "<local>";

/// platformDefaultBypassDomain (v0.9.4 ea458b5): Windows lists <local>
/// among the defaults as an entry the user may remove.
pub fn default_bypass_domain() -> Vec<String> {
    let mut list: Vec<String> = DEFAULT_BYPASS_DOMAIN.iter().map(|s| s.to_string()).collect();
    if cfg!(windows) {
        list.push(WINDOWS_LOCAL_BYPASS.into());
    }
    list
}

/// models/clash_config.dart privateRouteAddress.
pub const PRIVATE_ROUTE_ADDRESS: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "255.255.255.255/32",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

/// enum.dart TunStack.
pub const STACKS: &[&str] = &["gvisor", "system", "mixed", "mips"];
/// enum.dart InterfaceNameMode, with network.dart's labels.
pub const INTERFACE_NAME_MODES: &[(&str, &str)] = &[("clear", "清空"), ("follow", "跟随配置"), ("custom", "自定义")];
const MAX_UINT32: u64 = 0xFFFF_FFFF;
/// constant.dart appName: the desktop TUN device (TunExt.coreJson).
const DEVICE: &str = "FlClash";

/// config.dart AuthenticationProps (networkSetting.authentication).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Authentication {
    pub enable: bool,
    pub username: String,
    pub password: String,
}

/// input_limits.dart: TextInputLimits.userName and password.
pub const USERNAME_MAX: usize = 128;
pub const PASSWORD_MAX: usize = 512;
/// enum.dart ExternalControllerStatus.open: 127.0.0.1:9090.
pub const EXTERNAL_CONTROLLER_PORT: u16 = 9090;

impl Authentication {
    /// AuthenticationPropsExt.credentials.
    pub fn credentials(&self) -> Vec<String> {
        if self.enable && !self.username.is_empty() {
            vec![format!("{}:{}", self.username, self.password)]
        } else {
            Vec::new()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub authentication: Authentication,
    pub bypass_domain: Vec<String>,
    /// NetworkProps.pacMode / pacScript (v0.9.4 7633c3c).
    pub pac_mode: bool,
    pub pac_script: String,
    pub bypass_private_route: bool,
    pub stack: String,
    pub interface_name_mode: String,
    pub interface_name: String,
    pub disable_keep_alive: bool,
    pub keep_alive_idle: u64,
    pub keep_alive_interval: u64,
    /// patchClashConfig.tun.enable: every runtime the app writes carries
    /// the switch, so reloading a profile or settings keeps the TUN as it
    /// was.
    pub tun_enable: bool,
    /// NetworkProps.systemProxy: kept, and applied whenever a core of
    /// ours runs (SystemProxyQueue.apply: isStart && systemProxy).
    pub system_proxy: bool,
}

impl Default for Network {
    /// NetworkProps(), defaultClashConfig and defaultTun.
    fn default() -> Self {
        Self {
            authentication: Authentication::default(),
            bypass_domain: default_bypass_domain(),
            pac_mode: false,
            pac_script: crate::system_proxy::DEFAULT_PAC_SCRIPT.into(),
            bypass_private_route: true,
            stack: "mips".into(),
            interface_name_mode: "clear".into(),
            interface_name: String::new(),
            disable_keep_alive: false,
            keep_alive_idle: 15,
            keep_alive_interval: 30,
            tun_enable: false,
            system_proxy: true,
        }
    }
}

impl Network {
    pub fn validate(&self) -> Result<()> {
        if !STACKS.contains(&self.stack.as_str()) {
            bail!("未知的栈模式");
        }
        if !INTERFACE_NAME_MODES.iter().any(|(m, _)| *m == self.interface_name_mode) {
            bail!("未知的网卡名称模式");
        }
        if self.interface_name.chars().count() > 64 {
            bail!("网卡名称过长");
        }
        for (label, n) in [("TCP 保持活动空闲时间", self.keep_alive_idle), ("TCP保持活动间隔", self.keep_alive_interval)] {
            if n > MAX_UINT32 {
                bail!("{label}必须在 0 到 {MAX_UINT32} 之间");
            }
        }
        if self.bypass_domain.len() > 1000 || self.bypass_domain.iter().any(|d| d.len() > 253) {
            bail!("绕过域名过多或过长");
        }
        if self.pac_script.len() > 1024 * 1024 {
            bail!("PAC 脚本过长");
        }
        let auth = &self.authentication;
        if auth.username.contains(':') || auth.username.chars().count() > USERNAME_MAX || auth.password.chars().count() > PASSWORD_MAX {
            bail!("认证账号或密码无效");
        }
        Ok(())
    }

    /// One edit from the page: (key, value); lists are one item per line.
    pub fn edit(&self, key: &str, value: &str) -> Result<Self> {
        let mut next = self.clone();
        let number = |label: &str| -> Result<u64> {
            match value.trim().parse::<u64>() {
                Ok(n) if n <= MAX_UINT32 => Ok(n),
                Ok(_) => bail!("{label}必须在 0 到 {MAX_UINT32} 之间"),
                Err(_) => bail!("{label}必须是数字"),
            }
        };
        match key {
            "bypass-domain" => {
                next.bypass_domain = value.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            }
            "bypass-domain-reset" => next.bypass_domain = Self::default().bypass_domain,
            "pac-mode" => next.pac_mode = value == "true",
            // PacScriptItem: an empty script saves as the default one.
            "pac-script" => {
                next.pac_script = if value.trim().is_empty() { crate::system_proxy::DEFAULT_PAC_SCRIPT.into() } else { value.into() };
            }
            "pac-script-reset" => next.pac_script = crate::system_proxy::DEFAULT_PAC_SCRIPT.into(),
            "bypass-private-route" => next.bypass_private_route = value == "true",
            "stack" => next.stack = value.into(),
            "interface-name-mode" => {
                next.interface_name_mode = INTERFACE_NAME_MODES
                    .iter()
                    .find(|(m, l)| *m == value || *l == value)
                    .map(|(m, _)| m.to_string())
                    .unwrap_or_else(|| value.into());
            }
            "interface-name" => next.interface_name = value.trim().into(),
            "disable-keep-alive" => next.disable_keep_alive = value == "true",
            "keep-alive-idle" => next.keep_alive_idle = number("TCP 保持活动空闲时间")?,
            "keep-alive-interval" => next.keep_alive_interval = number("TCP保持活动间隔")?,
            // general.dart AuthenticationItem: turning it on with no account
            // generates one (8 letters) and a password (16).
            "authentication" => {
                next.authentication.enable = value == "true";
                if next.authentication.enable && next.authentication.username.is_empty() {
                    next.authentication.username = crate::credentials::random_text(8)?;
                    next.authentication.password = crate::credentials::random_text(16)?;
                }
            }
            // A colon would split user:pass in the wrong place.
            "auth-username" => {
                let value = value.trim().replace(':', "");
                if value.is_empty() {
                    bail!("账号不能为空");
                }
                if value.chars().count() > USERNAME_MAX {
                    bail!("账号最多{USERNAME_MAX}个字符");
                }
                next.authentication.username = value;
            }
            "auth-password" => {
                let value = value.trim();
                if value.is_empty() {
                    bail!("密码不能为空");
                }
                if value.chars().count() > PASSWORD_MAX {
                    bail!("密码最多{PASSWORD_MAX}个字符");
                }
                next.authentication.password = value.into();
            }
            _ => bail!("未知的网络设置"),
        }
        next.validate()?;
        Ok(next)
    }

    /// task.dart, before the app's TUN overrides: a profile's own
    /// dns-hijack may leave other resolvers unhijacked, so only a picked
    /// override key replaces any:53.
    pub fn before_overrides(yaml: &mut Value) {
        if !yaml["tun"].is_mapping() {
            yaml["tun"] = Mapping::new().into();
        }
        yaml["tun"]["dns-hijack"] = Value::Sequence(vec!["any:53".into()]);
    }

    /// task.dart, after the overrides: interface-name, keep-alive, the
    /// TUN's core keys and the private-route bypass.
    pub fn after_overrides(&self, yaml: &mut Value) {
        // inboundConfigOf: the app's credentials, and no profile exemption.
        yaml["authentication"] = Value::Sequence(self.authentication.credentials().into_iter().map(Value::from).collect());
        yaml["skip-auth-prefixes"] = Value::Sequence(Vec::new());
        match self.interface_name_mode.as_str() {
            "follow" => {}
            "custom" => yaml["interface-name"] = self.interface_name.clone().into(),
            _ => yaml["interface-name"] = "".into(),
        }
        yaml["keep-alive-interval"] = self.keep_alive_interval.into();
        yaml["keep-alive-idle"] = self.keep_alive_idle.into();
        yaml["disable-keep-alive"] = self.disable_keep_alive.into();
        if !yaml["tun"].is_mapping() {
            yaml["tun"] = Mapping::new().into();
        }
        let tun = &mut yaml["tun"];
        // realPatchConfig.tun.coreJson, over isolate_network's off.
        tun["enable"] = self.tun_enable.into();
        tun["device"] = DEVICE.into();
        tun["stack"] = self.stack.clone().into();
        tun["auto-route"] = true.into();
        // auto-route is always on, so without auto-detect-interface the core
        // sends its own outbound back into the TUN.
        tun["auto-detect-interface"] = true.into();
        if self.bypass_private_route {
            let mut routes: Vec<Value> = tun["route-exclude-address"].as_sequence().cloned().unwrap_or_default();
            routes.extend(PRIVATE_ROUTE_ADDRESS.iter().map(|r| Value::from(*r)));
            tun["route-exclude-address"] = Value::Sequence(routes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_edits_and_the_bypass_list_follow_upstream() {
        let n = Network::default();
        assert_eq!(n.stack, "mips");
        assert_eq!(n.bypass_domain.len(), if cfg!(windows) { 18 } else { 17 });
        assert_eq!(n.bypass_domain.last().map(String::as_str) == Some("<local>"), cfg!(windows));
        let n = n.edit("bypass-domain", "a.example\n\n fe80::1 \n").unwrap();
        assert_eq!(n.bypass_domain, ["a.example", "fe80::1"]);
        assert!(!n.pac_mode);
        let pac = n.edit("pac-mode", "true").unwrap().edit("pac-script", "function FindProxyForURL(){return 'DIRECT'}").unwrap();
        assert!(pac.pac_mode);
        assert_eq!(pac.edit("pac-script", "  \n").unwrap().pac_script, crate::system_proxy::DEFAULT_PAC_SCRIPT);
        assert_eq!(pac.edit("pac-script-reset", "").unwrap().pac_script, crate::system_proxy::DEFAULT_PAC_SCRIPT);
        assert_eq!(n.edit("bypass-domain-reset", "").unwrap().bypass_domain, Network::default().bypass_domain);
        assert_eq!(n.edit("interface-name-mode", "自定义").unwrap().interface_name_mode, "custom");
        assert!(n.edit("keep-alive-idle", "-1").is_err());
        assert!(n.edit("keep-alive-idle", "4294967296").is_err());
        assert!(n.edit("stack", "lwip").is_err());
        assert_eq!(n.edit("keep-alive-interval", " 60 ").unwrap().keep_alive_interval, 60);
    }

    #[test]
    fn the_system_proxy_switch_is_kept_and_on_by_default() {
        // NetworkProps.systemProxy defaults to true; settings saved before
        // the switch was kept read as on, as a fresh upstream install does.
        assert!(Network::default().system_proxy);
        let old: Network = serde_json::from_str(r#"{"bypass_private_route": false}"#).unwrap();
        assert!(old.system_proxy && !old.bypass_private_route);
        let off = Network { system_proxy: false, ..Network::default() };
        let back: Network = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!back.system_proxy);
    }

    #[test]
    fn runtime_keys_follow_the_task() {
        let mut y: Value = serde_yaml::from_str("interface-name: eth9\ntun: {dns-hijack: ['1.1.1.1:53'], route-exclude-address: ['100.64.0.0/10']}\n").unwrap();
        Network::before_overrides(&mut y);
        assert_eq!(y["tun"]["dns-hijack"][0], "any:53");
        let n = Network::default();
        n.after_overrides(&mut y);
        assert_eq!(y["interface-name"], "");
        assert_eq!(y["keep-alive-idle"], 15);
        assert_eq!(y["tun"]["stack"], "mips");
        assert_eq!(y["tun"]["auto-detect-interface"], true);
        assert_eq!(y["tun"]["enable"], false);
        // A reload keeps the switch the user turned on.
        let mut on: Value = serde_yaml::from_str("tun: {enable: false}\n").unwrap();
        Network { tun_enable: true, ..Default::default() }.after_overrides(&mut on);
        assert_eq!(on["tun"]["enable"], true);
        let routes = y["tun"]["route-exclude-address"].as_sequence().unwrap();
        assert_eq!(routes[0], "100.64.0.0/10");
        assert_eq!(routes.len(), 1 + PRIVATE_ROUTE_ADDRESS.len());
        let mut y: Value = serde_yaml::from_str("interface-name: eth9\n").unwrap();
        Network { interface_name_mode: "follow".into(), bypass_private_route: false, ..Default::default() }.after_overrides(&mut y);
        assert_eq!(y["interface-name"], "eth9");
        assert!(y["tun"].get("route-exclude-address").is_none());
    }

    #[test]
    fn authentication_generates_credentials_and_reaches_the_runtime() {
        let on = Network::default().edit("authentication", "true").unwrap();
        let auth = &on.authentication;
        assert!(auth.enable && auth.username.len() == 8 && auth.password.len() == 16);
        assert!(auth.username.chars().chain(auth.password.chars()).all(|c| c.is_ascii_alphanumeric()));
        // Turning it off and on keeps the account.
        let again = on.edit("authentication", "false").unwrap().edit("authentication", "true").unwrap();
        assert_eq!(again.authentication.username, auth.username);
        let named = on.edit("auth-username", " us:er ").unwrap().edit("auth-password", " p:w ").unwrap();
        assert_eq!(named.authentication.credentials(), ["user:p:w"]);
        assert!(on.edit("auth-username", " : ").is_err());
        assert!(on.edit("auth-password", "  ").is_err());
        let mut yaml: Value = serde_yaml::from_str("authentication: ['old:x']
skip-auth-prefixes: [127.0.0.1/8]").unwrap();
        named.after_overrides(&mut yaml);
        assert_eq!(yaml["authentication"], serde_yaml::from_str::<Value>("['user:p:w']").unwrap());
        assert_eq!(yaml["skip-auth-prefixes"], serde_yaml::from_str::<Value>("[]").unwrap());
        Network::default().after_overrides(&mut yaml);
        assert_eq!(yaml["authentication"], serde_yaml::from_str::<Value>("[]").unwrap());
    }

}
