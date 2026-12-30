use super::*;
use serde_yaml::Value;

#[test]
#[ignore = "owned event core; dependency preview reads fresh profiles without modifying configuration"]
fn dependency_delete_preview_is_fresh_read_only_and_keeps_validation() {
    let h = Harness::new();
    h.open("1");
    h.command("node-import", &["local-one"]);
    let imported = h.wait(|s| {
        !s.settings.config_resources.local_proxies.is_empty() || !s.error_message.is_empty()
    });
    assert!(imported.error_message.is_empty());
    h.open("2");
    let s = h.section("proxies");
    let row = &s.configuration_custom_rows[0];
    let paths = [
        "profiles/2.yaml",
        "profiles/3.yaml",
        "profiles.json",
        "settings.json",
        "runtime.yaml",
    ];
    let before: Vec<_> = paths
        .iter()
        .map(|p| std::fs::read(h.fixture.0.dir.join(p)).unwrap())
        .collect();
    let live = without_hits(h.api.get(&["rules"]).unwrap()["rules"].clone());
    h.command("custom-delete-preview", &[&row.key, &row.token, "ticket-1"]);
    let prompt = h.wait(|s| s.configuration_delete_revision > 0 || !s.error_message.is_empty());
    assert!(prompt.error_message.is_empty(), "{}", prompt.error_message);
    assert_eq!(
        &prompt.configuration_delete[..5],
        &["2", "proxies", &row.key, &row.token, "ticket-1"]
    );
    assert!(prompt.configuration_delete[5].contains("fixture-3"));
    assert!(!prompt.configuration_delete[5].contains("fixture-1"));
    assert!(!prompt.configuration_delete[5].contains("fixture-2"));
    assert_eq!(without_hits(h.api.get(&["rules"]).unwrap()["rules"].clone()), live);
    for (path, bytes) in paths.iter().zip(&before) {
        assert_eq!(std::fs::read(h.fixture.0.dir.join(path)).unwrap(), *bytes);
    }
    // A newly introduced local group shadows the shared node in this profile.
    std::fs::write(h.fixture.0.dir.join("profiles/3.yaml"), "proxies: []\nproxy-groups: [{name: local-one, type: select, proxies: [REJECT]}, {name: Parent, type: select, proxies: [local-one]}]\nrules: ['MATCH,local-one']\n").unwrap();
    h.command("custom-delete-preview", &[&row.key, &row.token, "ticket-2"]);
    let fresh = h.wait(|s| {
        s.configuration_delete_revision > prompt.configuration_delete_revision
            || !s.error_message.is_empty()
    });
    assert!(fresh.error_message.is_empty());
    assert!(!fresh.configuration_delete[5].contains("fixture-3"));
    assert!(fresh.configuration_delete[5].starts_with("确定删除"));
    h.fail(
        "custom-delete-preview",
        &[&row.key, "stale", "stale-ticket"],
    );
    h.fail("custom-delete-preview", &["9999", &row.token, "missing"]);
    let s = h.section("proxy-groups");
    let row = &s.configuration_custom_rows[0];
    h.command("custom-delete-preview", &[&row.key, &row.token, "group"]);
    let group = h.wait(|s| {
        s.configuration_delete_revision > fresh.configuration_delete_revision
            || !s.error_message.is_empty()
    });
    assert!(group.error_message.is_empty());
    assert!(group.configuration_delete[5].contains("DNS 或 NTP"));
    h.fail("custom-delete", &[&row.key, &row.token]);
    assert_eq!(
        std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(),
        before[0]
    );
    assert_eq!(without_hits(h.api.get(&["rules"]).unwrap()["rules"].clone()), live);
}

