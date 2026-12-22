//! What a profile's source may set, as Concord `75f4014`
//! `crates/config/src/compose/restrict.rs` decides it for FlClash v0.9.7
//! (`recipe.dart` sourceRecipeOf, before it `task.dart`
//! sanitizeSubscriptionConfig): a subscription keeps its inbounds only when
//! trusted and never its system effects. It runs after the override script
//! and before the app's own settings (`16ffb0a`), so proxy ports, DNS
//! listen, TUN and the controller stay with the host.

use serde_yaml::{Mapping, Value};

#[derive(Clone, Copy)]
enum Scope {
    Inbound,
    System,
    Certificate,
}

#[derive(Clone, Copy)]
enum Action {
    List,
    Server,
    Tailnet,
    Address,
    Flag,
    Remove,
}

use Action::*;
use Scope::*;

type Path = &'static [&'static str];

/// restrict.rs RULES without the host keys, which a source may always set.
const RULES: &[(Scope, Path, Action)] = &[
    (Inbound, &["listeners"], List),
    (Inbound, &["tunnels"], List),
    (Inbound, &["ss-config"], Address),
    (Inbound, &["vmess-config"], Address),
    (Inbound, &["tuic-server", "enable"], Server),
    (Inbound, &["mesh", "tailscale", "inbound"], Tailnet),
    (System, &["iptables", "enable"], Server),
    (System, &["ntp", "write-to-system"], Flag),
    (Certificate, &["tls", "custom-certificates"], Remove),
    (Certificate, &["tls", "custom-certifactes"], Remove),
];

/// recipe.dart Recipe.source: what the source may keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub inbounds: bool,
    pub system: bool,
}

impl Source {
    /// sourceRecipeOf: a subscription keeps its inbounds when trusted and
    /// never its system effects; a file or custom profile keeps both.
    pub fn of(profile: &crate::store::Profile) -> Self {
        let subscription = profile.remote() && !profile.custom;
        Self { inbounds: !subscription || profile.trust_inbounds, system: !subscription }
    }
}

