//! The runtime's `dns` section, ported from FlClash v0.9.7
//! `lib/common/recipe.dart` (defaultDnsSection, _dnsAndNtpEntries,
//! _sentDnsKeys): a profile whose own DNS is not on resolves with a built-in
//! section, and the picked overrides go over whichever of the two it runs.
use serde_yaml::{Mapping, Value};

/// defaultDnsSection, as ClashMetaForAndroid gives one (`patchDns`).
const DEFAULT: &str = "
enable: true
enhanced-mode: fake-ip
fake-ip-range: 28.0.0.0/8
fake-ip-filter:
  - '+.stun.*.*'
  - '+.stun.*.*.*'
  - '+.stun.*.*.*.*'
  - '+.stun.*.*.*.*.*'
  - lens.l.google.com
  - '*.n.n.srv.nintendo.net'
  - '+.stun.playstation.net'
  - 'xbox.*.*.microsoft.com'
  - '*.*.xboxlive.com'
  - '*.msftncsi.com'
  - '*.msftconnecttest.com'
  - '*.mcdn.bilivideo.cn'
  - WORKGROUP
nameserver: [223.5.5.5, 119.29.29.29, 8.8.4.4, 1.0.0.1, 'system://']
";

pub fn default_section() -> Value {
    serde_yaml::from_str(DEFAULT).expect("the default DNS section")
}

/// `overrides`: the app's picked keys, or a custom profile's own.
pub fn apply(yaml: &mut Value, overrides: Option<&Value>, append_system: bool) {
    let mut picked = overrides.and_then(Value::as_mapping).cloned().unwrap_or_default();
    // _sentDnsKeys: the core refuses DNS that is on with no nameserver, so an
    // emptied list counts as not picked.
    if picked.get("nameserver").is_some_and(|v| v.is_null() || v.as_sequence().is_some_and(Vec::is_empty)) {
        picked.shift_remove("nameserver");
    }
    let replaces = picked.contains_key("nameserver");
    if append_system && !replaces {
        crate::hosts_ui::append_system_dns(yaml);
    }
    if yaml["dns"]["enable"].as_bool() != Some(true) {
        yaml["dns"] = default_section();
    }
    for (key, value) in picked {
        // DnsOverrideKey.fallbackFilterSection is the one section picked key
        // by key; any other map or list replaces the profile's whole.
        if key.as_str() == Some("fallback-filter") && value.is_mapping() {
            let mut patch = Mapping::new();
            patch.insert(key, value);
            crate::tools::merge(&mut yaml["dns"], patch.into());
        } else {
            yaml["dns"][key] = value;
        }
    }
    if append_system && replaces {
        crate::hosts_ui::append_system_dns(yaml);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dns(profile: &str, overrides: &str, append: bool) -> Value {
        let mut yaml: Value = serde_yaml::from_str(profile).unwrap();
        let overrides: Value = serde_yaml::from_str(overrides).unwrap();
        apply(&mut yaml, Some(&overrides), append);
        yaml["dns"].clone()
    }
    fn y(text: &str) -> Value {
        serde_yaml::from_str(text).unwrap()
    }

    /// recipe_test.dart: a profile without its DNS on resolves with the default.
    #[test]
    fn a_profile_without_dns_on_resolves_with_the_default() {
        for profile in ["{}", "dns: null", "dns: {nameserver: [9.9.9.9]}", "dns: {enable: false, listen: ':53', nameserver: [9.9.9.9]}"] {
            // The default has one system resolver with either setting.
            for append in [false, true] {
                assert_eq!(dns(profile, "{}", append), default_section(), "{profile}");
            }
        }
        let on = "dns: {enable: true, direct-nameserver: [223.5.5.5], nameserver: [9.9.9.9]}";
        assert_eq!(dns(on, "{}", false), y(on)["dns"]);
        // Overrides go over the default, and may turn it off.
        let picked = dns("{}", "{nameserver: [1.1.1.1], ipv6: true, fallback-filter: {geoip: true}}", false);
        assert_eq!(picked["nameserver"], y("[1.1.1.1]"));
        assert_eq!(picked["fake-ip-range"], "28.0.0.0/8");
        assert_eq!((&picked["ipv6"], &picked["fallback-filter"]), (&true.into(), &y("{geoip: true}")));
        assert_eq!(dns("{}", "{enable: false}", false)["enable"], false);
    }

    /// task_dns_override_test.dart.
    #[test]
    fn picked_keys_replace_and_an_emptied_nameserver_is_not_sent() {
        let on = "dns: {enable: true, nameserver: [9.9.9.9], nameserver-policy: {a.com: 9.9.9.9, b.com: 8.8.8.8}, fallback-filter: {geoip: false, domain: [keep.me]}}";
        let picked = dns(on, "{nameserver-policy: {a.com: 1.1.1.1}, fallback-filter: {geoip: true}}", false);
        assert_eq!(picked["nameserver-policy"], y("{a.com: 1.1.1.1}"));
        assert_eq!(picked["fallback-filter"], y("{geoip: true, domain: [keep.me]}"));
        let emptied = dns(on, "{nameserver: [], ipv6: true}", false);
        assert_eq!((&emptied["nameserver"], &emptied["ipv6"]), (&y("[9.9.9.9]"), &true.into()));
        assert_eq!(dns(on, "{nameserver: []}", true)["nameserver"], y("[9.9.9.9, 'system://']"));
        for enabled in [false, true] {
            let profile = format!("dns: {{enable: {enabled}, nameserver: [9.9.9.9]}}");
            assert_eq!(dns(&profile, "{nameserver: [1.1.1.1]}", true)["nameserver"], y("[1.1.1.1, 'system://']"));
        }
    }
}