#[test]
#[ignore = "owned event core; several groups deleted together and a copied group"]
fn selected_groups_are_checked_and_deleted_together() {
    let h = Harness::new();
    h.open("2");
    std::fs::write(
        h.fixture.0.dir.join("profiles/2.yaml"),
        "proxies: []
proxy-groups: [{name: A, type: select, proxies: [B]}, {name: B, type: select, proxies: [DIRECT]}, {name: C, type: select, proxies: [DIRECT]}, {name: D, type: select, proxies: [DIRECT]}]
rules: ['MATCH,A']
",
    )
    .unwrap();
    let s = h.section("proxy-groups");
    let token = s.configuration_custom_rows[0].token.to_string();
    let ask = |keys: &str, ticket: &str, after: u64| {
        h.command("custom-delete-preview", &[keys, &token, ticket]);
        let s = h.wait(|s| s.configuration_delete_revision > after || !s.error_message.is_empty());
        assert!(s.error_message.is_empty(), "{}", s.error_message);
        assert_eq!(&s.configuration_delete[1..5], &["proxy-groups", keys, &token, ticket]);
        (s.configuration_delete[5].clone(), s.configuration_delete_revision)
    };
    // groupsInUse names only the groups still held by one that stays.
    let (message, r) = ask("0,1", "t1", s.configuration_delete_revision);
    assert!(message.starts_with("A 仍被当前配置"), "{message}");
    let (message, r) = ask("1,2", "t2", r);
    assert!(message.starts_with("B 仍被当前配置") && !message.contains("C"), "{message}");
    let (message, r) = ask("2,3", "t3", r);
    assert_eq!(message, "确定删除选中的策略组吗？");
    let (message, _) = ask("3", "t4", r);
    assert_eq!(message, "确定要删除当前策略组吗？");
    // B is still in A, so the core refuses and nothing changes.
    let before = std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap();
    h.fail("custom-delete", &["1,2", &token]);
    assert_eq!(std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(), before);
    let s = h.config("custom-delete", &["2,3", &token]);
    let names: Vec<_> = s.configuration_custom_rows.iter().map(|r| r.name.to_string()).collect();
    assert_eq!(names, ["A", "B"]);
    let token = s.configuration_custom_rows[0].token.to_string();
    let s = h.config("custom-duplicate", &["1", &token]);
    let names: Vec<_> = s.configuration_custom_rows.iter().map(|r| r.name.to_string()).collect();
    assert_eq!(names, ["A", "B", "B-01"]);
    let saved: Value =
        serde_yaml::from_slice(&std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap()).unwrap();
    let groups: Vec<String> = saved["proxy-groups"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(|g| g["name"].as_str().map(String::from))
        .collect();
    assert_eq!(groups, ["A", "B", "B-01"]);
}

#[test]
#[ignore = "owned event core; shared node/group rename, shadowing, selections and backup collisions"]
fn proxy_renames_keep_dns_picks_shadowed_groups_and_rollback_consistent() {
    let h = Harness::new();
    h.open("1");
    h.command("node-import", &["local-one"]);
    let imported = h.wait(|s| {
        !s.settings.config_resources.local_proxies.is_empty() || !s.error_message.is_empty()
    });
    assert!(
        imported.error_message.is_empty(),
        "{}",
        imported.error_message
    );
    std::fs::write(h.fixture.0.dir.join("profiles/2.yaml"), r#"
proxies: []
proxy-groups:
  - {name: Route, type: select, proxies: [DIRECT, local-one], default-selected: local-one, empty-fallback: local-one}
  - {name: Parent, type: select, proxies: [Route, DIRECT], default-selected: Route}
rules: ['MATCH,Route']
dns:
  enable: false
  nameserver: ['127.0.0.1:9#local-one']
  direct-nameserver: ['127.0.0.1:9#Route']
  nameserver-policy: {'+.fixture.invalid': '127.0.0.1:9#local-one'}
ntp: {enable: false, dialer-proxy: local-one}
"#).unwrap();
    std::fs::write(h.fixture.0.dir.join("profiles/3.yaml"), "proxies: []\nproxy-groups: [{name: local-one, type: select, proxies: [REJECT]}, {name: Shadow, type: select, proxies: [local-one]}]\nrules: ['MATCH,local-one']\ndns: {enable: false, nameserver: ['127.0.0.1:9#local-one']}\n").unwrap();
    h.fixture
        .0
        .update_proxy_state("2", |p| {
            p.selected_map = [
                ("Route".into(), "local-one".into()),
                ("Parent".into(), "Route".into()),
            ]
            .into();
            p.current_group_name = "Route".into();
            p.unfold_set.insert("Route".into());
        })
        .unwrap();
    h.fixture
        .0
        .update_proxy_state("3", |p| {
            p.selected_map.insert("Shadow".into(), "local-one".into());
        })
        .unwrap();
    let shadow = crate::profile_ops::raw(&h.fixture.0, "3").unwrap();
    h.open("2");
    h.tx.send(Command::Profile("2".into(), "apply".into()))
        .unwrap();
    let applied = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(
        applied.error_message.is_empty(),
        "{}",
        applied.error_message
    );
    assert_eq!(
        h.api.get(&["proxies"]).unwrap()["proxies"]["Route"]["now"],
        "local-one"
    );
    let s = h.section("proxies");
    let row = s
        .configuration_custom_rows
        .iter()
        .find(|r| r.name == "local-one")
        .unwrap();
    h.config(
        "custom-save",
        &[&row.key, "name: NewNode\ntype: direct\n", &row.token, ""],
    );
    let value: Value =
        serde_yaml::from_slice(&crate::profile_ops::raw(&h.fixture.0, "2").unwrap()).unwrap();
    assert_eq!(value["dns"]["nameserver"][0], "127.0.0.1:9#NewNode");
    assert_eq!(
        value["dns"]["nameserver-policy"]["+.fixture.invalid"],
        "127.0.0.1:9#NewNode"
    );
    assert_eq!(value["ntp"]["dialer-proxy"], "NewNode");
    assert_eq!(value["proxy-groups"][0]["default-selected"], "NewNode");
    assert_eq!(value["proxy-groups"][0]["empty-fallback"], "NewNode");
    assert_eq!(
        h.api.get(&["proxies"]).unwrap()["proxies"]["Route"]["now"],
        "NewNode"
    );
    let unchanged: Value = serde_yaml::from_slice(&shadow).unwrap();
    assert_eq!(
        serde_yaml::from_slice::<Value>(&crate::profile_ops::raw(&h.fixture.0, "3").unwrap())
            .unwrap(),
        unchanged
    );
    assert_eq!(
        h.fixture
            .0
            .profiles()
            .unwrap()
            .iter()
            .find(|p| p.id == "3")
            .unwrap()
            .selected_map["Shadow"],
        "local-one"
    );

    let s = h.section("proxies");
    let token = s.configuration_custom_rows[0].token.clone();
    h.config(
        "custom-save",
        &[
            "",
            "name: Other\ntype: direct\ndialer-proxy: Route\n",
            &token,
            "",
        ],
    );
    let s = h.section("proxy-groups");
    let row = s
        .configuration_custom_rows
        .iter()
        .find(|r| r.name == "Route")
        .unwrap();
    let mut code: Value = serde_yaml::from_str(&row.yaml).unwrap();
    code["name"] = "Main".into();
    let saved = h.config(
        "custom-save",
        &[
            &row.key,
            &serde_yaml::to_string(&code).unwrap(),
            &row.token,
            "",
        ],
    );
    let profiles = h.fixture.0.profiles().unwrap();
    let profile = profiles.iter().find(|p| p.id == "2").unwrap();
    assert_eq!(profile.proxy_dialers["Other"], "Main");
    let runtime = h.runtime();
    assert_eq!(
        runtime["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "Other")
            .unwrap()["dialer-proxy"],
        "Main"
    );
    assert_eq!(profile.current_group_name, "Main");
    assert!(profile.unfold_set.contains("Main"));
    assert_eq!(profile.selected_map["Main"], "NewNode");
    assert_eq!(profile.selected_map["Parent"], "Main");
    assert!(!profile.selected_map.contains_key("Route"));
    let live = h.api.get(&["proxies"]).unwrap();
    assert_eq!(live["proxies"]["Main"]["now"], "NewNode");
    assert_eq!(live["proxies"]["Parent"]["now"], "Main");
    assert_eq!(
        h.runtime()["dns"]["direct-nameserver"][0],
        "127.0.0.1:9#Main"
    );
    let raw = crate::profile_ops::raw(&h.fixture.0, "2").unwrap();
    let current = h.section("proxy-groups");
    let row = current
        .configuration_custom_rows
        .iter()
        .find(|r| r.name == "Main")
        .unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let before_profiles = std::fs::read(h.fixture.0.dir.join("profiles.json")).unwrap();
        let runtime = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(h.fixture.0.dir.join("profiles.json"))
            .unwrap();
        code["name"] = "Blocked".into();
        h.fail(
            "custom-save",
            &[
                &row.key,
                &serde_yaml::to_string(&code).unwrap(),
                &row.token,
                "",
            ],
        );
        assert_eq!(
            std::fs::read(h.fixture.0.dir.join("profiles.json")).unwrap(),
            before_profiles
        );
        assert_eq!(
            std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
            runtime
        );
        assert_eq!(crate::profile_ops::raw(&h.fixture.0, "2").unwrap(), raw);
        let live = h.api.get(&["proxies"]).unwrap();
        assert_eq!(live["proxies"]["Main"]["now"], "NewNode");
        assert_eq!(live["proxies"]["Parent"]["now"], "Main");
        assert!(live["proxies"].get("Blocked").is_none());
        drop(lock);
    }
    let archive = h.fixture.0.dir.join("proxy-reference-backup.zip");
    crate::tools::create_backup(&h.fixture.0, &saved.settings, &archive).unwrap();
    let destination = Fixture::new();
    let mut target = Settings::default();
    target
        .config_resources
        .local_proxies
        .push(std::sync::Arc::new(
            serde_yaml::from_str("name: NewNode\ntype: direct\nudp: false\n").unwrap(),
        ));
    destination.0.save_settings(&target).unwrap();
    crate::tools::restore_backup(&destination.0, &mut target, &archive).unwrap();
    let profiles = destination.0.profiles().unwrap();
    let p = profiles.iter().find(|p| p.name == "fixture-2").unwrap();
    assert_eq!(p.selected_map["Main"], "NewNode-01");
    assert_eq!(p.current_group_name, "Main");
    let restored: Value =
        serde_yaml::from_slice(&crate::profile_ops::raw(&destination.0, &p.id).unwrap()).unwrap();
    assert_eq!(restored["dns"]["nameserver"][0], "127.0.0.1:9#NewNode-01");
    assert_eq!(restored["proxy-groups"][0]["empty-fallback"], "NewNode-01");
}

#[test]
#[ignore = "owned event core; rule-provider rename, save rollback and backup restore"]
fn provider_references_survive_apply_rejected_edits_and_backup() {
    let h = Harness::new();
    // Shared sets (ClashProvidersView); the profile only references them.
    h.open("");
    h.config("rule-set-save", &["", "Old", "payload: ['+.fixture.invalid']
", ""]);
    h.config("rule-set-save", &["", "Existing", "payload: ['+.other.invalid']
", ""]);
    let sample = r#"
proxies: []
proxy-groups: [{name: Route, type: select, proxies: [DIRECT, REJECT]}]
rules:
  - 'OR,((RULE-SET,Old),(DOMAIN-SUFFIX,example.invalid)),Route'
  - 'MATCH,Route'
dns:
  enable: false
  # The Go core reads the filter whenever the mode is fake-ip, the default section's.
  enhanced-mode: redir-host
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
    h.tx.send(Command::Profile("2".into(), "apply".into()))
        .unwrap();
    let applied = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(
        applied.error_message.is_empty(),
        "{}",
        applied.error_message
    );
    h.open("");
    let old = applied.settings.config_resources.rule_providers.iter().find(|p| p.label == "Old").unwrap().clone();
    h.command("rule-set-delete-preview", &["ticket", &old.id]);
    let preview = h.wait(|s| s.rule_set_reply.first().map(String::as_str) == Some("ticket") || !s.error_message.is_empty());
    assert!(preview.error_message.is_empty(), "{}", preview.error_message);
    assert!(preview.rule_set_reply[3].contains("fixture-2"));
    let before = crate::profile_ops::raw(&h.fixture.0, "2").unwrap();
    let runtime = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
    // The active profile still needs it, so the core check refuses the delete.
    h.fail("rule-set-delete", &[&old.id]);
    assert_eq!(crate::profile_ops::raw(&h.fixture.0, "2").unwrap(), before);
    assert_eq!(
        std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
        runtime
    );
    let token = crate::rule_sets::token(&old);
    let saved = h.config("rule-set-options", &[&old.id, "Renamed", "", &token]);
    let raw = crate::profile_ops::raw(&h.fixture.0, "2").unwrap();
    let value: Value = serde_yaml::from_slice(&raw).unwrap();
    assert!(value.get("rule-providers").is_none());
    assert_eq!(h.runtime()["rule-providers"]["Renamed"]["format"], "mrs");
    assert!(h.runtime()["rule-providers"].get("Old").is_none());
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
    let rules = without_hits(h.api.get(&["rules"]).unwrap()["rules"].clone());
    assert!(rules.to_string().contains("Renamed"));
    h.fail("rule-set-options", &[&old.id, "Stale", "", &token]);
    let renamed = saved.settings.config_resources.rule_providers.iter().find(|p| p.label == "Renamed").unwrap().clone();
    let token = crate::rule_sets::token(&renamed);
    h.fail("rule-set-options", &[&renamed.id, "Existing", "", &token]);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let runtime = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(h.fixture.0.dir.join("profiles/2.yaml"))
            .unwrap();
        h.fail("rule-set-options", &[&renamed.id, "Blocked", "", &token]);
        assert_eq!(
            std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
            runtime
        );
        assert_eq!(without_hits(h.api.get(&["rules"]).unwrap()["rules"].clone()), rules);
        drop(lock);
    }
    assert_eq!(crate::profile_ops::raw(&h.fixture.0, "2").unwrap(), raw);
    // The refused renames left the shared set as it was.
    let after = h.wait(|s| s.error_message.is_empty());
    assert!(after.settings.config_resources.rule_providers.iter().any(|p| p.label == "Renamed"));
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
    // The shared sets travel with the backup and keep their content.
    let mut expected = value.clone();
    expected.as_mapping_mut().unwrap().shift_remove("rule-providers");
    assert_eq!(restored, expected);
    let labels: Vec<_> = target.config_resources.rule_providers.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["Renamed", "Existing"]);
    let renamed = &target.config_resources.rule_providers[0];
    assert!(std::fs::read_to_string(renamed.path(&destination.0.dir)).unwrap().contains("fixture.invalid"));
}
