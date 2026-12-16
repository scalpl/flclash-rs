//! custom.dart _import / profiles.dart importCustomProfile against the owned
//! core: replace confirmation, cancellation, the applied profile, providers
//! saved as profiles, shared proxies, cleared dialers, the skipped notice
//! and rollback when the core refuses the result. No remote URL is used.
use super::*;
use serde_yaml::Value;

const SOURCE: &str = "proxy-providers:\n  local: {type: file, path: ./local.yaml}\n  inline:\n    type: inline\n    payload:\n      - {name: Inline A, type: direct}\n    health-check: {enable: true, url: 'https://cp.example.invalid', interval: 300}\nrule-providers:\n  ads: {type: inline, behavior: domain, payload: [+.ads.invalid]}\n  remote-set: {type: http, behavior: domain, url: 'https://example.invalid/set.yaml', path: ./ruleset/remote.yaml, interval: 86400}\nproxies:\n  - {name: SG, type: direct, dialer-proxy: Relay}\nproxy-groups:\n  - {name: Relay, type: select, proxies: [DIRECT]}\n  - {name: Proxy, type: select, proxies: [SG, Relay], use: [local, inline]}\nrules:\n  - RULE-SET,ads,REJECT\n  - SUB-RULE,(NETWORK,tcp),streaming\n  - MATCH,Proxy\nsub-rules:\n  streaming: ['MATCH,DIRECT']\ndns: {enable: false, ipv6: false, unknown-key: 1}\n";

fn yaml(h: &Harness, path: &str) -> Value {
    serde_yaml::from_slice(&std::fs::read(h.fixture.0.dir.join(path)).unwrap()).unwrap()
}

