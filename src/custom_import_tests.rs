//! Ported from upstream v0.9.6 test/providers/custom_import_test.dart (pure planner
//! groups). The "importing into a custom profile" group exercises upstream's
//! SQLite database and is covered by the applying batch instead.
use super::*;

#[derive(Default)]
struct App {
    profiles: Vec<(&'static str, &'static str)>,
    keyed: Vec<(&'static str, &'static str, &'static str)>,
    profile_labels: Vec<&'static str>,
    rule_providers: Vec<(&'static str, &'static str)>,
    rule_provider_labels: Vec<&'static str>,
    proxies: Vec<&'static str>,
    group_names: Vec<&'static str>,
}
fn fail(config: &str, app: App) -> ImportIssue {
    read(config.as_bytes(), &app.build()).unwrap_err()
}
fn source(url: &str, key: &str) -> ProviderSource {
    ProviderSource { url: url.into(), age_secret_key: key.into() }
}
impl App {
    fn build(self) -> ImportApp {
        let mut app = ImportApp::default();
        app.profile_labels.extend(self.profile_labels.iter().map(|s| s.to_string()));
        for (url, label) in &self.profiles {
            app.profile_labels.insert(label.to_string());
            app.provider_names.insert(label.to_string());
            app.profile_sources.push((source(url, ""), label.to_string()));
        }
        for (url, key, label) in &self.keyed {
            app.profile_labels.insert(label.to_string());
            app.provider_names.insert(label.to_string());
            app.profile_sources.push((source(url, key), label.to_string()));
        }
        app.rule_provider_labels.extend(self.rule_provider_labels.iter().map(|s| s.to_string()));
        for (url, label) in &self.rule_providers {
            app.rule_provider_labels.insert(label.to_string());
            app.rule_provider_sources.push((source(url, ""), label.to_string()));
        }
        app.proxies = self.proxies.iter().map(|p| serde_yaml::from_str(p).unwrap()).collect();
        app.group_names = self.group_names.iter().map(|s| s.to_string()).collect();
        app
    }
}
fn read_with(config: &str, app: App) -> CustomProfileImport {
    read(config.as_bytes(), &app.build()).unwrap()
}
fn read0(config: &str) -> CustomProfileImport {
    read_with(config, App::default())
}
fn y(text: &str) -> Value {
    serde_yaml::from_str(text).unwrap()
}
fn names(items: &[Mapping]) -> Vec<String> {
    items.iter().map(|m| m["name"].as_str().unwrap().to_string()).collect()
}
fn strings(value: &Value) -> Vec<String> {
    value.as_sequence().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}
fn provider(label: &str, url: &str, key: &str) -> ImportedProvider {
    ImportedProvider { label: label.into(), url: url.into(), age_secret_key: key.into(), content: String::new() }
}

#[test]
fn uses_a_provider_the_app_already_has_under_its_label() {
    let c = read_with(
        "proxy-providers:\n  sub:\n    type: http\n    url: https://example.com/sub\nproxy-groups:\n  - {name: Proxy, type: select, use: [sub]}\n",
        App { profiles: vec![("https://example.com/sub", "My sub")], ..Default::default() },
    );
    assert!(c.proxy_providers.is_empty());
    assert_eq!(strings(&c.proxy_groups[0]["use"]), ["My sub"]);
}

#[test]
fn places_a_renamed_provider_where_use_position_puts_it() {
    let c = read_with(
        "proxy-providers:\n  sub:\n    type: http\n    url: https://example.com/sub\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [DIRECT, REJECT]\n    use: [sub, other]\n    use-position: {sub: 1, other: 2}\n",
        App { profiles: vec![("https://example.com/sub", "My sub")], ..Default::default() },
    );
    let group = &c.proxy_groups[0];
    assert_eq!(strings(&group["use"]), ["My sub", "other"]);
    assert_eq!(group["use-position"], y("{My sub: 1}"));
}

#[test]
fn moves_a_new_provider_off_a_label_the_app_uses() {
    let c = read_with(
        "proxy-providers:\n  sub:\n    type: http\n    url: https://example.com/new\n    health-check: {enable: true, url: https://cp.example.com, interval: 300}\n    override: {additional-prefix: '[sub] '}\nproxy-groups:\n  - {name: Proxy, type: select, use: [sub, other]}\n",
        App { profile_labels: vec!["sub"], ..Default::default() },
    );
    assert_eq!(c.proxy_providers, vec![provider("sub(1)", "https://example.com/new", "")]);
    assert_eq!(strings(&c.proxy_groups[0]["use"]), ["sub(1)", "other"]);
    assert_eq!(c.proxy_provider_options.len(), 1);
    assert_eq!(c.proxy_provider_options[0].0, "sub(1)");
    assert_eq!(
        Value::Mapping(c.proxy_provider_options[0].1.clone()),
        y("{health-check: {enable: true, url: 'https://cp.example.com', interval: 300}, override: {additional-prefix: '[sub] '}}")
    );
}

#[test]
fn adds_file_providers_empty_and_inline_ones_with_their_proxies() {
    let c = read0("proxy-providers:\n  local: {type: file, path: ./local.yaml}\n  inline:\n    type: inline\n    payload:\n      - {name: A, type: ss, server: a.example.com}\n");
    assert_eq!(c.proxy_providers[0], provider("local", "", ""));
    let inline = &c.proxy_providers[1];
    assert_eq!(inline.label, "inline");
    assert!(inline.url.is_empty());
    assert_eq!(y(&inline.content), y("{proxies: [{name: A, type: ss, server: a.example.com}]}"));
}

#[test]
fn matches_a_provider_without_a_key_by_its_url_alone() {
    let c = read_with(
        "proxy-providers:\n  sub: {type: http, url: https://example.com/sub}\nproxy-groups:\n  - {name: Proxy, type: select, use: [sub]}\n",
        App { keyed: vec![("https://example.com/sub", "AGE-SECRET-KEY-1A", "Keyed")], ..Default::default() },
    );
    assert!(c.proxy_providers.is_empty());
    assert_eq!(strings(&c.proxy_groups[0]["use"]), ["Keyed"]);
}

#[test]
fn matches_a_provider_with_a_key_by_its_url_and_key() {
    let c = read_with(
        "proxy-providers:\n  same:\n    type: http\n    url: https://example.com/sub\n    age-secret-key: AGE-SECRET-KEY-1A\n  other:\n    type: http\n    url: https://example.com/sub\n    age-secret-key: AGE-SECRET-KEY-1B\nproxy-groups:\n  - {name: Proxy, type: select, use: [same, other]}\n",
        App {
            profiles: vec![("https://example.com/sub", "Plain")],
            keyed: vec![("https://example.com/sub", "AGE-SECRET-KEY-1A", "Keyed")],
            ..Default::default()
        },
    );
    assert_eq!(c.proxy_providers, vec![provider("other", "https://example.com/sub", "AGE-SECRET-KEY-1B")]);
    assert_eq!(strings(&c.proxy_groups[0]["use"]), ["Keyed", "other"]);
}

#[test]
fn adds_one_provider_for_two_names_sharing_a_url() {
    let c = read0("proxy-providers:\n  a: {type: http, url: https://example.com/sub}\n  b: {type: http, url: https://example.com/sub}\nproxy-groups:\n  - {name: Proxy, type: select, use: [a, b]}\n");
    assert_eq!(c.proxy_providers.len(), 1);
    assert_eq!(c.proxy_providers[0].label, "a");
    assert_eq!(strings(&c.proxy_groups[0]["use"]), ["a"]);
}

#[test]
fn applies_merge_keys() {
    let c = read0("p: &p\n  type: http\n  interval: 3600\nproxy-providers:\n  sub:\n    <<: *p\n    url: https://example.com/sub\n");
    assert_eq!(c.proxy_providers[0].url, "https://example.com/sub");
}

#[test]
fn renames_every_reference_to_a_moved_rule_set() {
    let c = read_with(
        "rule-providers:\n  ads: {type: http, url: https://example.com/ads.yaml, behavior: domain}\n  cn: {type: http, url: https://example.com/cn.yaml, behavior: domain}\nrules:\n  - RULE-SET,ads,REJECT\n  - AND,((RULE-SET,ads),(NETWORK,UDP)),REJECT\n  - RULE-SET,cn,DIRECT\n  - MATCH,DIRECT\ndns:\n  nameserver-policy:\n    rule-set:ads,cn: https://dns.example.com/dns-query\n  fake-ip-filter: ['rule-set:ads', '+.lan']\nsniffer:\n  skip-domain: ['rule-set:cn']\n",
        App {
            rule_providers: vec![("https://example.com/cn.yaml", "China")],
            rule_provider_labels: vec!["ads"],
            ..Default::default()
        },
    );
    assert_eq!(c.rule_providers, vec![provider("ads(1)", "https://example.com/ads.yaml", "")]);
    assert_eq!(
        c.rules,
        [
            "RULE-SET,ads(1),REJECT",
            "AND,((RULE-SET,ads(1)),(NETWORK,UDP)),REJECT",
            "RULE-SET,China,DIRECT",
            "MATCH,DIRECT"
        ]
    );
    // dns and sniffer are not imported, only counted.
    assert_eq!(c.skipped, 2);
}

#[test]
fn adds_an_inline_set_with_its_payload() {
    let c = read0("rule-providers:\n  local: {type: file, path: ./local.yaml, behavior: classical}\n  inline: {type: inline, behavior: domain, payload: [+.example.com]}\n");
    assert!(c.rule_providers[0].content.is_empty());
    assert_eq!(y(&c.rule_providers[1].content), y("{payload: [+.example.com]}"));
}

#[test]
fn keeps_a_proxy_the_app_holds_as_it_is_under_the_app_name() {
    let c = read_with(
        "proxies:\n  - {name: Hong Kong, type: ss, server: hk.example.com, port: 443}\nproxy-groups:\n  - {name: Proxy, type: select, proxies: [Hong Kong, DIRECT]}\nrules:\n  - MATCH,Proxy\n",
        App { proxies: vec!["{name: HK, type: ss, server: hk.example.com, port: 443}"], ..Default::default() },
    );
    assert!(c.proxies.is_empty());
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["HK", "DIRECT"]);
}

