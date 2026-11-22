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
    let s = h.wait(|s| s.rule_set_updating.is_empty() && s.status.contains("规则集合更新失败"));
    let row = &s.rule_set_rows[1];
    assert!(row.remote && !row.editable && !row.updating);
    h.fail("rule-set-import-url", &["", "", "http://127.0.0.1:9/cn.list"]);
}
