//! providers.dart ClashProvidersView against the owned core: new sets from
//! content and files, the rename that rewrites every custom profile, the
//! editor round trip, the users prompt, a refused delete, ordering and URL
//! import checks. No remote URL is fetched (a closed loopback port only).
use super::*;
use serde_yaml::Value;

fn sets(s: &Snapshot) -> Vec<String> {
    s.settings.config_resources.rule_providers.iter().map(|p| p.label.clone()).collect()
}

#[track_caller]
fn reply(h: &Harness, command: &str, ticket: &str, id: &str) -> Vec<String> {
    h.command(command, &[ticket, id]);
    let s = h.wait(|s| s.rule_set_reply.first().map(String::as_str) == Some(ticket) || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{command}: {}", s.error_message);
    s.rule_set_reply
}

#[test]
#[ignore = "owned event core; shared rule-set page"]
fn rule_set_page_creates_renames_edits_and_guards_deletes() {
    let h = Harness::new();
    h.open("");
    let home = h.fixture.0.dir.clone();

    // _handleEditorSave: a new set compiles and lands with its detected behavior.
    let s = h.config("rule-set-save", &["", "ads", "payload:\n  - '+.ads.invalid'\n", ""]);
    let ads = s.settings.config_resources.rule_providers[0].clone();
    assert_eq!((ads.label.as_str(), ads.behavior.as_str(), ads.format.as_str()), ("ads", "domain", "yaml"));
    assert!(ads.compiled_path(&home).is_file());
    let row = &s.rule_set_rows[0];
    assert!(row.editable && !row.remote && row.text, "{row:?}");
    assert_eq!(row.updated, "刚刚");
    h.fail("rule-set-save", &["", "ads", "payload: []\n", ""]);

    // A custom profile uses it, so the runtime carries the injected set.
    std::fs::write(
        home.join("profiles/2.yaml"),
        "proxies: []\nproxy-groups: [{name: C, type: select, proxies: [DIRECT]}]\nrules: ['RULE-SET,ads,REJECT', 'MATCH,C']\ndns: {enable: false, nameserver-policy: {'rule-set:ads': '1.1.1.1'}}\n",
    )
    .unwrap();
    h.tx.send(Command::Profile("2".into(), "apply".into())).unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    h.open("");
    assert_eq!(h.runtime()["rule-providers"]["ads"]["format"], "mrs");

    // ClashProviders.put: a rename rewrites every reference and reloads.
    let token = crate::rule_sets::token(&ads);
    let s = h.config("rule-set-options", &[&ads.id, "blocked", "", &token]);
    assert_eq!(sets(&s), ["blocked"]);
    let two: Value = serde_yaml::from_slice(&std::fs::read(home.join("profiles/2.yaml")).unwrap()).unwrap();
    assert_eq!(two["rules"][0], "RULE-SET,blocked,REJECT");
    assert_eq!(two["dns"]["nameserver-policy"]["rule-set:blocked"], "1.1.1.1");
    assert!(h.runtime()["rule-providers"]["blocked"].is_mapping());
    // A stale dialog is refused.
    h.fail("rule-set-options", &[&ads.id, "other", "", &token]);

    // The editor opens on the file and saves new content under the same path.
    let open = reply(&h, "rule-set-open", "t-open", &ads.id);
    assert_eq!(open[1], "open");
    assert!(open[4].contains("+.ads.invalid"), "{open:?}");
    assert_eq!(open[5], "true");
    let s = h.config("rule-set-save", &[&ads.id, "blocked", "payload:\n  - '+.edited.invalid'\n", &open[6]]);
    let blocked = s.settings.config_resources.rule_providers[0].clone();
    assert_eq!(blocked.file_name(), ads.file_name());
    assert!(std::fs::read_to_string(blocked.path(&home)).unwrap().contains("edited"));

    // _handleDelete: the prompt names the users, and the active user refuses it.
    let prompt = reply(&h, "rule-set-delete-preview", "t-del", &blocked.id);
    assert_eq!(prompt[1], "delete");
    assert!(prompt[3].contains("仍被 fixture-2 使用"), "{prompt:?}");
    h.fail("rule-set-delete", &[&blocked.id]);
    assert!(blocked.path(&home).is_file());

    // _handleImportFromFile: the file name becomes the label.
    let file = home.join("my-list.txt");
    std::fs::write(&file, "+.listed.invalid\n").unwrap();
    let s = h.config("rule-set-import-file", &[&file.to_string_lossy()]);
    assert_eq!(sets(&s), ["blocked", "my-list"]);
    let listed = s.settings.config_resources.rule_providers[1].clone();
    assert_eq!((listed.behavior.as_str(), listed.format.as_str()), ("domain", "text"));

    // ClashProviders.order.
    h.command("rule-set-move", &["1", "0"]);
    let s = h.wait(|s| sets(s) == ["my-list", "blocked"] || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);

    // An unused set deletes with its cache.
    let prompt = reply(&h, "rule-set-delete-preview", "t-del2", &listed.id);
    assert_eq!(prompt[3], "确定删除当前my-list吗？");
    let s = h.config("rule-set-delete", &[&listed.id]);
    assert_eq!(sets(&s), ["blocked"]);
    assert!(!listed.path(&home).exists() && !listed.compiled_path(&home).exists());

    // _handleImportFromUrl: checks, then a set per url that downloads in the
    // background; a closed port fails without leaving the page busy.
    h.fail("rule-set-import-url", &["", "ftp://example.invalid/a.yaml", ""]);
    h.fail("rule-set-import-url", &["blocked", "http://127.0.0.1:9/a.yaml", ""]);
    let batch = "- http://127.0.0.1:9/direct.yaml\nhttp://127.0.0.1:9/direct.yaml 'http://127.0.0.1:9/cn.list'\n";
    let s = h.config("rule-set-import-url", &["", "", batch]);
    assert_eq!(sets(&s), ["blocked", "direct", "cn"]);
    assert!(s.settings.config_resources.rule_providers[1].is_remote());
    let s = h.wait(|s| s.rule_set_updating.is_empty() && s.told("规则集合更新失败"));
    let row = &s.rule_set_rows[1];
    assert!(row.remote && !row.editable && !row.updating);
    h.fail("rule-set-import-url", &["", "", "http://127.0.0.1:9/cn.list"]);
}

/// Serves `body` for every request on a loopback port and counts requests.
fn serve(body: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/remote-set.txt", listener.local_addr().unwrap());
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            // The whole request head, so the reply never races it.
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buffer[..n]),
                }
            }
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, hits)
}