#[test]
fn reads_the_port_a_share_link_writes_as_text_as_a_number() {
    let c = read_with(
        "proxies:\n  - {name: Hong Kong, type: ss, server: hk.example.com, port: 443}\nproxy-groups: [{name: G, type: select, proxies: [Hong Kong]}]\n",
        App { proxies: vec!["{name: HK, type: ss, server: hk.example.com, port: '443'}"], ..Default::default() },
    );
    assert!(c.proxies.is_empty());
}

#[test]
fn takes_a_proxy_keeping_an_app_proxy_name_server_and_credentials_as_that_proxy() {
    let c = read_with(
        "proxies:\n  - name: HK\n    type: trojan\n    server: hk.example.com\n    port: 443\n    password: secret\n    sni: hk.example.com\n  - {name: SG, type: trojan, server: sg.example.com, port: 443, password: new}\nproxy-groups:\n  - {name: Proxy, type: select, proxies: [HK, SG]}\n",
        App {
            proxies: vec![
                "{name: HK, type: trojan, server: hk.example.com, port: '443', password: secret, udp: true, skip-cert-verify: false}",
                "{name: SG, type: trojan, server: sg.example.com, port: '443', password: old}",
            ],
            ..Default::default()
        },
    );
    assert_eq!(names(&c.proxies), ["SG-01"]);
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["HK", "SG-01"]);
}

