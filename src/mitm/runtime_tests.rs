use super::*;
use crate::{
    mitm::modules::Module,
    profile_ops::tests::Fixture,
    store::{Profile, Settings},
};
use std::collections::BTreeMap;

fn module(repo: &mut Repository, id: i64, text: &str) {
    repo.create(
        Module {
            id,
            ..Default::default()
        },
        text,
        BTreeMap::new(),
        false,
        false,
    )
    .unwrap();
}
fn settings() -> Settings {
    let mut s = Settings::default();
    s.mitm.enable = true;
    s
}
fn build(f: &Fixture, s: &Settings, profile: &Profile) -> Value {
    serde_yaml::from_slice(
        &f.0.runtime_with_profile(s, b"proxies: []\nrules: ['MATCH,DIRECT']", profile)
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn modules_lead_final_rules_and_rebuild_without_duplicates_for_standard_and_custom() {
    let f = Fixture::new();
    let mut repo = Repository::new(&f.0.dir).unwrap();
    module(
        &mut repo,
        1,
        "#!arguments=Host:ads.example.com\n[Rule]\nDOMAIN-SUFFIX,{{{Host}}},REJECT",
    );
    module(&mut repo, 2, "[Rule]\nDOMAIN,second.example,DIRECT");
    module(&mut repo, 3, "[Rule]\nDOMAIN,disabled.example,REJECT");
    repo.set_enabled(3, false, false).unwrap();
    module(&mut repo, 4, "[Rule]\nDOMAIN,missing.example,REJECT");
    std::fs::remove_file(f.0.dir.join("mitm/modules/4.txt")).unwrap();
    repo.reorder(&[2, 1, 3, 4]).unwrap();
    repo.set_arguments(
        1,
        BTreeMap::from([("Host".into(), "changed.example".into())]),
    )
    .unwrap();
    crate::tools::save_overrides(
        &f.0,
        "rules: ['DOMAIN,override.example,DIRECT', 'MATCH,REJECT']",
    )
    .unwrap();
    for custom in [false, true] {
        let p = Profile {
            custom,
            ..Default::default()
        };
        let first = build(&f, &settings(), &p);
        assert_eq!(
            first["rules"]
                .as_sequence()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "DOMAIN,second.example,DIRECT",
                "DOMAIN-SUFFIX,changed.example,REJECT",
                "DOMAIN,override.example,DIRECT",
                "MATCH,REJECT"
            ]
        );
        assert_eq!(build(&f, &settings(), &p)["rules"], first["rules"]);
        let mut off = settings();
        off.mitm.enable = false;
        assert_eq!(build(&f, &off, &p)["rules"].as_sequence().unwrap().len(), 2);
    }
    assert_eq!(
        std::fs::read(f.0.dir.join("overrides.yaml")).unwrap(),
        b"rules: ['DOMAIN,override.example,DIRECT', 'MATCH,REJECT']"
    );
}

#[test]
fn module_rules_follow_script_transformation_and_precede_extension_rules() {
    use crate::configuration::{Rule, Script};
    let f = Fixture::new();
    module(
        &mut Repository::new(&f.0.dir).unwrap(),
        1,
        "[Rule]\nDOMAIN,module.example,REJECT",
    );
    let mut s = settings();
    s.config_resources.scripts.push(Script {
        id: "script".into(),
        content: std::sync::Arc::new(
            "function main(c){c.rules=['DOMAIN,script.example,DIRECT','MATCH,REJECT'];return c}"
                .into(),
        ),
        ..Default::default()
    });
    let mut p = Profile::default();
    p.extension.script_id = "script".into();
    let y = build(&f, &s, &p);
    assert_eq!(y["rules"][0], "DOMAIN,module.example,REJECT");
    assert_eq!(y["rules"][1], "DOMAIN,script.example,DIRECT");
    // The added rules follow the module rules, ahead of the script's.
    p.extension
        .rules
        .push(Rule::parse("DOMAIN,extension.example,DIRECT").unwrap());
    let y = build(&f, &s, &p);
    assert_eq!(y["rules"][1], "DOMAIN,extension.example,DIRECT");
    assert_eq!(y["rules"][2], "DOMAIN,script.example,DIRECT");
}

#[test]
fn off_does_not_load_a_broken_index_and_invalid_rule_container_is_not_replaced() {
    let f = Fixture::new();
    Repository::new(&f.0.dir).unwrap();
    std::fs::write(f.0.dir.join("mitm/modules.json"), b"broken").unwrap();
    assert!(rules(&f.0.dir, false).unwrap().is_empty());
    assert!(rules(&f.0.dir, true).is_err());
    let mut y: Value = serde_yaml::from_str("rules: invalid").unwrap();
    let old = y.clone();
    assert!(prepend(&mut y, &["MATCH,DIRECT".into()]).is_err());
    assert_eq!(y, old);
    prepend(&mut y, &[]).unwrap();
}

#[test]
fn module_hosts_and_dns_go_over_the_profile_and_the_overrides() {
    let f = Fixture::new();
    let mut repo = Repository::new(&f.0.dir).unwrap();
    module(&mut repo, 1, "[General]\ndns-server = %INSERT% 1.1.1.1\nskip-proxy = %APPEND% *.corp\n[Host]\nads.example = 0.0.0.0\n[MITM]\nhostname = api.example\nskip-server-cert-verify = true\nclient-source-address = 192.168.1.0/24");
    // It asks first: nothing reaches the runtime until it is agreed to.
    assert!(network(&f.0.dir, true).unwrap().0.is_empty());
    assert_eq!(repo.set_enabled(1, true, false).unwrap(), crate::mitm::modules::EnableResult::RequiresConsent);
    repo.set_enabled(1, true, true).unwrap();
    crate::tools::save_overrides(&f.0, "dns: {nameserver: [223.5.5.5]}\nhosts: {ads.example: 127.0.0.1}").unwrap();
    let y = build(&f, &settings(), &Profile::default());
    assert_eq!(y["hosts"]["ads.example"], "0.0.0.0");
    let servers: Vec<&str> = y["dns"]["nameserver"].as_sequence().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(servers, ["1.1.1.1", "223.5.5.5"]);
    let (network, settings_for_proxy) = network(&f.0.dir, true).unwrap();
    assert_eq!(network.bypass_domain.unwrap().after, ["*.corp"]);
    assert_eq!(settings_for_proxy.skip_verify, ["api.example"]);
    assert_eq!(settings_for_proxy.client_source, ["192.168.1.0/24"]);
    // MITM off: nothing from the modules.
    let mut off = settings();
    off.mitm.enable = false;
    assert_eq!(build(&f, &off, &Profile::default())["hosts"]["ads.example"], "127.0.0.1");
}

#[test]
fn module_exits_follow_the_profile_and_rule_sets_join_the_providers() {
    let f = Fixture::new();
    let mut repo = Repository::new(&f.0.dir).unwrap();
    module(&mut repo, 1, "#!name=Streams\n[Rule]\nDOMAIN,video.example,Streaming\nRULE-SET,LAN,DIRECT\nIP-CIDR,10.1.0.0/16,AI,no-resolve");
    let mut profile = Profile::default();
    profile.extension.exit_targets.insert("AI".into(), "DIRECT".into());
    let y = build(&f, &settings(), &profile);
    let rules: Vec<&str> = y["rules"].as_sequence().unwrap().iter().filter_map(Value::as_str).collect();
    // No group named Streaming: the profile's last MATCH target.
    assert_eq!(rules[0], "DOMAIN,video.example,DIRECT");
    assert!(rules[1].starts_with("RULE-SET,mitm-") && rules[1].ends_with(",DIRECT"));
    assert_eq!(rules[2], "IP-CIDR,10.1.0.0/16,DIRECT,no-resolve");
    let name = rules[1].split(',').nth(1).unwrap();
    assert_eq!(y["rule-providers"][name]["type"], "inline");
    let routing = routing(&f.0.dir, true).unwrap();
    assert_eq!(routing.exits, [("Streaming".to_string(), vec!["Streams".to_string()]), ("AI".to_string(), vec!["Streams".to_string()])]);
}