#[test]
#[ignore = "owned event core and a loopback rule-set server; resources entry and in-place reloads"]
fn shared_sets_sync_from_resources_and_reload_in_place() {
    let h = Harness::new();
    let (url, hits) = serve("+.remote.invalid\n+.second.invalid\n");
    h.open("");
    let s = h.config("rule-set-save", &["", "local", "payload: ['+.one.invalid']\n", ""]);
    let local = s.settings.config_resources.rule_providers[0].clone();
    h.config("rule-set-import-url", &["remote", &url, ""]);
    let s = h.wait(|s| s.rule_set_updating.is_empty() && (s.told("失败") || s.settings.config_resources.rule_providers.iter().any(|p| p.label == "remote" && p.last_update > 0)));
    assert!(!s.told("失败"));
    let remote = s.settings.config_resources.rule_providers.iter().find(|p| p.label == "remote").unwrap().clone();
    assert_eq!((remote.behavior.as_str(), remote.format.as_str()), ("domain", "text"));
    assert!(remote.compiled_path(&h.fixture.0.dir).is_file());

    std::fs::write(
        h.fixture.0.dir.join("profiles/2.yaml"),
        "proxies: []\nproxy-groups: [{name: C, type: select, proxies: [DIRECT]}]\nrules: ['RULE-SET,local,REJECT', 'RULE-SET,remote,REJECT', 'MATCH,C']\n",
    )
    .unwrap();
    h.tx.send(Command::Profile("2".into(), "apply".into())).unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    h.open("");
    let count = |name: &str| h.api.get(&["providers", "rules"]).unwrap()["providers"][name]["ruleCount"].as_u64();
    assert_eq!(count("local"), Some(1));
    assert_eq!(count("remote"), Some(2));

    // _reloadIfReferenced: same shape, new content, the runtime file stays.
    let runtime = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
    let token = crate::rule_sets::token(&local);
    h.config("rule-set-save", &[&local.id, "local", "payload: ['+.one.invalid', '+.two.invalid', '+.three.invalid']\n", &token]);
    assert_eq!(count("local"), Some(3));
    assert_eq!(std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(), runtime);

    // The resources page lists the shared sets; the remote one syncs through
    // the app's download (proxies.dart updateProvider / syncRemote).
    h.tx.send(Command::Navigate(12)).unwrap();
    let s = h.wait(|s| s.resources.iter().any(|r| r.id.starts_with("app-rules:")) || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    let row = |s: &Snapshot, title: &str| s.resources.iter().find(|r| r.title == title).cloned().unwrap();
    assert_eq!(row(&s, "remote").id, format!("app-rules:{}", remote.id).as_str());
    assert!(!row(&s, "remote").updating && row(&s, "remote").url == url.as_str());
    assert_eq!(row(&s, "remote").section, "规则集");
    assert!(s.resources.iter().all(|r| r.title != "local"), "only what is downloaded is listed");
    let before = hits.load(std::sync::atomic::Ordering::SeqCst);
    h.tool("update-resource", &[&format!("app-rules:{}", remote.id)]);
    let s = h.wait(|s| s.rule_set_updating.is_empty() && (hits.load(std::sync::atomic::Ordering::SeqCst) > before || s.told("失败")));
    assert!(!s.told("失败"));
    assert!(hits.load(std::sync::atomic::Ordering::SeqCst) > before, "downloaded again");
    assert_eq!(std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(), runtime, "no profile reload for a same-shape refresh");
    assert!(!row(&s, "remote").updating);
    assert_eq!(count("remote"), Some(2));
    // ResourcesAction._due uses the source mtime even if the DB was updated just now.
    let source = remote.path(&h.fixture.0.dir);
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    std::fs::File::options().write(true).open(&source).unwrap().set_modified(old).unwrap();
    let before = hits.load(std::sync::atomic::Ordering::SeqCst);
    h.tool("geo-update", &["true", "1"]);
    let refreshed = h.wait(|s| {
        !s.error_message.is_empty() || (s.rule_set_updating.is_empty()
            && hits.load(std::sync::atomic::Ordering::SeqCst) > before
            && std::fs::metadata(&source).unwrap().modified().unwrap() > old)
    });
    assert!(refreshed.error_message.is_empty(), "{}", refreshed.error_message);
    assert_eq!(count("remote"), Some(2));

}

/// resources.dart _GeoResourceItem: each geo file has its own link and sync,
/// whose end the core reports; 全部更新 shows what failed together.
#[test]
#[ignore = "owned event core and a loopback server; geo files one by one"]
fn geo_files_update_one_by_one_from_their_own_links() {
    use std::io::{Read, Write};
    // GeoSiteList { GeoSite { "CN", [Domain { Domain, "fixture.invalid" }] } }
    let domain = [&[0x08, 2, 0x12, 15][..], b"fixture.invalid"].concat();
    let site = [&[0x0a, 2][..], b"CN", &[0x12, domain.len() as u8], &domain].concat();
    let good = [&[0x0a, site.len() as u8][..], &site].concat();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let body = good.clone();
    std::thread::spawn(move || {
        for socket in server.incoming() {
            let mut socket = socket.unwrap();
            let mut request = [0; 4096];
            let read = socket.read(&mut request).unwrap_or(0);
            let (status, body) = if request[..read].starts_with(b"GET /good") { ("200 OK", &body[..]) } else { ("404 Not Found", &b""[..]) };
            let _ = write!(socket, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = socket.write_all(body);
        }
    });
    let h = Harness::new();
    h.tx.send(Command::Navigate(12)).unwrap();
    // v0.9.6 lists no GEOIP.dat for a Concord core (resources::files).
    let concord = crate::concord_host::executable().is_some();
    let names: Vec<&str> = if concord { vec!["MMDB", "ASN", "GEOSITE"] } else { vec!["MMDB", "ASN", "GEOIP", "GEOSITE"] };
    let s = h.wait(|s| s.resources.len() >= names.len());
    assert_eq!(s.resources.iter().take(names.len()).map(|r| r.title.to_string()).collect::<Vec<_>>(), names);
    assert_eq!(s.resources[0].section, "Geo");
    for (name, path) in [("MMDB", "gone"), ("ASN", "gone"), ("GEOIP", "gone"), ("GEOSITE", "good")].into_iter().filter(|(name, _)| names.contains(name)) {
        let url = format!("http://{address}/{path}");
        h.tool("geo-url", &[name, &url]);
        let s = h.wait(|s| s.resources.iter().any(|r| r.title == name && r.url == url.as_str()) || !s.error_message.is_empty());
        assert!(s.error_message.is_empty(), "{}", s.error_message);
    }
    assert_eq!(h.runtime()["geox-url"]["geosite"].as_str().unwrap(), format!("http://{address}/good"));
    h.tool("update-resource", &["geo:GEOSITE"]);
    let s = h.wait(|s| s.told("GEOSITE 已更新") || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(std::fs::read(h.fixture.0.dir.join("GEOSITE.dat")).unwrap(), good);
    let site = &s.resources[names.len() - 1];
    assert!(!site.updating && !site.chip.is_empty());
    h.tool("update-resource", &["geo:GEOSITE"]);
    h.wait(|s| s.told("GEOSITE 已是最新版本"));
    h.tool("update-resource", &["geo:ASN"]);
    h.wait(|s| s.told("ASN："));
    h.tool("update-resources", &[]);
    let s = h.wait(|s| s.told("项失败"));
    let told = s.notices.last().unwrap();
    let failed: std::collections::BTreeSet<&str> = names.iter().copied().filter(|n| *n != "GEOSITE").collect();
    assert_eq!(told.text, format!("{} 项失败，点击查看", failed.len()));
    assert_eq!(told.failures.iter().map(|f| f.label.as_str()).collect::<std::collections::BTreeSet<_>>(), failed);
}

/// groups.dart _handleSaveProxyGroup with a filter regexp2 refuses.
#[test]
#[ignore = "owned event core; a group's filters are checked before it is saved"]
fn a_group_with_an_invalid_filter_is_not_saved() {
    let h = Harness::new();
    h.open("2");
    let s = h.section("proxy-groups");
    let token = s.configuration_custom_rows[0].token.to_string();
    let group = |filter: &str| format!("name: C\ntype: select\nproxies: [DIRECT]\ninclude-all: true\nexclude-filter: '{filter}'\n");
    h.command("custom-save", &["0", &group("(HK"), &token]);
    let s = h.wait(|s| !s.error_message.is_empty());
    assert!(s.error_message.starts_with("排除筛选不是有效的正则："), "{}", s.error_message);
    h.config("custom-save", &["0", &group("HK|JP"), &token]);
    // _scheduleFilterCheck: the same answer while the form is edited.
    let before = h.wait(|_| true).proxy_core_revision;
    h.command("group-filters-validate", &["7", "JP`(HK", ""]);
    let s = h.wait(|s| s.proxy_core_revision > before);
    assert_eq!(s.proxy_core_reply[..2], ["7", "filters"]);
    assert!(s.proxy_core_reply[2].starts_with("筛选不是有效的正则："), "{:?}", s.proxy_core_reply);
    h.command("group-filters-validate", &["8", "JP`HK", "x"]);
    let s = h.wait(|s| s.proxy_core_reply.first().is_some_and(|t| t == "8"));
    assert_eq!(s.proxy_core_reply[2], "");
}

#[test]
#[ignore = "owned event core; filters page with core regex validation and backup merge"]
fn filters_page_validates_with_the_core_and_restore_replaces_them() {
    let h = Harness::new();
    let initial = h.open("");
    let labels = |s: &Snapshot| s.settings.config_resources.filters.iter().map(|f| f.label.clone()).collect::<Vec<_>>();
    let presets = &initial.settings.config_resources.filters;
    assert_eq!(presets.len(), 11);
    let joined = presets.iter().map(|f| f.regex.as_str()).collect::<Vec<_>>().join("`");
    h.command("group-filters-validate", &["9", &joined, ""]);
    let s = h.wait(|s| s.proxy_core_reply.first().is_some_and(|t| t == "9"));
    assert_eq!(s.proxy_core_reply[2], "");
    let empty = h.config("filter-delete", &[&labels(&initial).join("\n")]);
    assert!(labels(&empty).is_empty());
    h.config("filter-save", &["", "HK", r"(?i)hk|hong\s*kong"]);
    h.config("filter-save", &["", "JP", "jp"]);
    // filter.validate: mihomo's regexp2 rejects it, by part.
    let s = h.fail("filter-save", &["", "Bad", "jp`(?<"]);
    assert!(s.error_message.contains("正则无效"), "{}", s.error_message);
    h.fail("filter-save", &["", "JP", "x"]);
    h.fail("filter-save", &["", " ", "x"]);
    let s = h.config("filter-save", &["HK", "香港", "(?i)hk"]);
    assert_eq!(labels(&s), ["香港", "JP"]);
    h.command("filter-move", &["1", "0"]);
    let s = h.wait(|s| labels(s) == ["JP", "香港"] || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    let s = h.config("filter-delete", &["JP"]);
    assert_eq!(labels(&s), ["香港"]);
    // The selected filters go as one label per line; a label may hold a comma.
    h.config("filter-save", &["", "US, CA", "us|ca"]);
    h.config("filter-save", &["", "SG", "sg"]);
    let s = h.config("filter-delete", &["US, CA\nSG"]);
    assert_eq!(labels(&s), ["香港"]);

    // Restore (RestoreOption.all): the backup's filters replace the list.
    let archive = h.fixture.0.dir.join("filters-backup.zip");
    crate::tools::create_backup(&h.fixture.0, &s.settings, &archive).unwrap();
    let destination = Fixture::new();
    let mut target = Settings { secret: "filters-target".into(), ..Default::default() };
    target.config_resources.filters = vec![
        crate::filters::Filter { label: "香港".into(), regex: "other".into() },
        crate::filters::Filter { label: "same".into(), regex: "same".into() },
    ];
    destination.0.save_settings(&target).unwrap();
    crate::tools::restore_backup(&destination.0, &mut target, &archive).unwrap();
    let restored: Vec<_> = target.config_resources.filters.iter().map(|f| (f.label.as_str(), f.regex.as_str())).collect();
    assert_eq!(restored, [("香港", "(?i)hk")]);
    // RestoreOption.onlyProfiles leaves them alone.
    target.config_resources.filters.push(crate::filters::Filter { label: "same".into(), regex: "same".into() });
    crate::tools::restore_backup_with_notes(&destination.0, &mut target, &archive, crate::tools::RestoreMode::new("profiles", "compatible")).unwrap();
    assert_eq!(target.config_resources.filters.len(), 2);
}

#[test]
#[ignore = "owned event core; custom profile providers page and proxy-provider options"]
fn provider_options_reach_the_injected_provider_and_bad_filters_are_refused() {
    let h = Harness::new();
    std::fs::write(
        h.fixture.0.dir.join("profiles/2.yaml"),
        "proxies: []\nproxy-groups: [{name: C, type: select, use: [fixture-1]}]\nrules: ['MATCH,C']\n",
    )
    .unwrap();
    h.tx.send(Command::Profile("2".into(), "apply".into())).unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    h.open("2");
    let s = h.section("providers");
    let rows: Vec<_> = s.configuration_custom_rows.iter().map(|r| (r.name.to_string(), r.providers.to_string())).collect();
    assert_eq!(rows, [("代理".to_string(), "header".to_string()), ("fixture-1".into(), "proxy".into())]);
    let token = s.configuration_custom_rows[1].token.to_string();
    // _ProxyProviderOptionsView save: the entry lands in the file and the
    // runtime's injected provider carries it beside its own type / path.
    let entry = "health-check: {enable: true, url: 'https://cp.invalid/generate_204', interval: 120}\nfilter: '(?i)local'\noverride: {additional-prefix: 'P-'}\n";
    h.config("custom-save", &["fixture-1", entry, &token, "fixture-1"]);
    let runtime = h.runtime();
    let provider = &runtime["proxy-providers"]["fixture-1"];
    assert_eq!(provider["type"], "file");
    assert_eq!(provider["health-check"]["interval"], 120);
    assert_eq!(provider["filter"], "(?i)local");
    assert_eq!(provider["override"]["additional-prefix"], "P-");
    let names = h.api.get(&["providers", "proxies"]).unwrap()["providers"]["fixture-1"]["proxies"].to_string();
    assert!(names.contains("P-local-one"), "{names}");
    // mihomo rejects the regex, so nothing is written.
    let s = h.section("providers");
    let token = s.configuration_custom_rows[1].token.to_string();
    let before = std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap();
    h.fail("custom-save", &["fixture-1", "filter: '(?<'\n", &token, "fixture-1"]);
    assert_eq!(std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(), before);
}

#[test]
#[ignore = "owned event core; custom rule list marks, duplicate and form save"]
fn custom_rules_mark_missing_targets_duplicate_and_save_form_lines() {
    let h = Harness::new();
    std::fs::write(
        h.fixture.0.dir.join("profiles/2.yaml"),
        "proxies: []\nproxy-groups: [{name: C, type: select, proxies: [DIRECT]}]\nrules: ['DOMAIN,a.invalid,C', 'DOMAIN,b.invalid,Gone', 'MATCH,C']\n",
    )
    .unwrap();
    h.open("2");
    let s = h.section("rules");
    let marks: Vec<_> = s.configuration_custom_rows.iter().map(|r| (r.members == "invalid", r.kind.to_string())).collect();
    assert_eq!(marks[1], (true, "Gone 是一个无效的策略".to_string()));
    assert!(!marks[0].0 && !marks[2].0);
    let rules = |h: &Harness| -> Vec<String> {
        let y: Value = serde_yaml::from_slice(&std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap()).unwrap();
        y["rules"].as_sequence().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect()
    };
    // The core refuses the profile while a target is missing; the form's
    // line for that rule fixes it.
    let token = s.configuration_custom_rows[0].token.to_string();
    h.config("custom-save", &["1", "DOMAIN,b.invalid,DIRECT", &token, ""]);
    let s = h.section("rules");
    assert!(s.configuration_custom_rows.iter().all(|r| r.members != "invalid"));
    let token = s.configuration_custom_rows[0].token.to_string();
    h.config("custom-duplicate", &["0", &token]);
    assert_eq!(rules(&h), ["DOMAIN,a.invalid,C", "DOMAIN,a.invalid,C", "DOMAIN,b.invalid,DIRECT", "MATCH,C"]);
    // A new line goes last.
    let s = h.section("rules");
    let token = s.configuration_custom_rows[0].token.to_string();
    h.config("custom-save", &["", "IP-CIDR,10.0.0.0/8,C,src,no-resolve", &token, ""]);
    assert_eq!(rules(&h).last().unwrap(), "IP-CIDR,10.0.0.0/8,C,src,no-resolve");
    // RulePresetSheet: the chosen presets go first, in preset order.
    let token = h.section("rules").configuration_custom_token;
    h.config("custom-rule-presets", &["lan-direct,block-dot,", &token]);
    assert_eq!(&rules(&h)[..4], ["DST-PORT,853,REJECT", "GEOSITE,private,DIRECT", "GEOIP,LAN,DIRECT,no-resolve", "DOMAIN,a.invalid,C"]);
    // Quick edit replaces the list; a bad line refuses all of it.
    let token = h.section("rules").configuration_custom_token;
    let before = rules(&h);
    let s = h.fail("custom-rules-quick", &["- DOMAIN,x.invalid,C\n- BOGUS,y,C\n", &token]);
    assert!(s.error_message.contains("第 2 行"), "{}", s.error_message);
    assert_eq!(rules(&h), before);
    h.config("custom-rules-quick", &["rules:\n- DOMAIN,x.invalid,C # note\n- 'MATCH,C'\n", &token]);
    assert_eq!(rules(&h), ["DOMAIN,x.invalid,C", "MATCH,C"]);
}

#[test]
#[ignore = "owned event core; custom profile NTP and sniffer settings pages"]
fn settings_pages_write_their_sections_and_reach_the_runtime() {
    let h = Harness::new();
    h.tx.send(Command::Profile("2".into(), "apply".into())).unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    h.open("2");
    let s = h.section("ntp");
    let row = &s.configuration_custom_rows[0];
    assert_eq!((row.name.as_str(), row.kind.as_str()), ("NTP", "默认"));
    h.config("custom-save", &["ntp", "enable: true\nserver: time.cloudflare.com\nport: 123\n", &row.token, ""]);
    let s = h.section("ntp");
    assert_eq!(s.configuration_custom_rows[0].kind, "已开启 · 3 项设置");
    assert_eq!(h.runtime()["ntp"]["server"], "time.cloudflare.com");
    let s = h.section("sniffer");
    let token = s.configuration_custom_rows[0].token.to_string();
    h.config("custom-save", &["sniffer", "enable: true\nsniff: {TLS: {ports: ['443']}, HTTP: {ports: ['80', '8080-8090'], override-destination: false}}\nskip-domain: ['+.push.apple.com']\n", &token, ""]);
    assert_eq!(h.runtime()["sniffer"]["sniff"]["HTTP"]["override-destination"], false);
    // An emptied page removes its section.
    let token = h.section("ntp").configuration_custom_rows[0].token.to_string();
    h.config("custom-save", &["ntp", "{}\n", &token, ""]);
    let y: Value = serde_yaml::from_slice(&std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap()).unwrap();
    assert!(y.get("ntp").is_none());
    assert!(y.get("sniffer").is_some());
}

#[test]
#[ignore = "owned event core; custom profile DNS and TUN settings pages"]
fn dns_and_tun_pages_reach_the_runtime_and_bad_values_are_refused() {
    let h = Harness::new();
    h.tx.send(Command::Profile("2".into(), "apply".into())).unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    h.open("2");
    let token = h.section("dns").configuration_custom_rows[0].token.to_string();
    h.config(
        "custom-save",
        &["dns", "enable: true\nenhanced-mode: fake-ip\nnameserver: ['223.5.5.5']\nnameserver-policy: {'+.example.invalid': '1.1.1.1'}\nfallback-filter: {geoip: false}\n", &token, ""],
    );
    let runtime = h.runtime();
    assert_eq!(runtime["dns"]["enhanced-mode"], "fake-ip");
    assert_eq!(runtime["dns"]["nameserver-policy"]["+.example.invalid"], "1.1.1.1");
    let s = h.section("dns");
    assert!(s.configuration_custom_rows[0].kind.starts_with("已开启"));
    // The core refuses what it cannot load, and nothing is written.
    let token = s.configuration_custom_rows[0].token.to_string();
    let before = std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap();
    h.fail("custom-save", &["dns", "enable: true\nenhanced-mode: bogus\n", &token, ""]);
    assert_eq!(std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap(), before);
    let token = h.section("tun").configuration_custom_rows[0].token.to_string();
    h.config("custom-save", &["tun", "mtu: 1500\nstrict-route: true\n", &token, ""]);
    let y: Value = serde_yaml::from_slice(&std::fs::read(h.fixture.0.dir.join("profiles/2.yaml")).unwrap()).unwrap();
    assert_eq!(y["tun"]["mtu"], 1500);
}

#[test]
#[ignore = "owned event core; app-wide DNS / TUN / core override pages"]
fn app_override_pages_reach_the_runtime_and_skip_custom_dns() {
    let h = Harness::new();
    let save = |page: &str, code: &str| {
        h.tool("save-app-override", &[page, code]);
        let s = h.ran();
        assert!(s.error_message.is_empty(), "{page}: {}", s.error_message);
    };
    save("dns", "enable: true
enhanced-mode: fake-ip
nameserver: ['223.5.5.5']
");
    save("tun", "mtu: 1500
");
    save("general", "tcp-concurrent: false
geodata-loader: standard
mode: global
");
    let runtime = h.runtime();
    assert_eq!(runtime["dns"]["enhanced-mode"], "fake-ip");
    assert_eq!(runtime["tun"]["mtu"], 1500);
    assert_eq!(runtime["tcp-concurrent"], false);
    assert_eq!(runtime["geodata-loader"], "standard");
    assert_eq!(runtime["mode"], "rule", "the general page writes only its keys");
    let overrides = std::fs::read(h.fixture.0.dir.join("overrides.yaml")).unwrap();
    // The core refuses what it cannot load and the old overrides stay.
    h.tool("save-app-override", &["dns", "enhanced-mode: bogus
"]);
    h.wait(|s| !s.error_message.is_empty());
    h.tx.send(Command::ClearError).unwrap();
    h.wait(|s| s.error_message.is_empty());
    assert_eq!(std::fs::read(h.fixture.0.dir.join("overrides.yaml")).unwrap(), overrides);
    // A custom profile sets its DNS in its own content.
    h.tx.send(Command::Profile("2".into(), "apply".into())).unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    let runtime = h.runtime();
    assert_eq!(runtime["dns"]["nameserver"], crate::dns_section::default_section()["nameserver"]);
    assert_eq!(runtime["tun"]["mtu"], 1500);
}

#[test]
#[ignore = "owned event core; network.dart desktop rows"]
fn network_rows_reach_the_runtime_and_bad_values_change_nothing() {
    let h = Harness::new();
    let set = |key: &str, value: &str| {
        h.tool("network", &[key, value]);
        let s = h.ran();
        assert!(s.error_message.is_empty(), "{key}: {}", s.error_message);
        s
    };
    // The defaults already reach the runtime (task.dart).
    set("keep-alive-idle", "60");
    let runtime = h.runtime();
    assert_eq!(runtime["keep-alive-idle"], 60);
    assert_eq!(runtime["keep-alive-interval"], 30);
    assert_eq!(runtime["interface-name"], "");
    assert_eq!(runtime["tun"]["stack"], "mips");
    assert_eq!(runtime["tun"]["dns-hijack"][0], "any:53");
    assert!(runtime["tun"]["route-exclude-address"].as_sequence().unwrap().iter().any(|r| r == "192.168.0.0/16"));
    set("stack", "gvisor");
    set("bypass-private-route", "false");
    set("interface-name-mode", "跟随配置");
    let s = set("disable-keep-alive", "true");
    assert_eq!(s.settings.network.stack, "gvisor");
    let runtime = h.runtime();
    assert_eq!(runtime["tun"]["stack"], "gvisor");
    assert!(runtime["tun"].get("route-exclude-address").is_none());
    assert!(runtime.get("interface-name").is_none());
    assert_eq!(runtime["disable-keep-alive"], true);
    // The bypass list stays out of the runtime and persists.
    let s = set("bypass-domain", "a.example
b.example
");
    assert_eq!(s.settings.network.bypass_domain, ["a.example", "b.example"]);
    let saved: crate::store::Settings = serde_json::from_slice(&std::fs::read(h.fixture.0.dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved.network.bypass_domain, ["a.example", "b.example"]);
    // A bad number is refused before anything is written.
    h.tool("network", &["keep-alive-idle", "soon"]);
    h.wait(|s| !s.error_message.is_empty());
    h.tx.send(Command::ClearError).unwrap();
    let s = h.wait(|s| s.error_message.is_empty());
    assert_eq!(s.settings.network.keep_alive_idle, 60);
}

#[test]
#[ignore = "owned event core; theme.dart pure black, font and text scale"]
fn appearance_items_save_and_bad_values_change_nothing() {
    let h = Harness::new();
    for (key, value) in [("pure-black", "true"), ("font-family", "Segoe UI"), ("text-scale-enable", "true"), ("text-scale", "1.23")] {
        h.tool("appearance", &[key, value]);
    }
    let s = h.wait(|s| s.settings.appearance.text_scale == 1.25 || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert!(s.settings.appearance.pure_black && s.settings.appearance.text_scale_enable);
    assert_eq!(s.settings.appearance.font_family.as_deref(), Some("Segoe UI"));
    let saved: crate::store::Settings = serde_json::from_slice(&std::fs::read(h.fixture.0.dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved.appearance, s.settings.appearance);
    h.tool("appearance", &["text-scale", "large"]);
    h.wait(|s| !s.error_message.is_empty());
    h.tx.send(Command::ClearError).unwrap();
    let s = h.wait(|s| s.error_message.is_empty());
    assert_eq!(s.settings.appearance.text_scale, 1.25);
}

#[test]
#[ignore = "owned event core; icon_sets.dart import, options, order, delete and a loopback url"]
fn icon_set_page_imports_renames_orders_and_deletes() {
    use std::io::{Read, Write};
    let h = Harness::new();
    h.open("");
    let home = h.fixture.0.dir.clone();
    let file = home.join("Qure Icons.json");
    std::fs::write(&file, r#"{"icons":[{"name":"Hong_Kong.png","url":"https://e.test/HK.png"},{"url":"https://e.test/JP.png"}]}"#).unwrap();
    let s = h.config("icon-set-import-file", &[file.to_str().unwrap()]);
    assert_eq!(s.icon_sets.sets.len(), 1);
    assert_eq!(s.icon_sets.sets[0].name, "Qure Icons");
    assert_eq!(s.icon_sets.sets[0].icons.len(), 2);
    let local = s.icon_sets.sets[0].id.clone();
    // Not an icon set, and a local set without a name, change nothing.
    std::fs::write(&file, "{}").unwrap();
    h.fail("icon-set-import-file", &[file.to_str().unwrap()]);
    h.fail("icon-set-options", &[&local, " ", ""]);
    let s = h.config("icon-set-options", &[&local, "我的图标", ""]);
    assert_eq!(s.icon_sets.sets[0].name, "我的图标");
    // importUrl through a loopback server (no outside address).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        for stream in listener.incoming().take(1) {
            let mut stream = stream.unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = r#"{"name":"Remote","icons":[{"url":"https://e.test/A.png"}]}"#;
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        }
    });
    h.fail("icon-set-import-url", &["ftp://example.invalid/set.json", ""]);
    h.config("icon-set-import-url", &[&format!("http://127.0.0.1:{port}/set.json"), ""]);
    let s = h.wait(|s| s.icon_sets.sets.len() == 2 || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    server.join().unwrap();
    assert_eq!(s.icon_sets.sets[1].name, "Remote");
    assert!(s.icon_sets.sets[1].is_remote());
    let saved = crate::icon_sets::IconSets::load(&home);
    assert_eq!(saved.sets.len(), 2);
    // IconSets.order, then the delete.
    h.command("icon-set-move", &["1", "0"]);
    let s = h.wait(|s| s.icon_sets.sets.first().is_some_and(|set| set.name == "Remote"));
    assert_eq!(s.icon_sets.sets[1].id, local);
    let s = h.config("icon-set-delete", &[&local]);
    assert_eq!(s.icon_sets.sets.len(), 1);
    assert_eq!(crate::icon_sets::IconSets::load(&home).sets.len(), 1);
}