#[test]
fn counts_removed_dialers_even_on_reused_proxies() {
    let c = read_with(
        "proxies:\n  - {name: Hong Kong, type: ss, server: hk.example.com, dialer-proxy: Relay}\n  - {name: Relay, type: ss, server: relay.example.com, dialer-proxy: Chain}\nproxy-groups:\n  - {name: Chain, type: select, proxies: [DIRECT]}\n",
        App { proxies: vec!["{name: HK, type: ss, server: hk.example.com, dialer-proxy: Old}"], ..Default::default() },
    );
    assert_eq!(c.proxies.len(), 1);
    assert_eq!(Value::Mapping(c.proxies[0].clone()), y("{name: Relay, type: ss, server: relay.example.com}"));
    assert_eq!(c.skipped, 2);
}

#[test]
fn moves_a_proxy_and_a_group_off_the_names_of_app_proxies() {
    let c = read_with(
        "proxies:\n  - {name: HK, type: ss, server: new.example.com, port: 443}\n  - {name: SG, type: ss, server: sg.example.com, dialer-proxy: Auto}\nproxy-groups:\n  - {name: Auto, type: url-test, proxies: [HK]}\n  - {name: Proxy, type: select, proxies: [Auto, SG]}\nrules:\n  - DOMAIN,example.com,Auto\nntp: {enable: true, dialer-proxy: Auto}\n",
        App {
            proxies: vec!["{name: HK, type: ss, server: old.example.com}", "{name: Auto, type: ss, server: auto.example.com}"],
            ..Default::default()
        },
    );
    assert_eq!(names(&c.proxies), ["HK-01", "SG"]);
    assert!(!c.proxies[1].contains_key("dialer-proxy"));
    // SG's dialer and the ntp section.
    assert_eq!(c.skipped, 2);
    assert_eq!(names(&c.proxy_groups), ["Auto-01", "Proxy"]);
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["HK-01"]);
    assert_eq!(strings(&c.proxy_groups[1]["proxies"]), ["Auto-01", "SG"]);
    assert_eq!(c.rules, ["DOMAIN,example.com,Auto-01"]);
}

