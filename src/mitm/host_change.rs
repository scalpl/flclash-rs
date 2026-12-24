//! tracker_mitm_host.dart: adds the host of a connection to the hostnames or
//! excludes it, so that the list can be filled from what the apps really
//! connect to.
use crate::i18n::tf;
use serde_json::Value;

/// MitmHostChange.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub title: &'static str,
    pub tip: String,
    pub hostname: Vec<String>,
}

/// mitmHostChangeOf: whether decrypting the host of a connection can be turned
/// on or off from here. `hostname` is none while decryption is off.
pub fn of(metadata: &Value, hostname: Option<&[String]>) -> Option<Change> {
    let hostname = hostname?;
    let host = metadata["host"].as_str().filter(|h| !h.is_empty())?;
    if !metadata["network"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("tcp")) {
        return None;
    }
    let excluded = format!("-{host}");
    let listed = |line: &str| hostname.iter().any(|l| l == line);
    let marked = |key: &str| metadata[key].as_bool() == Some(true);
    // Ahead of the list, since the first match decides.
    let led_by = |line: &str| {
        std::iter::once(line.to_owned()).chain(hostname.iter().filter(|l| **l != host && **l != excluded).cloned()).collect()
    };
    Some(if !listed(&excluded) && (marked("mitm") || marked("mitmRefused") || listed(host)) {
        Change {
            title: "排除解密",
            tip: tf("要把 -{} 加到主机名列表顶部吗？之后不再解密该主机。", &[&host]),
            hostname: led_by(&excluded),
        }
    } else {
        Change {
            title: "解密此主机",
            tip: tf("要把 {} 加入主机名列表吗？之后 FlClash 能读取发往它的内容，包括 Cookie 和密码。", &[&host]),
            hostname: led_by(host),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn a_host_is_put_first_and_replaces_its_own_lines() {
        let list = lines(&["*.b.test", "-a.test", "a.test"]);
        let plain = json!({"host": "a.test", "network": "tcp"});
        let change = of(&plain, Some(&list)).unwrap();
        assert_eq!((change.title, change.hostname), ("解密此主机", lines(&["a.test", "*.b.test"])));
        for marked in [json!({"host": "a.test", "network": "TCP", "mitm": true}), json!({"host": "a.test", "network": "tcp", "mitmRefused": true})] {
            let change = of(&marked, Some(&lines(&["*.test"]))).unwrap();
            assert_eq!((change.title, change.hostname), ("排除解密", lines(&["-a.test", "*.test"])));
        }
        assert_eq!(of(&plain, Some(&lines(&["a.test"]))).unwrap().title, "排除解密");
    }

    #[test]
    fn only_tcp_with_a_host_while_decrypting_offers_it() {
        assert_eq!(of(&json!({"host": "a.test", "network": "tcp"}), None), None);
        assert_eq!(of(&json!({"host": "a.test", "network": "udp"}), Some(&[])), None);
        assert_eq!(of(&json!({"host": "", "network": "tcp"}), Some(&[])), None);
    }
}
