//! Cross-feature regression against an owned event core, never the user's instance.
#[path = "configuration_reference_tests.rs"]
mod reference_tests;
#[path = "custom_import_apply_tests.rs"]
mod custom_import_apply_tests;
#[path = "proxy_form_core_tests.rs"]
mod proxy_form_core_tests;
#[path = "rule_set_page_tests.rs"]
mod rule_set_page_tests;

use crate::{
    api::Api,
    profile_ops::tests::Fixture,
    store::{Profile, Settings},
    worker::{Command, Snapshot},
};
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
struct Harness {
    fixture: Fixture,
    tx: mpsc::Sender<Command>,
    rx: mpsc::Receiver<Snapshot>,
    quit: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    api: Api,
    saved: Cell<u64>,
    opened: Cell<u64>,
    view: Cell<u64>,
    done: Cell<u64>,
}
impl Drop for Harness {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
impl Harness {
    fn new() -> Self {
        Self::with_mitm(false)
    }
    fn with_mitm(mitm: bool) -> Self {
        Self::with_mitm_settings(crate::mitm::Mitm { enable: mitm, ..Default::default() })
    }
    fn with_mitm_settings(mitm: crate::mitm::Mitm) -> Self {
        // Keep another harness from reserving the same ports between dropping
        // our listeners and the child binding them. Tests run concurrently once ready.
        static STARTUP: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _startup = STARTUP.lock().unwrap_or_else(|e| e.into_inner());
        use std::net::TcpListener;
        let fixture = Fixture::new();
        for (id,custom,yaml) in [
            ("1",false,"proxies: [{name: local-one, type: direct}]\nproxy-groups: [{name: pick, type: select, proxies: [DIRECT, REJECT, local-one]}]\nrules: ['MATCH,DIRECT']\nmode: rule\n"),
            ("2",true,"proxies: []\nproxy-groups: [{name: C, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,C']\n"),
            ("3",true,"proxies: []\nproxy-groups: [{name: Third, type: select, proxies: [local-one]}]\nrules: ['MATCH,Third']\n")
        ] {fixture.0.commit_profile(&Profile{id:id.into(),name:format!("fixture-{id}"),custom,auto_update:false,..Default::default()},yaml.as_bytes(),None).unwrap();}
        let controller = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let settings = Settings {
            endpoint: format!("http://{}", controller.local_addr().unwrap()),
            managed_port: Some(proxy.local_addr().unwrap().port()),
            secret: "configuration-regression".into(),
            active_profile: "1".into(),
            event_core: true,
            mitm,
            auto_run: Some(true),
            ..Default::default()
        };
        let api = Api::new(&settings.endpoint, &settings.secret).unwrap();
        fixture.0.save_settings(&settings).unwrap();
        drop(controller);
        drop(proxy);
        let (tx, commands) = mpsc::channel();
        let (publish, rx) = mpsc::sync_channel(32);
        let quit = Arc::new(AtomicBool::new(false));
        let stop = quit.clone();
        let home = fixture.0.dir.clone();
        let thread = std::thread::spawn(move || {
            crate::worker::run(
                crate::store::Store { dir: home },
                settings,
                commands,
                publish,
                stop,
            )
        });
        let h = Self {
            fixture,
            tx,
            rx,
            quit,
            thread: Some(thread),
            api,
            saved: Cell::new(0),
            opened: Cell::new(0),
            view: Cell::new(0),
        done: Cell::new(0),
        };
        let initial = h.wait(|s| s.connected && !s.busy);
        assert!(initial.owned_core, "{}", initial.error_message);
        h
    }
    #[track_caller]
    fn wait(&self, predicate: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let start = Instant::now();
        loop {
            let s = self.rx.recv_timeout(Duration::from_secs(20)).unwrap();
            self.saved.set(s.configuration_saved);
            self.opened.set(s.configuration_open);
            self.view.set(s.configuration_view);
            self.done.set(s.done);
            if !s.busy && predicate(&s) {
                return s;
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "timed out: {}; connected={}, busy={}, modules={}, editor={}, updating={}",
                s.error_message, s.connected, s.busy, s.mitm_modules.modules.len(),
                s.mitm_modules.editor.is_some(), s.mitm_modules.updating.len()
            );
        }
    }
    fn command(&self, action: &str, args: &[&str]) {
        self.tx
            .send(Command::Configuration(
                action.into(),
                args.iter().map(|s| s.to_string()).collect(),
            ))
            .unwrap();
    }
    /// The snapshot once one more command has run.
    #[track_caller]
    fn ran(&self) -> Snapshot {
        let before = self.done.get();
        self.wait(|s| s.done > before)
    }
    fn tool(&self, action: &str, args: &[&str]) {
        eprintln!("MITM test action: {action}");
        self.tx.send(Command::Tool(action.into(), args.iter().map(|s| s.to_string()).collect())).unwrap();
    }
    fn open(&self, id: &str) -> Snapshot {
        let before = self.opened.get();
        self.command("open", &[id]);
        let s = self.wait(|s| s.configuration_open > before || !s.error_message.is_empty());
        assert!(s.error_message.is_empty(), "{}", s.error_message);
        s
    }
    fn config(&self, action: &str, args: &[&str]) -> Snapshot {
        let before = self.saved.get();
        self.command(action, args);
        let s = self.wait(|s| s.configuration_saved > before || !s.error_message.is_empty());
        assert!(s.error_message.is_empty(), "{action}: {}", s.error_message);
        s
    }
    fn fail(&self, action: &str, args: &[&str]) -> Snapshot {
        let before = self.saved.get();
        self.command(action, args);
        let s = self.wait(|s| !s.error_message.is_empty());
        assert_eq!(s.configuration_saved, before);
        self.tx.send(Command::ClearError).unwrap();
        self.wait(|s| s.error_message.is_empty());
        s
    }
    fn section(&self, section: &str) -> Snapshot {
        let before = self.view.get();
        self.command("custom-section", &[section]);
        let s = self.wait(|s| s.configuration_view > before || !s.error_message.is_empty());
        assert!(s.error_message.is_empty(), "{}", s.error_message);
        s
    }
    fn runtime(&self) -> serde_yaml::Value {
        serde_yaml::from_slice(&std::fs::read(self.fixture.0.dir.join("runtime.yaml")).unwrap())
            .unwrap()
    }
}
#[test]
#[ignore = "owned event core; configuration scripts, rules, providers and cross-profile transactions"]
fn complete_configuration_pipeline_applies_and_rolls_back_across_features() {
    let h = Harness::new();
    h.open("1");
    h.config("rule-save", &["profile", "", "DOMAIN,own.invalid,REJECT"]);
    let s = h.config("rule-save", &["global", "", "DOMAIN,global.invalid,MATCH"]);
    let global = s.settings.config_resources.rules[0].id.clone();
    assert_eq!(h.runtime()["rules"][0], "DOMAIN,own.invalid,REJECT");
    assert_eq!(h.runtime()["rules"][1], "DOMAIN,global.invalid,DIRECT");
    h.config("rule-enabled", &[&global, "false"]);
    assert_eq!(h.runtime()["rules"].as_sequence().unwrap().len(), 2);
    let old_runtime = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
    let code="async function main(config) { config.mode='global'; config.dns={enable:false}; return config; }";
    let s = h.config("script-save", &["", "transform", "", code]);
    let id = s.settings.config_resources.scripts[0].id.clone();
    assert_eq!(
        std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
        old_runtime,
        "an unselected script must not reload the core"
    );
    // v0.9.4: the selected script runs and the added rules stay ahead of it.
    h.config("script-select", &[&id]);
    assert_eq!(h.api.get(&["configs"]).unwrap()["mode"], "global");
    assert_eq!(h.runtime()["rules"][0], "DOMAIN,own.invalid,REJECT");
    assert_eq!(h.runtime()["rules"].as_sequence().unwrap().len(), 2);
    h.fail(
        "script-save",
        &[
            &id,
            "transform",
            "",
            "function main(){throw new Error('fixture failure')}",
        ],
    );
    assert_eq!(h.api.get(&["configs"]).unwrap()["mode"], "global");
    assert_eq!(
        &*h.fixture.0.settings().unwrap().config_resources.scripts[0].content,
        code
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(h.fixture.0.dir.join("settings.json"))
            .unwrap();
        h.fail(
            "script-save",
            &[
                &id,
                "transform",
                "",
                "function main(c){c.mode='direct';return c}",
            ],
        );
        assert_eq!(h.api.get(&["configs"]).unwrap()["mode"], "global");
        assert_eq!(
            &*h.fixture.0.settings().unwrap().config_resources.scripts[0].content,
            code
        );
        drop(lock);
    }
    h.config("script-delete", &[&id]);
    assert_eq!(h.api.get(&["configs"]).unwrap()["mode"], "rule");
    let old = h.saved.get();
    h.command("node-import", &["local-one"]);
    let s = h.wait(|s| {
        s.settings.config_resources.local_proxies.len() == 1 || !s.error_message.is_empty()
    });
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(h.saved.get(), old);
    h.open("2");
    let s = h.section("proxy-groups");
    let item = &s.configuration_custom_rows[0];
    // The group form's save: its code under the group's key.
    h.config(
        "custom-save",
        &[&item.key, "name: CustomMain\ntype: select\nproxies: [local-one, DIRECT]\n", &item.token, ""],
    );
    let raw = crate::profile_ops::raw(&h.fixture.0, "2").unwrap();
    let y: serde_yaml::Value = serde_yaml::from_slice(&raw).unwrap();
    assert_eq!(y["rules"][0], "MATCH,CustomMain");
    assert!(y["proxies"].as_sequence().unwrap().is_empty());
    h.tx.send(Command::Profile("2".into(), "apply".into()))
        .unwrap();
    let s = h.wait(|s| s.settings.active_profile == "2" || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(
        h.api.get(&["proxies"]).unwrap()["proxies"]["CustomMain"]["now"],
        "local-one"
    );
    let s = h.section("proxies");
    let row = &s.configuration_custom_rows[0];
    h.config(
        "custom-save",
        &[&row.key, "name: renamed\ntype: direct\n", &row.token, ""],
    );
    for profile in ["2", "3"] {
        let raw = crate::profile_ops::raw(&h.fixture.0, profile).unwrap();
        let y: serde_yaml::Value = serde_yaml::from_slice(&raw).unwrap();
        assert_eq!(y["proxy-groups"][0]["proxies"][0], "renamed");
    }
    assert!(h.api.get(&["proxies"]).unwrap()["proxies"]
        .get("renamed")
        .is_some());
    // dialers.dart: a named proxy's dialer reaches the core; one leading
    // back through its own group is refused.
    let s = h.section("dialers");
    let row = s.configuration_custom_rows.iter().find(|r| r.name == "renamed").unwrap().clone();
    assert!(crate::proxy_dialers::unpack(&row.yaml).iter().all(|o| o.key != "CustomMain"));
    h.fail("custom-dialer", &["renamed", "CustomMain", &row.token]);
    h.fail("custom-dialer", &["renamed", "DIRECT", &row.token]);
    let s = h.section("proxy-groups");
    h.config("custom-save", &["", "name: Via
type: select
proxies: [DIRECT]
", &s.configuration_custom_token, ""]);
    let s = h.section("dialers");
    let row = s.configuration_custom_rows.iter().find(|r| r.name == "renamed").unwrap().clone();
    h.config("custom-dialer", &["renamed", "Via", &row.token]);
    let dialed = |h: &Harness| h.runtime()["proxies"].as_sequence().unwrap().iter().find(|p| p["name"] == "renamed").unwrap()["dialer-proxy"].clone();
    assert_eq!(dialed(&h), "Via");
    let s = h.section("dialers");
    let row = s.configuration_custom_rows.iter().find(|r| r.name == "renamed").unwrap().clone();
    assert_eq!((row.kind.as_str(), row.members.as_str()), ("Via", ""));
    h.config("custom-dialer", &["renamed", "", &row.token]);
    assert!(dialed(&h).is_null());
    let s = h.section("proxy-groups");
    let via = s.configuration_custom_rows.iter().find(|r| r.name == "Via").unwrap().clone();
    h.config("custom-delete", &[&via.key, &via.token]);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let before2 = crate::profile_ops::raw(&h.fixture.0, "2").unwrap();
        let before3 = crate::profile_ops::raw(&h.fixture.0, "3").unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(h.fixture.0.dir.join("profiles/3.yaml"))
            .unwrap();
        let s = h.section("proxies");
        let row = &s.configuration_custom_rows[0];
        h.fail(
            "custom-save",
            &[
                &row.key,
                "name: rejected-rename\ntype: direct\n",
                &row.token,
                "",
            ],
        );
        assert_eq!(crate::profile_ops::raw(&h.fixture.0, "2").unwrap(), before2);
        assert_eq!(crate::profile_ops::raw(&h.fixture.0, "3").unwrap(), before3);
        assert_eq!(
            h.fixture
                .0
                .settings()
                .unwrap()
                .config_resources
                .local_proxies[0]["name"],
            "renamed"
        );
        assert!(h.api.get(&["proxies"]).unwrap()["proxies"]
            .get("renamed")
            .is_some());
        drop(lock);
    }
    let s = h.section("proxy-groups");
    h.config(
        "custom-save",
        &["", "name: FromSubscription\ntype: select\nuse: [fixture-1]\n", &s.configuration_custom_token, ""],
    );
    assert_eq!(
        h.api.get(&["proxies"]).unwrap()["proxies"]["FromSubscription"]["all"][0],
        "local-one"
    );
    h.tx.send(Command::Profile("1".into(), "edit-file".into()))
        .unwrap();
    let opened = h.wait(|s| s.document_edit_id == "1" && s.document_revision > 0);
    h.tx.send(Command::SaveProfileFile(
        "1".into(),
        "proxies: [{name: provider-new, type: direct}]\nrules: ['MATCH,DIRECT']\n".into(),
    ))
    .unwrap();
    let saved = h.wait(|s| s.file_saved > opened.file_saved || !s.error_message.is_empty());
    assert!(saved.error_message.is_empty(), "{}", saved.error_message);
    let started = Instant::now();
    loop {
        let p = h.api.get(&["proxies"]).unwrap();
        if p["proxies"]["FromSubscription"]["all"]
            .as_array()
            .is_some_and(|v| v.iter().any(|n| n == "provider-new"))
        {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(25));
    }
    h.tx.send(Command::SaveProfile(
        "1".into(),
        "renamed-subscription".into(),
        "".into(),
        false,
        "1440".into(),
        String::new(),
        None,
        None,
    ))
    .unwrap();
    h.wait(|s| s.profile_saved > 0 || !s.error_message.is_empty());
    assert_eq!(
        h.fixture
            .0
            .profiles()
            .unwrap()
            .iter()
            .find(|p| p.id == "1")
            .unwrap()
            .name,
        "renamed-subscription"
    );
    let custom: serde_yaml::Value =
        serde_yaml::from_slice(&crate::profile_ops::raw(&h.fixture.0, "2").unwrap()).unwrap();
    assert_eq!(custom["proxy-groups"][1]["use"][0], "renamed-subscription");
    let runtime: serde_yaml::Value =
        serde_yaml::from_slice(&std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap())
            .unwrap();
    assert_eq!(
        runtime["proxy-providers"]["renamed-subscription"]["type"],
        "file"
    );
    let before = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
    h.fail(
        "custom-save",
        &["0", "name: bad\ntype: direct", "outdated-token", ""],
    );
    assert_eq!(
        std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
        before
    );
    drop(h);
}

#[test]
fn backup_remaps_resources_shared_node_collisions_and_discards_partial_restore_files() {
    use crate::configuration::{Resources, Rule, Script};
    let source = Fixture::new();
    let destination = Fixture::new();
    let global = Rule::parse("DOMAIN,global.invalid,MATCH").unwrap();
    let resources=Resources{scripts:vec![Script{id:"script".into(),name:"shared".into(),content:Arc::new("function main(c){return c}".into()),..Default::default()}],rules:vec![global.clone()],local_proxies:vec![Arc::new(serde_yaml::from_str("name: A\ntype: ss\nserver: example.invalid\nport: 443\ncipher: aes-128-gcm\npassword: source\n").unwrap())],..Default::default()};
    let mut settings = Settings {
        active_profile: "1".into(),
        config_resources: resources,
        secret: "source-only".into(),
        ..Default::default()
    };
    // Shared rule sets: a local one travels with its rules, a remote one by url.
    let ads = crate::rule_sets::RuleProvider { id: "ads-id".into(), label: "ads".into(), behavior: "domain".into(), ..Default::default() };
    std::fs::create_dir_all(ads.path(&source.0.dir).parent().unwrap()).unwrap();
    std::fs::write(ads.path(&source.0.dir), "payload: ['+.source.invalid']").unwrap();
    let web = crate::rule_sets::RuleProvider { id: "web-id".into(), label: "web".into(), url: "https://example.invalid/web.yaml".into(), ..Default::default() };
    settings.config_resources.rule_providers = vec![ads, web];
    source.0.save_settings(&settings).unwrap();
    source
        .0
        .commit_profile(
            &Profile {
                id: "1".into(),
                name: "regular".into(),
                extension: crate::configuration::Extension {
                    mode: "script".into(),
                    script_id: "script".into(),
                    disabled_global: std::collections::HashSet::from([global.id.clone()]),
                    ..Default::default()
                },
                ..Default::default()
            },
            b"proxies: []\nrules: ['MATCH,DIRECT']\n",
            None,
        )
        .unwrap();
    source.0.commit_profile(&Profile{id:"2".into(),name:"custom".into(),custom:true,proxy_dialers:std::collections::HashMap::from([("A".into(),"DIRECT".into())]),..Default::default()},b"proxies: []\nproxy-groups: [{name: Select, type: select, proxies: [A]}]\nrules: ['RULE-SET,ads,REJECT', 'RULE-SET,web,Select', 'MATCH,A']\n",None).unwrap();
    let archive = source.0.dir.join("backup.zip");
    crate::tools::create_backup(&source.0, &settings, &archive).unwrap();
    let mut target=Settings{secret:"target-only".into(),config_resources:Resources{scripts:vec![Script{id:"script".into(),name:"existing".into(),..Default::default()}],local_proxies:vec![Arc::new(serde_yaml::from_str("name: A\ntype: ss\nserver: example.invalid\nport: 443\ncipher: aes-128-gcm\npassword: target\n").unwrap())],..Default::default()},..Default::default()};
    target.config_resources.rule_providers = vec![
        crate::rule_sets::RuleProvider { id: "t-ads".into(), label: "ads".into(), ..Default::default() },
        crate::rule_sets::RuleProvider { id: "t-web".into(), label: "remote".into(), url: "https://example.invalid/web.yaml".into(), ..Default::default() },
    ];
    destination.0.save_settings(&target).unwrap();
    destination.0.commit_profile(&Profile{id:"8".into(),name:"existing".into(),custom:true,..Default::default()},b"proxies: []\nproxy-groups: [{name: A-01, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,DIRECT']\n",None).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(destination.0.dir.join("profiles.json"))
            .unwrap();
        assert!(crate::tools::restore_backup(&destination.0, &mut target, &archive).is_err());
        drop(lock);
        assert_eq!(destination.0.profiles().unwrap().len(), 1);
        let files = std::fs::read_dir(destination.0.dir.join("profiles"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|v| v == "yaml"))
            .count();
        assert_eq!(files, 1, "failed restore left orphan YAML files");
        assert_eq!(target.secret, "target-only");
    }
    assert_eq!(
        crate::tools::restore_backup(&destination.0, &mut target, &archive).unwrap(),
        2
    );
    assert_eq!(target.secret, "target-only");
    // RestoreStrategy.compatible: a script with the same id is replaced.
    assert_eq!(target.config_resources.scripts.len(), 1);
    let sets: Vec<_> = target.config_resources.rule_providers.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(sets, ["ads", "remote", "ads(1)"], "a held url is reused, a taken label moves");
    let restored_ads = &target.config_resources.rule_providers[2];
    assert_eq!(restored_ads.id, "ads-id");
    assert!(std::fs::read_to_string(restored_ads.path(&destination.0.dir)).unwrap().contains("source.invalid"));
    let custom = destination.0.profiles().unwrap().into_iter().find(|p| p.name == "custom").unwrap();
    let custom_yaml: serde_yaml::Value = serde_yaml::from_slice(&crate::profile_ops::raw(&destination.0, &custom.id).unwrap()).unwrap();
    assert_eq!(custom_yaml["rules"][0], "RULE-SET,ads(1),REJECT");
    assert_eq!(custom_yaml["rules"][1], "RULE-SET,remote,Select");
    let profiles = destination.0.profiles().unwrap();
    let regular = profiles.iter().find(|p| p.name == "regular").unwrap();
    assert_eq!(regular.extension.script_id, "script");
    assert!(target
        .config_resources
        .scripts
        .iter()
        .any(|s| s.id == regular.extension.script_id && s.name == "shared"));
    let rule = &target.config_resources.rules[0];
    assert_eq!(rule.id, global.id);
    assert!(regular.extension.disabled_global.contains(&rule.id));
    assert_eq!(target.config_resources.local_proxies.len(), 2);
    assert_eq!(target.config_resources.local_proxies[1]["name"], "A-02");
    let custom = profiles.iter().find(|p| p.name == "custom").unwrap();
    let raw = crate::profile_ops::raw(&destination.0, &custom.id).unwrap();
    let y: serde_yaml::Value = serde_yaml::from_slice(&raw).unwrap();
    assert_eq!(y["proxy-groups"][0]["proxies"][0], "A-02");
    assert_eq!(y["rules"][2], "MATCH,A-02");
    assert_eq!(custom.proxy_dialers["A-02"], "DIRECT");
}

#[test]
#[ignore = "isolated HTTP script server and owned core; stale results and responsive edits"]
fn script_updates_do_not_block_edits_overwrite_newer_content_or_commit_failed_downloads() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let h = Harness::new();
    h.open("1");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let fixture_address = listener.local_addr().unwrap();
    let url = format!(
        "http://{}/transform.js?token=never-show",
        listener.local_addr().unwrap()
    );
    let (began, waiting) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let (response_received, wait_received) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for step in 0..4 {
            let mut socket = loop {
                let (mut candidate, _) = listener.accept().unwrap();
                candidate
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut first = [0u8; 1];
                // A proxy may open and abandon a connection before sending a
                // request. That must not terminate this four-response fixture.
                match candidate.peek(&mut first) {
                    Ok(0) => continue,
                    // Windows can report an abandoned preconnection as RST
                    // instead of EOF. Neither has sent an HTTP request, so
                    // neither consumes a response slot. Real request failures
                    // and all response assertions remain failures below.
                    Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
                    Ok(_) => break candidate,
                    Err(error) => panic!("script fixture initial read failed: {error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|s| s == b"\r\n\r\n") {
                let n = socket.read(&mut chunk).unwrap();
                if n == 0 {
                    return;
                }
                request.extend_from_slice(&chunk[..n]);
            }
            if step == 0 {
                began.send(()).unwrap();
                hold.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            eprintln!("script fixture received complete headers: response_slot={step}, bytes={}", request.len());
            let response = match step {
                0 | 3 => {
                    let body = "function main(c){c.mode='direct';return c}";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                }
                1 => "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .into(),
                _ => {
                    "HTTP/1.1 200 OK\r\nContent-Length: 4194305\r\nConnection: close\r\n\r\n".into()
                }
            };
            socket.write_all(response.as_bytes()).unwrap();
            socket.flush().unwrap();
            eprintln!("script fixture flushed response_slot={step}");
            // Wait until the client has processed the response before dropping
            // this Windows loopback socket. Preserve the HTTP failure checks.
            wait_received.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    });
    // Deliberately abandon a preconnection; response slots belong to actual
    // HTTP requests, not merely accepted TCP sockets.
    drop(std::net::TcpStream::connect(fixture_address).unwrap());
    let s = h.config(
        "script-save",
        &["", "remote", &url, "function main(c){return c}"],
    );
    let script = &s.settings.config_resources.scripts[0];
    let id = script.id.clone();
    let old_token = crate::configuration::script_token(script);
    h.command("script-update", &[&id]);
    h.wait(|s| s.script_updating.contains(&id));
    waiting.recv_timeout(Duration::from_secs(5)).unwrap();
    let started = Instant::now();
    let manual = "function main(c){c.mode='global';return c}";
    h.config(
        "script-save",
        &[&id, "renamed while downloading", &url, manual, &old_token],
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "download blocked metadata edit"
    );
    release.send(()).unwrap();
    h.wait(|s| s.script_updating.is_empty());
    response_received.send(()).unwrap();
    let current = &h.fixture.0.settings().unwrap().config_resources.scripts[0];
    assert_eq!(&*current.content, manual);
    assert_eq!(current.name, "renamed while downloading");
    h.fail(
        "script-save",
        &[
            &id,
            "old editor",
            &url,
            "function main(c){return c}",
            &old_token,
        ],
    );
    assert_eq!(
        &*h.fixture.0.settings().unwrap().config_resources.scripts[0].content,
        manual
    );
    // A download that fails in the background is told, and changes nothing.
    let refused = |text: &str| {
        let saved = h.saved.get();
        h.command("script-update", &[&id]);
        let s = h.wait(|s| s.told(text));
        assert_eq!(s.configuration_saved, saved);
        s.notices.last().unwrap().text.clone()
    };
    let told = refused("403");
    response_received.send(()).unwrap();
    assert!(!told.contains("never-show"));
    assert_eq!(
        &*h.fixture.0.settings().unwrap().config_resources.scripts[0].content,
        manual
    );
    let told = refused("4 MiB");
    response_received.send(()).unwrap();
    assert!(!told.is_empty());
    assert_eq!(
        &*h.fixture.0.settings().unwrap().config_resources.scripts[0].content,
        manual
    );
    h.command("script-import-url", &[&url]);
    let s = h.wait(|s| s.settings.config_resources.scripts.len() == 2);
    response_received.send(()).unwrap();
    let imported = &s.settings.config_resources.scripts[1];
    assert_eq!(imported.name, "transform");
    assert_eq!(imported.url, url);
    assert!(imported.content.contains("mode='direct'"));
    assert_ne!(imported.id, id);
    server.join().unwrap();
    assert_eq!(h.api.get(&["configs"]).unwrap()["mode"], "rule");
}

#[test]
#[ignore = "isolated configuration store and owned event core"]
fn script_imports_use_unique_names_and_do_not_change_the_active_script() {
    let h = Harness::new();
    h.open("1");
    let template = "const main = (config) => {\n  return config;\n}";
    h.fail("script-save", &["", "  ", "", template]);
    let s = h.config("script-save", &["", "sample", "", template]);
    let id = s.settings.config_resources.scripts[0].id.clone();
    h.config("script-select", &[&id]);
    h.fail("script-save", &["", " sample ", "", template]);
    h.config("script-save", &[&id, "sample", "", template]);
    let path = h.fixture.0.dir.join("sample.js");
    std::fs::write(&path, format!("\u{feff}{template}")).unwrap();
    let file = path.to_str().unwrap();
    h.command("script-import-file", &[file]);
    h.command("script-import-file", &[file]);
    let s = h.wait(|s| s.settings.config_resources.scripts.len() == 3);
    let scripts = &s.settings.config_resources.scripts;
    assert_eq!(scripts[1].name, "sample(1)");
    assert_eq!(scripts[2].name, "sample(2)");
    assert_eq!(scripts[1].content.as_str(), template);
    assert!(scripts[1].url.is_empty());
    assert_ne!(scripts[1].id, scripts[2].id);
    h.fail("script-save", &[&scripts[2].id, "sample(1)", "", template]);
    assert_eq!(h.fixture.0.profiles().unwrap().iter().find(|p| p.id == "1").unwrap().extension.script_id, id);
    std::fs::write(&path, [0xff]).unwrap();
    h.command("script-import-file", &[file]);
    h.wait(|s| s.told("UTF-8"));
    h.fail("script-import-url", &["file:///invalid.js"]);
    assert_eq!(h.fixture.0.settings().unwrap().config_resources.scripts.len(), 3);
}

/// The rules without the hit counters the core keeps on each, which any
/// passing traffic moves.
fn without_hits(mut rules: serde_json::Value) -> serde_json::Value {
    for rule in rules.as_array_mut().unwrap() {
        rule.as_object_mut().unwrap().remove("extra");
    }
    rules
}

#[test]
#[ignore = "owned event core; module routing rules, validation and rollback"]
fn mitm_module_rules_reach_owned_core_and_failed_application_preserves_live_rules() {
    let h = Harness::with_mitm(true);
    h.tool("module-new", &[]);
    h.wait(|s| s.mitm_modules.editor.is_some());
    h.tool(
        "module-save",
        &[
            "",
            "#!name=Runtime\n#!arguments=Host:first.example\n[Rule]\nDOMAIN,{{{Host}}},REJECT",
        ],
    );
    let s = h.wait(|s| {
        (s.mitm_modules.modules.len() == 1 && s.mitm_modules.updating.is_empty())
            || !s.error_message.is_empty()
    });
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    let id = s.mitm_modules.modules[0].id.to_string();
    let live = || h.api.get(&["rules"]).unwrap()["rules"].clone();
    assert_eq!(live()[0]["payload"], "first.example");
    assert_eq!(live()[0]["proxy"], "REJECT");
    h.tool("module-argument", &[&id, "Host", "changed.example"]);
    let s = h.wait(|s| {
        s.mitm_modules.modules[0]
            .arguments
            .get("Host")
            .is_some_and(|v| v == "changed.example")
            || !s.error_message.is_empty()
    });
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(live()[0]["payload"], "changed.example");
    h.tool("module-enabled", &[&id, "false"]);
    h.wait(|s| !s.mitm_modules.modules[0].enabled || !s.error_message.is_empty());
    assert_eq!(live().as_array().unwrap().len(), 1);
    h.tool("module-enabled", &[&id, "true"]);
    h.wait(|s| s.mitm_modules.modules[0].enabled || !s.error_message.is_empty());
    let rules = || without_hits(live());
    let before_rules = rules();
    let before_file = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
    h.tool("module-edit", &[&id]);
    h.wait(|s| s.mitm_modules.editor.is_some());
    // Prevent preparation of the validation candidate, without corrupting the
    // module parser or weakening the existing core-validation path.
    let validation_path = h.fixture.0.dir.join(format!("edit-candidate-{}.yaml", std::process::id()));
    std::fs::create_dir(&validation_path).unwrap();
    h.tool(
        "module-save",
        &[&id, "#!name=Runtime\n[Rule]\nDOMAIN,saved-before-validation.example,REJECT"],
    );
    let s = h.wait(|s| !s.error_message.is_empty());
    assert!(
        s.error_message.contains("旧内核配置保留"),
        "{}",
        s.error_message
    );
    assert_eq!(rules(), before_rules);
    assert_eq!(
        std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
        before_file
    );
    assert!(crate::mitm::modules::Repository::new(&h.fixture.0.dir)
        .unwrap()
        .read(id.parse().unwrap())
        .unwrap()
        .contains("saved-before-validation.example"));
    std::fs::remove_dir(validation_path).unwrap();
    h.tx.send(Command::ClearError).unwrap();
    h.wait(|s| s.error_message.is_empty());
    h.tool("module-edit", &[&id]);
    h.wait(|s| s.mitm_modules.editor.is_some());
    h.tool(
        "module-save",
        &[
            &id,
            "#!name=Runtime\n[Rule]\nDOMAIN,repaired.example,REJECT",
        ],
    );
    let s = h.wait(|s| {
        s.mitm_modules.editor.is_none() && s.mitm_modules.updating.is_empty()
            || !s.error_message.is_empty()
    });
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(live()[0]["payload"], "repaired.example");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let old_rules = rules();
        let old_file = std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(h.fixture.0.dir.join("runtime.yaml"))
            .unwrap();
        h.tool("module-enabled", &[&id, "false"]);
        let s = h.wait(|s| !s.error_message.is_empty());
        assert!(
            s.error_message.contains("旧内核配置已恢复"),
            "{}",
            s.error_message
        );
        assert_eq!(rules(), old_rules);
        assert_eq!(
            std::fs::read(h.fixture.0.dir.join("runtime.yaml")).unwrap(),
            old_file
        );
        drop(lock);
        h.tx.send(Command::ClearError).unwrap();
        h.wait(|s| s.error_message.is_empty());
        h.tool("module-enabled", &[&id, "true"]);
        h.wait(|s| s.mitm_modules.modules[0].enabled);
    }
    h.tool("mitm", &["false", "", "false"]);
    let s = h.wait(|s| !s.settings.mitm.enable || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(live().as_array().unwrap().len(), 1);
    h.tool("mitm", &["true", "", "false"]);
    let s = h.wait(|s| s.settings.mitm.enable || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(live()[0]["payload"], "repaired.example");
    assert!(!h.fixture.0.dir.join("proxy-backup.json").exists());
}

/// The core's own record of a decrypted session's connection carries the
/// port, target and time its link is matched by, for an address and a name.
#[test]
#[ignore = "owned event core and a loopback origin; decrypted connections matched to their requests"]
fn decrypted_connections_are_matched_in_the_real_core() {
    use rustls::pki_types::{pem::PemObject, CertificateDer, ServerName};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let h = Harness::with_mitm_settings(crate::mitm::Mitm {
        enable: true,
        capture: true,
        skip_server_cert_verify: true,
        decrypt_untrusted: true,
        // Port 0 is any port to Concord, which decrypts a bare address on 443 only.
        hostname: if crate::concord_host::executable().is_some() {
            vec!["127.0.0.1:0".into(), "localhost:0".into()]
        } else {
            vec!["127.0.0.1".into(), "localhost".into()]
        },
        ..Default::default()
    });
    h.tx.send(Command::Navigate(3)).unwrap();
    let address = h.wait(|s| !s.mitm_address.is_empty()).mitm_address;
    let proxy = address.rsplit('/').next().unwrap().to_string();
    let ca = CertificateDer::from_pem_file(h.fixture.0.dir.join("mitm/ca.pem")).unwrap();
    for host in ["127.0.0.1", "localhost"] {
        // The origin takes the request and answers nothing: it stays in
        // progress while the connection is held and fails once it is let go.
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec![host.to_string()]).unwrap().self_signed(&key).unwrap();
        let tls = Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(vec![cert.der().clone()], rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()))
                .unwrap(),
        );
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = origin.local_addr().unwrap().port();
        let (release, held) = mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (socket, _) = origin.accept().unwrap();
            let mut session = rustls::StreamOwned::new(rustls::ServerConnection::new(tls).unwrap(), socket);
            let _ = session.read(&mut [0u8; 1024]);
            let _ = held.recv_timeout(Duration::from_secs(15));
        });
        let (proxy, ca) = (proxy.clone(), ca.clone());
        let client = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(proxy).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            socket.write_all(format!("CONNECT {host}:{port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0u8];
                socket.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let mut roots = rustls::RootCertStore::empty();
            roots.add(ca).unwrap();
            let config = rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
            let session = rustls::ClientConnection::new(Arc::new(config), ServerName::try_from(host).unwrap()).unwrap();
            let mut tls = rustls::StreamOwned::new(session, socket);
            tls.write_all(format!("GET /held HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            let mut answer = Vec::new();
            let _ = tls.read_to_end(&mut answer);
            String::from_utf8_lossy(&answer).into_owned()
        });
        // The log and its context are each sent once a change, so every
        // snapshot counts, busy or not.
        let mut trackers = Arc::new(Vec::new());
        let mut until = |done: &dyn Fn(&crate::mitm::MitmExchangeList) -> bool| {
            let started = Instant::now();
            loop {
                let s = h.rx.recv_timeout(Duration::from_secs(20)).unwrap();
                if let Some(log) = s.connection_log {
                    trackers = log;
                }
                if let Some(context) = s.connection_context {
                    let found = trackers.iter().find(|t| {
                        t.metadata["destinationPort"].to_string().trim_matches('"') == port.to_string()
                    });
                    if let Some(list) = found.and_then(|t| context.mitm.get(&t.id)) {
                        if done(list) {
                            assert_eq!(found.unwrap().metadata["mitm"], true);
                            return list.clone();
                        }
                    }
                }
                assert!(
                    started.elapsed() < Duration::from_secs(15),
                    "{host}: {:?}",
                    trackers.iter().map(|t| &t.metadata).collect::<Vec<_>>()
                );
            }
        };
        let open = until(&|l| l.exchanges.iter().any(|e| e.pending) && !l.closed);
        assert!(open.capturing && open.since.is_some());
        assert_eq!(open.exchanges.len(), 1);
        assert!(open.exchanges[0].url.ends_with("/held"), "{}", open.exchanges[0].url);
        release.send(()).unwrap();
        let settled = until(&|l| l.closed && l.exchanges.iter().all(|e| !e.pending));
        assert!(!settled.exchanges[0].error.is_empty());
        assert!(client.join().unwrap().contains("502"));
        server.join().unwrap();
    }
}

#[test]
#[ignore = "owned test core exposed as an external controller to a second client"]
fn mitm_module_rules_do_not_modify_an_attached_external_core() {
    let external = Harness::new();
    let rules = || without_hits(external.api.get(&["rules"]).unwrap()["rules"].clone());
    let before = rules();
    let fixture = Fixture::new();
    fixture
        .0
        .commit_profile(
            &Profile {
                id: "1".into(),
                ..Default::default()
            },
            b"proxies: []\nrules: ['MATCH,REJECT']",
            None,
        )
        .unwrap();
    let mut settings = external.fixture.0.settings().unwrap();
    settings.auto_run = Some(false);
    settings.event_core = false;
    settings.mitm.enable = true;
    fixture.0.save_settings(&settings).unwrap();
    let (tx, commands) = mpsc::channel();
    let (publish, rx) = mpsc::sync_channel(32);
    let quit = Arc::new(AtomicBool::new(false));
    let stop = quit.clone();
    let home = fixture.0.dir.clone();
    let connect = settings.clone();
    let thread = std::thread::spawn(move || {
        crate::worker::run(
            crate::store::Store { dir: home },
            settings,
            commands,
            publish,
            stop,
        )
    });
    let client = Harness {
        fixture,
        tx,
        rx,
        quit,
        thread: Some(thread),
        api: Api::new(&connect.endpoint, &connect.secret).unwrap(),
        saved: Cell::new(0),
        opened: Cell::new(0),
        view: Cell::new(0),
        done: Cell::new(0),
    };
    client.wait(|s| !s.owned_core);
    client.tx.send(Command::Connect(connect)).unwrap();
    let s = client.wait(|s| s.connected || !s.error_message.is_empty());
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert!(!s.owned_core);
    client.tool("module-new", &[]);
    client.wait(|s| s.mitm_modules.editor.is_some());
    client.tool(
        "module-save",
        &[
            "",
            "#!name=External safe\n[Rule]\nDOMAIN,external-unchanged.example,REJECT",
        ],
    );
    let s = client.wait(|s| {
        s.mitm_modules.modules.len() == 1 && s.mitm_modules.updating.is_empty()
            || !s.error_message.is_empty()
    });
    assert!(s.error_message.is_empty(), "{}", s.error_message);
    assert_eq!(rules(), before);
    assert!(!client.fixture.0.dir.join("runtime.yaml").exists());
    drop(client);
    assert!(external.api.get(&["version"]).is_ok());
}

#[test]
fn stored_profiles_merge_extend_modes_once_on_startup() {
    use crate::configuration::{migrate_extend_modes, Resources, Rule, Script};
    let f = Fixture::new();
    let resources = Resources {
        scripts: vec![Script { id: "s".into(), name: "s".into(), ..Default::default() }],
        rules: vec![Rule::parse("DOMAIN,global.invalid,REJECT").unwrap()],
        ..Default::default()
    };
    // Written by an older build: no `merged` key.
    let old: Vec<serde_json::Value> = [("1", "script", "s"), ("2", "standard", "s"), ("3", "script", "deleted")]
        .into_iter()
        .map(|(id, mode, script)| {
            let mut p = Profile { id: id.into(), name: id.into(), ..Default::default() };
            p.extension.mode = mode.into();
            p.extension.script_id = script.into();
            let mut v = serde_json::to_value(&p).unwrap();
            v["extension"].as_object_mut().unwrap().remove("merged");
            v
        })
        .collect();
    f.0.write("profiles.json", &serde_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(migrate_extend_modes(&f.0, &resources).unwrap(), 3);
    let p = f.0.profiles().unwrap();
    let global = &resources.rules[0].id;
    assert_eq!((p[0].extension.mode.as_str(), p[0].extension.script_id.as_str()), ("script", "s"));
    assert!(p[0].extension.disabled_global.contains(global));
    assert_eq!((p[1].extension.mode.as_str(), p[1].extension.script_id.as_str()), ("standard", ""));
    assert!(p[1].extension.disabled_global.is_empty());
    assert_eq!((p[2].extension.mode.as_str(), p[2].extension.script_id.as_str()), ("standard", ""));
    assert!(p.iter().all(|p| p.extension.merged));
    // A rule enabled again later stays enabled on the next start.
    f.0.update_proxy_state("1", |p| { p.extension.disabled_global.clear(); }).unwrap();
    assert_eq!(migrate_extend_modes(&f.0, &resources).unwrap(), 0);
    assert!(f.0.profiles().unwrap()[0].extension.disabled_global.is_empty());
}

#[test]
#[ignore = "owned event core; added rules sent to named custom exits"]
fn added_rules_reach_named_custom_exits_through_the_core() {
    let h = Harness::new();
    h.open("1");
    // A new exit named in its own field; DIRECT stands in for the target.
    let s = h.config("rule-save", &["profile", "", "DOMAIN,media.invalid,MATCH", "new:Media"]);
    let rule = s.configuration_profile.as_ref().unwrap().extension.rules[0].clone();
    assert!(rule.custom_exit);
    assert_eq!(rule.target, "Media");
    assert_eq!(s.configuration_exits.groups[0].0, "pick");
    assert_eq!(s.configuration_exits.fallback.as_deref(), Some("DIRECT"));
    // Default: no group of the name, so the last MATCH target.
    assert_eq!(h.runtime()["rules"][0], "DOMAIN,media.invalid,DIRECT");
    h.config("exit-target", &["Media", "pick"]);
    assert_eq!(h.runtime()["rules"][0], "DOMAIN,media.invalid,pick");
    h.config("exit-target", &["Media", ""]);
    assert!(h.wait(|s| s.configuration_profile.as_ref().is_some_and(|p| p.extension.exit_targets.is_empty())).error_message.is_empty());
    // The same exit from a module's page, for the profile in use.
    h.tx.send(Command::Navigate(20)).unwrap();
    let s = h.wait(|s| s.module_exits.is_some());
    let exits = s.module_exits.as_ref().unwrap();
    assert!(exits.context.groups.iter().any(|g| g.0 == "pick") && exits.targets.is_empty());
    h.tool("module-exit-target", &["Media", "pick", ""]);
    h.wait(|s| s.module_exits.as_ref().is_some_and(|e| e.targets.get("Media").is_some_and(|t| t == "pick")));
    assert_eq!(h.runtime()["rules"][0], "DOMAIN,media.invalid,pick");
    h.tool("module-exit-target", &["Media", "", ""]);
    h.wait(|s| s.module_exits.as_ref().is_some_and(|e| e.targets.is_empty()));
    assert_eq!(h.runtime()["rules"][0], "DOMAIN,media.invalid,DIRECT");
    h.open("1");
    // Editing keeps the rule on its exit; a known exit arrives as "exit".
    h.config("rule-save", &["profile", &rule.id, "DOMAIN,media.invalid,Media", "exit"]);
    for (flag, message) in [("new:", "名称不能为空"), ("new:a,b", "名称不能包含逗号或换行"), ("new:DIRECT", "名称当前已存在")] {
        let s = h.fail("rule-save", &["profile", "", "DOMAIN,x.invalid,MATCH", flag]);
        assert!(s.error_message.contains(message), "{}", s.error_message);
    }
}