#[test]
fn moves_a_proxy_not_a_group_off_another_profiles_groups() {
    let c = read_with(
        "proxies:\n  - {name: Auto, type: ss, server: new.example.com}\nproxy-groups:\n  - {name: Proxy, type: select, proxies: [Auto]}\nrules:\n  - MATCH,Proxy\n",
        App { group_names: vec!["Auto", "Proxy"], ..Default::default() },
    );
    assert_eq!(names(&c.proxies), ["Auto-01"]);
    assert_eq!(names(&c.proxy_groups), ["Proxy"]);
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["Auto-01"]);
}

#[test]
fn moves_a_name_the_file_repeats_off_its_first_holder() {
    let c = read0("proxies:\n  - {name: A, type: ss, server: a.example.com, dialer-proxy: G}\n  - {name: A, type: ss, server: b.example.com}\nproxy-groups:\n  - {name: G, type: select, proxies: [A]}\n  - {name: G, type: select, proxies: [DIRECT]}\nrules:\n  - MATCH,G\n");
    assert_eq!(names(&c.proxies), ["A", "A-01"]);
    assert_eq!(names(&c.proxy_groups), ["G", "G-01"]);
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["A"]);
    assert_eq!(c.skipped, 1);
    assert_eq!(c.rules, ["MATCH,G"]);
}

#[test]
fn takes_a_proxy_the_file_repeats_whole_as_its_first_holder() {
    let c = read0("proxies:\n  - {name: A, type: ss, server: a.example.com, dialer-proxy: G}\n  - {name: A, type: ss, server: a.example.com, dialer-proxy: H}\nproxy-groups:\n  - {name: G, type: select, proxies: [A]}\n  - {name: H, type: select, proxies: [A]}\n");
    assert_eq!(names(&c.proxies), ["A"]);
    assert_eq!(c.skipped, 2);
}

#[test]
fn moves_a_proxy_not_the_files_group_of_its_name_off_another_profiles_groups() {
    let c = read_with(
        "proxies:\n  - {name: Auto, type: ss, server: a.example.com}\nproxy-groups:\n  - {name: Auto, type: select, proxies: [DIRECT]}\n",
        App { group_names: vec!["Auto"], ..Default::default() },
    );
    assert_eq!(names(&c.proxies), ["Auto-01"]);
    assert_eq!(names(&c.proxy_groups), ["Auto"]);
}

#[test]
fn tells_accounts_of_a_type_without_credentials_by_its_key() {
    let held = "{name: S, type: snell, server: s.example.com, psk: old}";
    let names_of = |proxy: &str| {
        let config = format!("proxies:\n  - {proxy}\nproxy-groups: [{{name: G, type: select, proxies: [S]}}]\n");
        names(&read_with(&config, App { proxies: vec![held], ..Default::default() }).proxies)
    };
    assert!(names_of("{name: S, type: snell, server: s.example.com, psk: old, udp: true}").is_empty());
    assert_eq!(names_of("{name: S, type: snell, server: s.example.com, psk: new}"), ["S-01"]);
}

