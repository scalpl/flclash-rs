use super::*;
use serde_yaml::Value;

#[test]
#[ignore = "owned event core; rule-provider rename, save rollback and backup restore"]
fn provider_references_survive_apply_rejected_edits_and_backup() {
    let h = Harness::new();
    let sample = r#"
proxies: []
proxy-groups: [{name: Route, type: select, proxies: [DIRECT, REJECT]}]
rule-providers:
  Old: {type: inline, behavior: domain, payload: ['+.fixture.invalid']}
  Existing: {type: inline, behavior: domain, payload: ['+.other.invalid']}
rules:
  - 'OR,((RULE-SET,Old),(DOMAIN-SUFFIX,example.invalid)),Route'
  - 'MATCH,Route'
dns:
  enable: false
  proxy-server-nameserver: ['127.0.0.1:9']
  nameserver-policy: {'rule-set:Old': '127.0.0.1:9'}
  proxy-server-nameserver-policy: {'RULE-SET:Old': '127.0.0.1:9'}
  fake-ip-filter-mode: rule
  fake-ip-filter: ['RULE-SET,Old,fake-ip','AND,((RULE-SET,Old),(NETWORK,UDP)),real-ip']
sniffer:
  enable: false
  force-domain: ['rule-set:Old']
  skip-domain: ['rule-set:Old']
"#;
    std::fs::write(h.fixture.0.dir.join("profiles/2.yaml"), sample).unwrap();
    h.open("2");
    h.tx.send(Command::Profile("2".into(), "apply".into()))
        .unwrap();
    let applied = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(
        applied.error_message.is_empty(),
        "{}",
        applied.error_message
    );
    let s = h.section("rule-providers");
    let row = s
        .configuration_custom_rows
        .iter()
        .find(|r| r.name == "Old")
        .unwrap();
    let saved = h.config("custom-save", &[&row.key, &row.yaml, &row.token, "Renamed"]);
    let raw = crate::profile_ops::raw(&h.fixture.0, "2").unwrap();
    let value: Value = serde_yaml::from_slice(&raw).unwrap();
    assert!(value["rule-providers"].get("Old").is_none());
    assert_eq!(value["rule-providers"]["Renamed"]["type"], "inline");
    assert_eq!(
        value["rules"][0],
        "OR,((RULE-SET,Renamed),(DOMAIN-SUFFIX,example.invalid)),Route"
    );
    for key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
        assert!(value["dns"][key]
            .as_mapping()
            .unwrap()
            .keys()
            .all(|v| v.as_str().unwrap().ends_with("Renamed")));
    }
    assert_eq!(
        value["dns"]["fake-ip-filter"][0],
        "RULE-SET,Renamed,fake-ip"
    );
    assert_eq!(
        value["dns"]["fake-ip-filter"][1],
        "AND,((RULE-SET,Renamed),(NETWORK,UDP)),real-ip"
    );
    for key in ["force-domain", "skip-domain"] {
        assert_eq!(value["sniffer"][key][0], "rule-set:Renamed");
    }
    assert_eq!(h.runtime()["rules"], value["rules"]);
    let rules = h.api.get(&["rules"]).unwrap();
    assert!(rules.to_string().contains("Renamed"));
    h.fail("custom-save", &[&row.key, &row.yaml, &row.token, "Stale"]);
    let current = h.section("rule-providers");
    let row = current
        .configuration_custom_rows
        .iter()
        .find(|r| r.name == "Renamed")
        .unwrap();
    h.fail(
        "custom-save",
        &[&row.key, &row.yaml, &row.token, "Existing"],
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let runtime = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(h.fixture.0.dir.join("profiles/2.yaml"))
            .unwrap();
        h.fail("custom-save", &[&row.key, &row.yaml, &row.token, "Blocked"]);
        assert_eq!(
            std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
            runtime
        );
        assert_eq!(h.api.get(&["rules"]).unwrap(), rules);
        drop(lock);
    }
    assert_eq!(crate::profile_ops::raw(&h.fixture.0, "2").unwrap(), raw);
    let archive = h.fixture.0.dir.join("reference-backup.zip");
    crate::tools::create_backup(&h.fixture.0, &saved.settings, &archive).unwrap();
    let destination = Fixture::new();
    let mut target = Settings {
        secret: "target-fixture".into(),
        ..Default::default()
    };
    destination.0.save_settings(&target).unwrap();
    assert_eq!(
        crate::tools::restore_backup(&destination.0, &mut target, &archive).unwrap(),
        3
    );
    assert_eq!(target.secret, "target-fixture");
    let profiles = destination.0.profiles().unwrap();
    let restored = profiles.iter().find(|p| p.name == "fixture-2").unwrap();
    let restored: Value =
        serde_yaml::from_slice(&crate::profile_ops::raw(&destination.0, &restored.id).unwrap())
            .unwrap();
    assert_eq!(restored, value);
}
