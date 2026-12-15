//! FlClash v0.9.4 `plugins/rust_api/rust/src/proxy` (last changed in
//! ea458b5): the desktop system proxy, reused as source. See UPSTREAM.md.
//! The Linux and macOS writers are not carried; those platforms report
//! failure as upstream does on an unknown one.
#[cfg(windows)]
mod pac;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod wininet;

const PROXY_HOST: &str = "127.0.0.1";

const PAC_PATH: &str = "/flclash.pac";
const PAC_PORT_PLACEHOLDER: &str = "%mixed-port%";

/// What the system proxy points at: the mixed port itself, or a PAC script
/// served from this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target<'a> {
    Manual {
        port: u16,
        bypass_domain: &'a [String],
    },
    Pac {
        url: String,
    },
}

pub fn start(port: u32, bypass_domain: &[String], pac_script: Option<&str>) -> bool {
    let port = match u16::try_from(port) {
        Ok(port) if port != 0 => port,
        _ => return false,
    };
    let target = match pac_script {
        None => Target::Manual {
            port,
            bypass_domain,
        },
        Some(script) => {
            let script = script.replace(PAC_PORT_PLACEHOLDER, &port.to_string());
            match platform::serve_pac(script) {
                Some(url) => Target::Pac { url },
                None => return false,
            }
        }
    };
    platform::start(&target)
}

pub fn stop() -> bool {
    platform::stop()
}

/// The installer's and uninstaller's call, once the program has exited.
pub fn clear_stale() -> bool {
    platform::clear_stale()
}

#[cfg(windows)]
mod platform {
    pub use super::pac::serve as serve_pac;
    #[cfg(windows)]
    pub use super::windows::{clear_stale, start, stop};
}

#[cfg(not(windows))]
mod platform {
    pub fn serve_pac(_script: String) -> Option<String> {
        None
    }

    pub fn start(_target: &super::Target) -> bool {
        false
    }

    pub fn clear_stale() -> bool {
        false
    }

    pub fn stop() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_ports_outside_the_tcp_port_range() {
        assert!(!super::start(0, &[], None));
        assert!(!super::start(65536, &[], None));
        assert!(!super::start(0, &[], Some("")));
    }
}

// ---- FlClash RS adaptation (not upstream) ----

/// models/config.dart defaultPacScript.
pub const DEFAULT_PAC_SCRIPT: &str = r#"function FindProxyForURL(url, host) {
  if (isPlainHostName(host)) {
    return "DIRECT";
  }
  return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT";
}
"#;

/// proxyState / SystemProxyQueue: the port with the bypass domains (the
/// enabled MITM modules' skip-proxy edits applied, 5766b05), or in PAC
/// mode the script.
pub fn start_for(network: &crate::network::Network, modules: Option<&crate::mitm::network::ListEdit>, port: u16) -> bool {
    let bypass = modules.map_or_else(|| network.bypass_domain.clone(), |edit| edit.apply_to(&network.bypass_domain));
    start(u32::from(port), &bypass, network.pac_mode.then_some(network.pac_script.as_str()))
}