#[test]
fn reads_names_trimmed_with_references_following() {
    let c = read_with(
        "proxies:\n  - {name: \"HK \", type: ss, server: new.example.com}\nproxy-groups:\n  - {name: \" G\", type: select, proxies: [\"HK \"]}\nrules:\n  - MATCH,G\n",
        App { proxies: vec!["{name: HK, type: ss, server: old.example.com}"], ..Default::default() },
    );
    assert_eq!(names(&c.proxies), ["HK-01"]);
    assert_eq!(names(&c.proxy_groups), ["G"]);
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["HK-01"]);
}

#[test]
fn names_a_proxy_without_one_after_its_server() {
    let c = read0("proxies:\n  - {type: ss, server: a.example.com}\n  - {type: ss, server: b.example.com}\n");
    assert_eq!(names(&c.proxies), ["a.example.com", "b.example.com"]);
}

#[test]
fn moves_a_proxy_off_a_name_the_core_keeps_but_not_a_group() {
    let c = read0("proxies:\n  - {name: GLOBAL, type: ss, server: a.example.com}\nproxy-groups:\n  - {name: GLOBAL, type: select, proxies: [DIRECT]}\n");
    assert_eq!(names(&c.proxies), ["GLOBAL-01"]);
    assert_eq!(names(&c.proxy_groups), ["GLOBAL"]);
}

#[test]
fn keeps_the_keys_that_take_in_every_proxy_or_provider() {
    let c = read0("proxy-groups:\n  - {name: Plain, type: select, proxies: [DIRECT], include-all: false}\n  - {name: All, type: select, proxies: [DIRECT], include-all: true}\n  - {name: Providers, type: select, include-all-providers: true}\n");
    let g = |i: usize| Value::Mapping(c.proxy_groups[i].clone());
    assert_eq!(g(0), y("{name: Plain, type: select, proxies: [DIRECT]}"));
    assert_eq!(g(1), y("{name: All, type: select, proxies: [DIRECT], include-all-proxies: true, include-all-providers: true}"));
    assert_eq!(g(2), y("{name: Providers, type: select, include-all-providers: true}"));
}

#[test]
fn drops_the_sub_rule_lines_since_there_are_no_sub_rules() {
    let c = read0("rules:\n  - SUB-RULE,(NETWORK,tcp),streaming\n  - MATCH,DIRECT\nsub-rules:\n  streaming:\n    - DOMAIN,video.example,DIRECT\n");
    assert_eq!(c.rules, ["MATCH,DIRECT"]);
    // The SUB-RULE line and the sub-rules section.
    assert_eq!(c.skipped, 2);
}

#[test]
fn counts_whole_unsupported_sections_without_decoding_their_contents() {
    let c = read0("rules: ['MATCH,DIRECT']\ndns: {nameserver-policy: [], fallback-filter: false, fake-ip-filter: [a]}\nntp: {enable: true, dialer-proxy: Old}\nsniffer: {sniff: []}\ntun: []\nmixed-port: 7000\n");
    assert_eq!(c.skipped, 5);
    assert_eq!(c.rules, ["MATCH,DIRECT"]);
}

#[test]
fn refuses_a_file_that_is_not_a_config_or_leaves_nothing_to_import() {
    for bad in ["- a\n- b\n", "{}\n", "proxies: [\n", "rules: []\n"] {
        assert_eq!(fail(bad, App::default()), ImportIssue::Unreadable, "{bad}");
    }
    for (only_skipped, count) in [
        ("name: value\n", 1),
        ("dns: {nameserver: [private]}\n", 1),
        ("rules: ['SUB-RULE,(NETWORK,tcp),private']\n", 1),
        ("proxy-providers: {sub: {type: inline, payload: [{type: unknown}]}}\n", 1),
        ("proxies: [{name: z, type: zerotier, network: abc}]\nntp: {enable: true}\n", 2),
    ] {
        assert_eq!(fail(only_skipped, App::default()), ImportIssue::Skipped(count), "{only_skipped}");
    }
    assert_eq!(ImportIssue::Skipped(2).to_string(), "已跳过 2 项界面不支持的设置");
}