#[test]
#[ignore = "owned event core; custom profile import apply, confirm, notice and rollback"]
fn custom_import_replaces_after_confirm_and_rolls_back_refused_results() {
    let h = Harness::new();
    let source = h.fixture.0.dir.join("import-source.yaml");
    std::fs::write(&source, SOURCE).unwrap();
    let source = source.to_string_lossy().into_owned();
    h.open("2");
    let token = h.section("proxy-groups").configuration_custom_token;
    let before_file = std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap();
    let before_profiles = h.fixture.0.profiles().unwrap().len();

    // Profile 2 already has a group and a rule: ask before replacing.
    h.command("custom-import-file", &[&source, &token]);
    let prompt = h.wait(|s| s.custom_import_revision > 0 || !s.error_message.is_empty());
    assert!(prompt.error_message.is_empty(), "{}", prompt.error_message);
    assert_eq!(prompt.custom_import_prompt[0], "confirm");
    assert_eq!(prompt.custom_import_prompt[1], "导入会替换此配置现有的策略组、规则和设置");
    let nonce = prompt.custom_import_prompt[2].clone();
    assert_eq!(std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(), before_file);
    h.command("custom-import-cancel", &[&nonce]);
    let cancelled = h.ran();
    assert!(cancelled.error_message.is_empty());
    assert_eq!(std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(), before_file);
    assert_eq!(h.fixture.0.profiles().unwrap().len(), before_profiles);
    // A spent nonce does nothing.
    h.fail("custom-import-confirm", &[&nonce]);

    h.command("custom-import-file", &[&source, &token]);
    let prompt = h.wait(|s| s.custom_import_revision > cancelled.custom_import_revision);
    let saved = h.saved.get();
    h.command("custom-import-confirm", &[&prompt.custom_import_prompt[2]]);
    let done = h.wait(|s| s.configuration_saved > saved || !s.error_message.is_empty());
    assert!(done.error_message.is_empty(), "{}", done.error_message);
    let notice = h.wait(|s| s.custom_import_revision > prompt.custom_import_revision);
    assert_eq!(notice.custom_import_prompt[0], "notice");
    // SG's dialer, the SUB-RULE line, and the sub-rules and dns sections.
    assert_eq!(notice.custom_import_prompt[1], "已跳过 4 项界面不支持的设置");

    let y = yaml(&h, "profiles/2.yaml");
    let groups: Vec<_> = y["proxy-groups"].as_sequence().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(groups, ["Relay", "Proxy"]);
    assert_eq!(y["proxy-groups"][1]["use"], serde_yaml::from_str::<Value>("[local, inline]").unwrap());
    assert_eq!(y["rules"], serde_yaml::from_str::<Value>("['RULE-SET,ads,REJECT', 'MATCH,Proxy']").unwrap());
    // importCustomProfile: the rule providers became the app's shared sets.
    assert!(y.get("rule-providers").is_none());
    let sets = &done.settings.config_resources.rule_providers;
    let ads = sets.iter().find(|p| p.label == "ads").expect("ads is shared");
    assert!(ads.url.is_empty());
    assert!(std::fs::read_to_string(ads.path(&h.fixture.0.dir)).unwrap().contains("+.ads.invalid"));
    let remote = sets.iter().find(|p| p.label == "remote-set").expect("remote-set is shared");
    assert_eq!(remote.url, "https://example.invalid/set.yaml");
    assert_eq!(remote.behavior, "domain");
    assert!(y.get("dns").is_none());
    assert_eq!(y["proxy-providers"]["inline"]["health-check"]["interval"], 300);
    assert!(y.get("sub-rules").is_none());
    let profiles = h.fixture.0.profiles().unwrap();
    let local = profiles.iter().find(|p| p.name == "local").unwrap();
    let inline = profiles.iter().find(|p| p.name == "inline").unwrap();
    assert!(!local.custom && local.source.is_empty() && !local.auto_update);
    let inline_yaml = yaml(&h, &format!("profiles/{}.yaml", inline.id));
    assert_eq!(inline_yaml["proxies"][0]["name"], "Inline A");
    let target = profiles.iter().find(|p| p.id == "2").unwrap();
    assert!(target.proxy_dialers.is_empty());
    assert!(done
        .settings
        .config_resources
        .local_proxies
        .iter()
        .any(|p| p["name"] == "SG" && p.get("dialer-proxy").is_none()));

    // A result the core refuses leaves everything as it was.
    let token = h.section("proxy-groups").configuration_custom_token;
    let bad = h.fixture.0.dir.join("import-bad.yaml");
    std::fs::write(&bad, "proxy-providers:\n  extra: {type: file, path: ./x.yaml}\nproxy-groups:\n  - {name: Broken, type: select, proxies: [Missing], use: [extra]}\nrules: ['MATCH,Broken']\n").unwrap();
    let file = std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap();
    let count = h.fixture.0.profiles().unwrap().len();
    let pool = done.settings.config_resources.local_proxies.len();
    h.command("custom-import-file", &[&bad.to_string_lossy(), &token]);
    let prompt = h.wait(|s| s.custom_import_revision > notice.custom_import_revision);
    let refused = h.fail("custom-import-confirm", &[&prompt.custom_import_prompt[2]]);
    assert_eq!(std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(), file);
    assert_eq!(h.fixture.0.profiles().unwrap().len(), count);
    assert!(!h.fixture.0.profiles().unwrap().iter().any(|p| p.name == "extra"));
    assert_eq!(refused.settings.config_resources.local_proxies.len(), pool);
    // A stale token is refused before reading.
    h.fail("custom-import-file", &[&source, "stale"]);
    // An unreadable file reports upstream's message.
    std::fs::write(&bad, "- a\n").unwrap();
    let token = h.section("proxy-groups").configuration_custom_token;
    let unreadable = h.fail("custom-import-file", &[&bad.to_string_lossy(), &token]);
    assert!(unreadable.error_message.contains("此文件不是可导入的配置"), "{}", unreadable.error_message);
    // A file holding only what the editor cannot hold says how much it left out.
    std::fs::write(&bad, "name: value\ndns: {enable: true}\n").unwrap();
    let skipped = h.fail("custom-import-file", &[&bad.to_string_lossy(), &token]);
    assert!(skipped.error_message.contains("已跳过 2 项界面不支持的设置"), "{}", skipped.error_message);
}