/// The inbounds removed, by top-level key, for ComposeReport.inbounds.
pub type Losses = Vec<(&'static str, usize)>;

pub fn restrict(root: &mut Value, source: Source) -> Losses {
    let mut losses = Losses::new();
    let Some(root) = root.as_mapping_mut() else {
        return losses;
    };
    for &(scope, at, action) in RULES {
        let allowed = match scope {
            Inbound => source.inbounds,
            System | Certificate => source.system,
        };
        if allowed {
            continue;
        }
        let path = match (action, at) {
            (Server, [parent @ .., "enable"]) => parent,
            _ => at,
        };
        let Some((key, parents)) = path.split_last() else {
            continue;
        };
        let Some(map) = parents.iter().try_fold(&mut *root, |m, k| m.get_mut(*k)?.as_mapping_mut()) else {
            continue;
        };
        let Some(value) = map.get_mut(*key) else {
            continue;
        };
        let count = match action {
            List => std::mem::replace(value, Value::Sequence(Vec::new())).as_sequence().map_or(0, Vec::len),
            Address => {
                let old = std::mem::replace(value, Value::String(String::new()));
                usize::from(old.as_str().is_some_and(|s| !s.is_empty()))
            }
            Server => {
                let mut off = Mapping::new();
                off.insert("enable".into(), false.into());
                let old = std::mem::replace(value, Value::Mapping(off));
                usize::from(old.get("enable") == Some(&Value::Bool(true)))
            }
            Flag => usize::from(std::mem::replace(value, Value::Bool(false)) == Value::Bool(true)),
            // The host replaces the whole mesh (_meshEntries), so a tailnet
            // inbound never counts as lost.
            Tailnet => {
                map.shift_remove(*key);
                0
            }
            Remove => {
                map.shift_remove(*key);
                0
            }
        };
        if matches!(scope, Inbound) && count != 0 {
            losses.push((at[0], count));
        }
    }
    if !source.system && root.get("tls").and_then(Value::as_mapping).is_some_and(Mapping::is_empty) {
        root.shift_remove("tls");
    }
    losses
}

/// patch.rs apply_patch: a key the app's own settings then set is no longer
/// lost.
pub fn ignored(losses: &Losses, overrides: &Value) -> usize {
    losses
        .iter()
        .filter(|(key, _)| overrides.get(*key).is_none())
        .map(|(_, n)| n)
        .sum()
}

thread_local! {
    static LAST: std::cell::Cell<(u64, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// What the last profile built on this thread ignored: a counter that moves
/// with each build, and the inbounds it removed.
pub fn record(count: usize) {
    LAST.with(|last| last.set((last.get().0.wrapping_add(1), count)));
}

pub fn last() -> (u64, usize) {
    LAST.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> Value {
        serde_yaml::from_str(text).unwrap()
    }

    const UNTRUSTED: Source = Source { inbounds: false, system: false };

    // tests.rs source_permissions_leave_proxy_ports_and_dns_to_the_host
    #[test]
    fn proxy_ports_and_dns_stay_with_the_host() {
        let text = "port: 1\nsocks-port: 2\nmixed-port: 3\nredir-port: 4\ntproxy-port: 5\n\
                    dns: {listen: '127.0.0.1:1053'}\ntun: {enable: true}\nexternal-controller: ':9090'\n";
        let mut doc = yaml(text);
        assert!(restrict(&mut doc, UNTRUSTED).is_empty());
        assert_eq!(doc, yaml(text));
    }

    // tests.rs subscription_and_safe_mode_match_the_host_for_each_service
    #[test]
    fn each_service_is_turned_off_and_counted() {
        for (key, value, off, count) in [
            ("listeners", "[{name: a}, {name: b}]", "[]", 2),
            ("tunnels", "[a, b]", "[]", 2),
            ("ss-config", "ss://a", "''", 1),
            ("vmess-config", "vmess://a", "''", 1),
            ("vmess-config", "''", "''", 0),
            ("tuic-server", "{enable: true, token: x}", "{enable: false}", 1),
            ("tuic-server", "{enable: false}", "{enable: false}", 0),
            ("iptables", "{enable: true}", "{enable: false}", 0),
            ("ntp", "{write-to-system: true}", "{write-to-system: false}", 0),
        ] {
            for trusted in [false, true] {
                let mut doc = yaml(&format!("{key}: {value}"));
                let losses = restrict(&mut doc, Source { inbounds: trusted, system: trusted });
                let want = if trusted { yaml(value) } else { yaml(off) };
                assert_eq!(doc[key], want, "{key}");
                assert_eq!(ignored(&losses, &Value::Null), if trusted { 0 } else { count }, "{key}");
            }
        }
    }

    // tests.rs system_and_inbound_permissions_are_independent
    #[test]
    fn system_and_inbound_permissions_are_independent() {
        let text = "listeners: [x]\ntls: {custom-certificates: [c], custom-certifactes: [d]}\n\
                    iptables: {enable: true}\nntp: {write-to-system: true}\n";
        for system in [false, true] {
            let mut doc = yaml(text);
            restrict(&mut doc, Source { system, inbounds: !system });
            assert_eq!(doc["listeners"], if system { yaml("[]") } else { yaml("[x]") });
            assert_eq!(doc.get("tls").is_some(), system);
            assert_eq!(doc["iptables"]["enable"], Value::Bool(system));
            assert_eq!(doc["ntp"]["write-to-system"], Value::Bool(system));
        }
    }

    #[test]
    fn a_tailnet_inbound_is_dropped_without_counting() {
        let mut doc = yaml("mesh: {tailscale: {enable: true, inbound: {tcp: [22]}}}");
        let losses = restrict(&mut doc, UNTRUSTED);
        assert_eq!(doc, yaml("mesh: {tailscale: {enable: true}}"));
        assert_eq!(ignored(&losses, &Value::Null), 0);
    }

    // tests.rs only_settings_taken_over_by_the_patch_leave_the_count
    #[test]
    fn settings_the_app_takes_over_leave_the_count() {
        let mut doc = yaml("listeners: [x, y]\ntuic-server: {enable: true}\nss-config: ss://a\n");
        let losses = restrict(&mut doc, UNTRUSTED);
        assert_eq!(ignored(&losses, &Value::Null), 4);
        assert_eq!(ignored(&losses, &yaml("listeners: []")), 2);
        assert_eq!(ignored(&losses, &yaml("{listeners: [], ss-config: ''}")), 1);
    }

    #[test]
    fn only_an_untrusted_subscription_is_restricted() {
        let profile = |source: &str, custom, trust| crate::store::Profile {
            source: source.into(),
            custom,
            trust_inbounds: trust,
            ..Default::default()
        };
        assert_eq!(Source::of(&profile("https://example.com/sub", false, false)), UNTRUSTED);
        assert_eq!(
            Source::of(&profile("https://example.com/sub", false, true)),
            Source { inbounds: true, system: false }
        );
        let all = Source { inbounds: true, system: true };
        assert_eq!(Source::of(&profile("C:/a.yaml", false, false)), all);
        assert_eq!(Source::of(&profile("https://example.com/sub", true, false)), all);
    }
}