#[test]
fn leaves_out_nodes_the_editor_cannot_edit() {
    let c = read0("proxies:\n  - {name: A, type: ss, plugin: unknown}\n  - {name: B, type: trojan, network: xhttp}\n  - {name: C, type: masque, network: ws}\n  - {name: D, type: http, dialer-proxy: null}\n  - {name: E, type: hysteria, protocol: tls}\n  - {name: F, type: rematch, target-sub-rule: a}\n  - {name: G, type: tailscale}\nproxy-groups: [{name: Pick, type: select, proxies: [A, B, C, D, external]}]\nrules: ['MATCH,A']\n");
    assert_eq!(c.skipped, 7);
    assert_eq!(c.proxies.iter().map(|m| Value::Mapping(m.clone())).collect::<Vec<_>>(), [y("{name: D, type: http}")]);
    assert_eq!(strings(&c.proxy_groups[0]["proxies"]), ["A", "B", "C", "D", "external"]);
    assert_eq!(c.rules, ["MATCH,A"]);
    let inline = read0("proxy-providers:\n  local: {type: inline, payload: [{name: V, type: vmess, network: ws, dialer-proxy: Auto}, {name: Z, type: zerotier}]}\n");
    assert_eq!(inline.skipped, 2);
    assert_eq!(y(&inline.proxy_providers[0].content), y("{proxies: [{name: V, type: vmess, network: ws}]}"));
}

#[test]
fn a_name_a_skipped_node_held_never_binds_to_an_app_proxy() {
    let app = || App { proxies: vec!["{name: HK, type: http, server: old.example.com}"], ..Default::default() };
    for link in [
        "proxy-groups: [{name: G, type: select, proxies: [HK]}]",
        "proxy-groups: [{name: G, type: select, default-selected: HK}]",
        "proxy-groups: [{name: G, type: select, empty-fallback: HK}]",
        "rules: ['MATCH,HK']",
    ] {
        let config = format!("proxies: [{{name: \" HK \", type: unknown}}]\n{link}\n");
        assert_eq!(fail(&config, app()), ImportIssue::Proxy("HK".into()), "{link}");
    }
    assert_eq!(ImportIssue::Proxy("HK".into()).to_string(), "HK 是一个无效的代理");
    // A generated name steps over the skipped one.
    let c = read_with(
        "proxies: [{name: \" HK-01 \", type: zerotier}]\nproxy-groups:\n  - {name: HK, type: select, proxies: [DIRECT]}\n  - {name: Pick, type: select, proxies: [HK, HK-01]}\nrules: ['MATCH,HK']\n",
        app(),
    );
    assert_eq!(c.skipped, 1);
    assert_eq!(names(&c.proxy_groups), ["HK-02", "Pick"]);
    assert_eq!(strings(&c.proxy_groups[1]["proxies"]), ["HK-02", "HK-01"]);
    assert_eq!(c.rules, ["MATCH,HK-02"]);
}

#[test]
fn only_a_use_that_would_bind_a_filtered_provider_is_refused() {
    let source = "proxy-providers:\n  local: {type: inline, filter: dropped, payload: [{name: X, type: zerotier}]}\n  sub: {type: http, url: https://example.com, filter: retained}\nproxy-groups:\n  - name: Pick\n    type: select\n    proxies: [DIRECT, REJECT]\n    use: [sub, external]\n    use-position: {local: 1, sub: 0, external: 1}\n";
    let app = || App { profiles: vec![("https://example.com", "local")], ..Default::default() };
    let c = read_with(source, app());
    assert_eq!(c.skipped, 1);
    assert_eq!(strings(&c.proxy_groups[0]["use"]), ["local", "external"]);
    assert_eq!(c.proxy_groups[0]["use-position"], y("{local: 0, external: 1}"));
    assert_eq!(c.proxy_provider_options, vec![("local".to_string(), y("{filter: retained}").as_mapping().unwrap().clone())]);
    let direct = source.replacen("use: [sub,", "use: [local,", 1);
    assert_eq!(fail(&direct, app()), ImportIssue::Provider("local".into()));
    assert_eq!(ImportIssue::Provider("local".into()).to_string(), "local 是一个无效的代理集");
    let missing = read_with(&direct, App { profile_labels: vec!["local"], ..Default::default() });
    assert_eq!(missing.skipped, 1);
    assert_eq!(strings(&missing.proxy_groups[0]["use"]), ["local", "external"]);
    assert!(missing.proxy_provider_options.is_empty());
}

#[test]
fn keeps_only_editable_group_and_provider_settings() {
    let c = read0("proxy-providers:\n  local: {type: file, filter: A, path: secret, interval: 60, override: {udp: false, extra: true}}\n  unused: {type: file, filter: B}\nproxy-groups:\n  - {name: Pick, type: select, use: [local], order: a, profileId: 5, memberLayout: [x], exclude-type: ss, strategy: invalid, policy-priority: skip, tolerance: bad}\n  - {name: Balance, type: load-balance, strategy: round-robin, hash-key: bad, proxies: [Pick], default-selected: Pick}\n");
    assert_eq!(c.skipped, 0);
    assert_eq!(Value::Mapping(c.proxy_groups[0].clone()), y("{name: Pick, type: select, use: [local], exclude-type: ss}"));
    assert_eq!(Value::Mapping(c.proxy_groups[1].clone()), y("{name: Balance, type: load-balance, proxies: [Pick], strategy: round-robin}"));
    assert_eq!(c.proxy_provider_options, vec![("local".to_string(), y("{filter: A, override: {udp: false}}").as_mapping().unwrap().clone())]);
}

#[test]
fn a_smart_group_keeps_its_tolerance_and_priorities() {
    let c = read0("proxy-groups:\n  - {name: Best, type: smart, proxies: [DIRECT], tolerance: 30, policy-priority: 'HK:0.8;JP:1.2', strategy: round-robin, default-selected: DIRECT}\n");
    assert_eq!(
        Value::Mapping(c.proxy_groups[0].clone()),
        y("{name: Best, type: smart, proxies: [DIRECT], tolerance: 30, policy-priority: 'HK:0.8;JP:1.2'}")
    );
}

#[test]
fn refuses_a_fallback_or_rule_target_no_group_lists_at_its_position() {
    assert_eq!(
        fail("proxies: [{name: A, type: ss}]\nproxy-groups: [null, {name: Pick, type: select, proxies: [DIRECT], empty-fallback: A}]\n", App::default()),
        ImportIssue::Proxy("#2 Pick → A".into())
    );
    assert_eq!(
        fail("proxies: [{name: A, type: http}]\nrules: ['SUB-RULE,(NETWORK,tcp),sub', 'MATCH,A']\n", App::default()),
        ImportIssue::RuleType("#2 MATCH,A".into())
    );
}

#[test]
fn empty_credentials_only_reuse_the_same_definition() {
    let node = "name: X, type: http, server: a.test, username: ''";
    let app = || App { proxies: vec!["{name: X, type: http, server: a.test, username: ''}"], ..Default::default() };
    let group = "proxy-groups: [{name: G, type: select, proxies: [X]}]";
    assert!(read_with(&format!("proxies: [{{{node}}}]\n{group}\n"), app()).proxies.is_empty());
    assert_eq!(read_with(&format!("proxies: [{{{node}, tls: true}}]\n{group}\n"), app()).proxies.len(), 1);
}

#[test]
fn rejects_a_rule_set_label_the_rule_line_would_cut_short() {
    let app = || App { rule_providers: vec![("https://r", "a,b")], ..Default::default() };
    for rule in ["RULE-SET,r,DIRECT", "NOT,((RULE-SET,r)),DIRECT"] {
        let config = format!("rule-providers: {{r: {{type: http, url: 'https://r'}}}}\nrules: ['{rule}']\n");
        assert!(matches!(fail(&config, app()), ImportIssue::RuleType(_)), "{rule}");
    }
}

#[test]
fn refuses_a_rule_of_a_type_the_app_does_not_know() {
    assert_eq!(
        read(b"rules:\n  - UNKNOWN,a,DIRECT\n", &ImportApp::default()).unwrap_err(),
        ImportIssue::RuleType("UNKNOWN,a,DIRECT".into())
    );
}

#[test]
fn refuses_an_entry_the_app_cannot_hold_at_its_position() {
    for source in [
        "proxy-groups: [null, {name: bad, type: odd}]",
        "proxy-groups: [null, {name: bad, type: relay}]",
        "proxy-providers: {first: null, bad: {health-check: {enable: true, interval: []}}}",
        "proxy-providers: {first: null, bad: {override: {udp: []}}}",
    ] {
        match fail(source, App::default()) {
            ImportIssue::Entry { item, .. } => assert_eq!(item, "#2 bad", "{source}"),
            other => panic!("{source}: {other:?}"),
        }
    }
}

#[test]
fn unique_labels_and_free_names_follow_upstream_counters() {
    assert_eq!(unique_label("sub(3)", "x", |l| l == "sub(3)"), "sub(4)");
    assert_eq!(unique_label("  ", "fallback", |_| false), "fallback");
    let long = "长".repeat(70);
    assert_eq!(unique_label(&long, "x", |_| false).chars().count(), 64);
    let mut taken: HashSet<String> = ["A".to_string(), "A-01".to_string()].into();
    assert_eq!(free_proxy_name("A", &mut taken), "A-02");
    assert_eq!(link_proxy_name(&y("{name: '-02', type: ss}")), "ss");
}

#[test]
fn apply_replaces_groups_rules_sets_and_clears_override_sections() {
    let plan = read0("rule-providers:
  web: {type: http, behavior: domain, url: 'https://example.invalid/w', path: ./w.yaml}
  local: {type: file, behavior: ipcidr, path: ./l.yaml}
proxy-groups:
  - {name: G, type: select, proxies: [DIRECT]}
rules: ['RULE-SET,web,G', 'MATCH,G']
ntp: {enable: true}
");
    let raw = y("proxies: []
proxy-groups: [{name: Old, type: select, proxies: [DIRECT]}]
rules: ['MATCH,Old']
dns: {enable: true}
sub-rules: {x: ['MATCH,DIRECT']}
mode: rule
");
    assert!(!is_empty(&raw, 0));
    assert!(is_empty(&y("proxies: []
proxy-groups: []
rules: []
"), 0));
    assert!(!is_empty(&y("proxies: []
"), 1));
    let next = apply(&raw, &plan);
    assert_eq!(next["mode"], "rule");
    assert!(next.get("dns").is_none() && next.get("sub-rules").is_none());
    // ntp is counted, not imported.
    assert!(next.get("ntp").is_none());
    assert_eq!(plan.skipped, 1);
    assert_eq!(next["rules"], y("['RULE-SET,web,G', 'MATCH,G']"));
    // The sets are the app's; the profile keeps none of its own.
    assert!(next.get("rule-providers").is_none());
    assert_eq!(plan.rule_providers.len(), 2);
    assert_eq!(next["proxies"], y("[]"));
}

/// _editableProxy: a node the running core cannot run is skipped, as one
/// whose network or plugin it lacks.
#[test]
fn nodes_the_core_cannot_run_are_skipped() {
    let config = "proxies:\n  - {name: a, type: ss, server: 1.1.1.1, port: 1, cipher: aes-128-gcm, password: p}\n  - {name: b, type: vless, server: 1.1.1.1, port: 1, uuid: 6c4c0d2e-3f8a-4b8e-9a43-2c1c8f0e5b11}\n  - {name: c, type: vmess, server: 1.1.1.1, port: 1, uuid: 6c4c0d2e-3f8a-4b8e-9a43-2c1c8f0e5b11, cipher: auto, network: h2}\n  - {name: d, type: ss, server: 1.1.1.1, port: 1, cipher: aes-128-gcm, password: p, plugin: v2ray-plugin}\n";
    let all = read0(config);
    assert_eq!(names(&all.proxies), ["a", "b", "c", "d"]);
    let mut app = App::default().build();
    app.capabilities = crate::core_capabilities::Capabilities::from_reply(&serde_json::json!({
        "proxyTypes": ["ss", "vmess"], "transports": ["ws"], "ssPlugins": ["obfs"], "congestionControllers": [],
    }));
    let c = read(config.as_bytes(), &app).unwrap();
    assert_eq!(names(&c.proxies), ["a"]);
    assert_eq!(c.skipped, 3);
}
