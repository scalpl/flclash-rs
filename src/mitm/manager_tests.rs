use super::manager::*;
use super::modules::Repository;

#[test]
fn exchange_rule_attachments_join_only_after_save_and_generated_drafts_are_dirty() {
    let f = Fixture::new();
    let mut m = f.manager();
    let e: super::MitmExchange = serde_json::from_value(serde_json::json!({"id":1,"start":"","method":"GET","url":"https://example.invalid/reply.bin","status":201,"response-size":3})).unwrap();
    let body = super::MitmBody {
        data: super::base64::encode(&[0, 255, 4]),
        ..Default::default()
    };
    assert!(m
        .rule(None, "map-local", &e, Some(&body))
        .unwrap()
        .is_none());
    let editor = m.view().editor.as_ref().unwrap().clone();
    assert!(editor.modified);
    assert!(editor.text.contains("data=reply.bin"));
    assert!(m.view().modules.is_empty());
    assert_eq!(
        std::fs::read_dir(f.0.join("mitm/resources"))
            .unwrap()
            .count(),
        0
    );
    assert!(m.rule(None, "reject", &e, None).is_err());
    command(&mut m, "module-cancel-edit", &[]);
    assert_eq!(
        std::fs::read_dir(f.0.join("mitm/resources"))
            .unwrap()
            .count(),
        0
    );
    m.rule(None, "map-local", &e, Some(&body)).unwrap();
    let text = m.view().editor.as_ref().unwrap().text.clone();
    command(&mut m, "module-save", &["", &text]);
    wait(&mut m).unwrap();
    let row = m.view().modules[0].clone();
    let cached = &row.attachments()["reply.bin"];
    assert_eq!(
        std::fs::read(f.0.join("mitm/resources").join(cached)).unwrap(),
        [0, 255, 4]
    );
    assert!(Repository::new(&f.0)
        .unwrap()
        .read(row.id)
        .unwrap()
        .contains("[Map Local]"));
    m.rule(Some(row.id), "map-local", &e, Some(&body)).unwrap();
    assert!(m
        .view()
        .editor
        .as_ref()
        .unwrap()
        .text
        .contains("reply-2.bin"));
    let original = Repository::new(&f.0).unwrap().read(row.id).unwrap();
    command(&mut m, "module-cancel-edit", &[]);
    assert_eq!(
        Repository::new(&f.0).unwrap().read(row.id).unwrap(),
        original
    );
}

#[test]
fn stash_rule_is_copied_and_late_attachment_changes_do_not_get_overwritten() {
    use super::modules::Module;
    let f = Fixture::new();
    let mut repo = Repository::new(&f.0).unwrap();
    repo.create(
        Module {
            id: 1,
            name: "Stash".into(),
            ..Default::default()
        },
        "http:\n  mitm: ['*.example.invalid']\n",
        BTreeMap::new(),
        false,
        false,
    )
    .unwrap();
    let mut m = f.manager();
    let e: super::MitmExchange = serde_json::from_value(serde_json::json!({"id":1,"start":"","url":"https://example.invalid/reply.bin","status":200,"response-size":3})).unwrap();
    let copied = m.rule(Some(1), "reject", &e, None).unwrap().unwrap();
    assert!(copied.ends_with(" reject"));
    assert!(m.view().editor.is_none());
    repo.create(
        Module {
            id: 2,
            ..Default::default()
        },
        "[MITM]\nhostname=example.invalid",
        BTreeMap::new(),
        false,
        false,
    )
    .unwrap();
    let body = super::MitmBody {
        data: super::base64::encode(b"old"),
        ..Default::default()
    };
    m.rule(Some(2), "map-local", &e, Some(&body)).unwrap();
    repo.attach(2, "reply.bin", b"newer").unwrap();
    let draft = m.view().editor.as_ref().unwrap().text.clone();
    command(&mut m, "module-save", &["2", &draft]);
    assert!(wait(&mut m).is_err());
    assert!(m.view().editor.is_some());
    let name = repo
        .list()
        .unwrap()
        .into_iter()
        .find(|m| m.id == 2)
        .unwrap()
        .attachments()["reply.bin"]
        .clone();
    assert_eq!(
        std::fs::read(f.0.join("mitm/resources").join(name)).unwrap(),
        b"newer"
    );
}
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "flclash-mitm-manager-{}",
            crate::configuration::fresh_id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn manager(&self) -> Manager {
        Manager::new(self.0.clone())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("flclash-mitm-manager-")
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
fn command(m: &mut Manager, action: &str, args: &[&str]) {
    m.command(
        action,
        &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    )
    .unwrap();
}
fn wait(m: &mut Manager) -> anyhow::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        m.tick(None, false, &serde_yaml::Value::Null, 0)?;
        if m.view().updating.is_empty() {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "module worker stalled");
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn local_module_editor_persists_and_stale_save_keeps_newer_source() {
    let f = Fixture::new();
    let mut m = f.manager();
    command(&mut m, "module-new", &[]);
    command(
        &mut m,
        "module-save",
        &["", "#!name=Local\n[MITM]\nhostname=x.example"],
    );
    wait(&mut m).unwrap();
    assert!(m.view().editor.is_none());
    assert_eq!(m.view().modules[0].name, "Local");
    let id = m.view().modules[0].id.to_string();
    command(&mut m, "module-edit", &[&id]);
    let file = f.0.join("mitm/modules").join(format!("{id}.txt"));
    std::fs::write(&file, "[MITM]\nhostname=newer.example").unwrap();
    command(
        &mut m,
        "module-save",
        &[&id, "[MITM]\nhostname=stale.example"],
    );
    assert!(wait(&mut m).unwrap_err().to_string().contains("正文已变化"));
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("newer.example"));
    assert!(m.view().editor.is_some());
}

#[test]
fn restore_waits_for_module_jobs_and_unfinished_user_actions() {
    let f = Fixture::new();
    let mut m = f.manager();
    assert!(m.ensure_restore_idle().is_ok());
    command(&mut m, "module-new", &[]);
    assert!(m.ensure_restore_idle().is_err());
    command(&mut m, "module-cancel-edit", &[]);
    assert!(m.ensure_restore_idle().is_ok());
    command(
        &mut m,
        "module-import-url",
        &["https://example.invalid/module"],
    );
    assert!(m.ensure_restore_idle().is_err());
    // The job remains queued; this test never contacts the network.
    assert_eq!(m.view().updating.len(), 1);
}
#[test]
fn script_offer_cancel_and_changed_scope_require_fresh_confirmation() {
    let f = Fixture::new();
    let mut m = f.manager();
    command(&mut m, "module-new", &[]);
    command(
        &mut m,
        "module-save",
        &["", "[Script]\ntask = type=generic,script-path=a.js"],
    );
    wait(&mut m).unwrap();
    let id = m.view().modules[0].id.to_string();
    assert!(!m.view().modules[0].enabled);
    assert!(m.view().consent.is_some());
    command(&mut m, "module-consent-cancel", &[]);
    assert!(!m.view().modules[0].enabled);
    command(&mut m, "module-enabled", &[&id, "true"]);
    let nonce = m.view().consent.as_ref().unwrap().sequence.to_string();
    Repository::new(&f.0)
        .unwrap()
        .attach(id.parse().unwrap(), "a.js", b"fixture")
        .unwrap();
    assert!(m
        .command("module-consent-accept", &[id.clone(), nonce])
        .unwrap_err()
        .to_string()
        .contains("重新确认"));
    let nonce = m.view().consent.as_ref().unwrap().sequence.to_string();
    command(&mut m, "module-consent-accept", &[&id, &nonce]);
    assert!(m.view().modules[0].enabled);
}
#[test]
fn deleted_module_download_cannot_restore_deleted_row() {
    let f = Fixture::new();
    let mut m = f.manager();
    command(&mut m, "module-new", &[]);
    command(&mut m, "module-save", &["", "[MITM]\nhostname=example.com"]);
    wait(&mut m).unwrap();
    let id = m.view().modules[0].id.to_string();
    command(&mut m, "module-update", &[&id]);
    m.tick(None, false, &serde_yaml::Value::Null, 0).unwrap();
    command(&mut m, "module-delete", &[&id]);
    assert!(wait(&mut m).is_err());
    assert!(m.view().modules.is_empty());
    assert!(!f.0.join(format!("mitm/modules/{id}.txt")).exists());
}
#[test]
fn install_link_import_runs_off_worker_and_keeps_unrelated_editor_open() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc,
    };
    let f = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (accepted, ready) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (done, received) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut byte = [0];
        while !bytes.ends_with(b"\r\n\r\n") {
            socket.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
        }
        accepted.send(()).unwrap();
        resume.recv_timeout(Duration::from_secs(5)).unwrap();
        let body = "#!name=Remote\n[MITM]\nhostname = remote.example";
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        socket.flush().unwrap();
        received.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    let mut m = f.manager();
    let url = format!("http://{address}/module.sgmodule");
    let link = format!(
        "surge:///install-module?{}",
        url::form_urlencoded::Serializer::new(String::new())
            .append_pair("url", &url)
            .finish()
    );
    let start = Instant::now();
    command(&mut m, "module-import-url", &[&link]);
    m.tick(None, false, &serde_yaml::Value::Null, 0).unwrap();
    assert!(start.elapsed() < Duration::from_millis(400));
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    command(&mut m, "module-new", &[]);
    assert!(m.view().editor.is_some());
    release.send(()).unwrap();
    wait(&mut m).unwrap();
    done.send(()).unwrap();
    server.join().unwrap();
    assert_eq!(m.view().modules[0].name, "Remote");
    assert!(m.command("module-import-url", &[url]).is_err());
    assert!(m.view().editor.is_some());
    // Resource-only completion extends current maps rather than replacing them.
    let mut repo = Repository::new(&f.0).unwrap();
    let row = repo.list().unwrap()[0].clone();
    repo.extend_resources(&row, &BTreeMap::new()).unwrap();
    assert_eq!(repo.list().unwrap()[0].name, "Remote");
}

#[test]
fn worker_module_actions_work_without_a_connected_core() {
    use crate::worker::{Command, Snapshot};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    };
    struct Running {
        tx: mpsc::Sender<Command>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for Running {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = self.tx.send(Command::Shutdown);
            if let Some(thread) = self.thread.take() {
                thread.join().unwrap();
            }
        }
    }
    let f = Fixture::new();
    let (tx, commands) = mpsc::channel();
    let (publish, rx) = mpsc::sync_channel(32);
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let dir = f.0.clone();
    let thread = std::thread::spawn(move || {
        crate::worker::run(
            crate::store::Store { dir },
            crate::store::Settings::default(),
            commands,
            publish,
            done,
        )
    });
    let running = Running {
        tx,
        stop,
        thread: Some(thread),
    };
    let until = |test: &dyn Fn(&Snapshot) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let snapshot = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(
                snapshot.error_message.is_empty(),
                "{}",
                snapshot.error_message
            );
            if test(&snapshot) {
                break snapshot;
            }
            assert!(Instant::now() < deadline, "worker module operation stalled");
        }
    };
    until(&|s| !s.busy);
    running
        .tx
        .send(Command::Tool(
            "mitm-copy-link".into(),
            vec!["https://example.invalid/retired?token=fixture-only".into()],
        ))
        .unwrap();
    let copied = until(&|s| s.clipboard_revision > 0);
    assert_eq!(
        copied.clipboard_text,
        "https://example.invalid/retired?token=fixture-only"
    );
    assert!(!copied.connected);
    running.tx.send(Command::Navigate(20)).unwrap();
    until(&|s| s.mitm_modules.revision > 0);
    running
        .tx
        .send(Command::Tool("module-new".into(), vec![]))
        .unwrap();
    until(&|s| s.mitm_modules.editor.is_some());
    running
        .tx
        .send(Command::Tool(
            "module-save".into(),
            vec![
                "".into(),
                "#!name=worker fixture\n[MITM]\nhostname=worker.example".into(),
            ],
        ))
        .unwrap();
    let saved = until(&|s| s.mitm_modules.modules.len() == 1);
    let module = &saved.mitm_modules.modules[0];
    assert_eq!(module.name, "worker fixture");
    assert!(!saved.busy);
    assert!(!saved.connected);
    running
        .tx
        .send(Command::Tool(
            "module-open".into(),
            vec![module.id.to_string()],
        ))
        .unwrap();
    let detail = until(&|s| s.mitm_modules.selected.is_some());
    // Read by Concord when it is the core in use, its hosts one a row.
    let content = detail.mitm_modules.content.as_ref().unwrap();
    let hosts = match &content.core {
        Some(core) => core.lists[0].1.iter().map(|l| l.text.clone()).collect(),
        None => content.mitm.hostname.clone(),
    };
    assert_eq!(hosts, ["worker.example"]);
}

#[test]
fn missing_remote_source_is_ignored_until_background_repair_even_with_auto_update_off() {
    use super::modules::Module;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc,
    };
    let f = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let mut repo = Repository::new(&f.0).unwrap();
    repo.create(
        Module {
            id: 9,
            name: "remote fixture".into(),
            url: Some(format!("http://{address}/module")),
            ..Default::default()
        },
        "[MITM]\nhostname=old.example",
        BTreeMap::new(),
        false,
        false,
    )
    .unwrap();
    std::fs::remove_file(f.0.join("mitm/modules/9.txt")).unwrap();
    assert_eq!(
        repo.compiled(&["-user.example".into()]).unwrap().0.hostname,
        ["-user.example"]
    );
    let mut m = f.manager();
    command(&mut m, "module-open", &["9"]);
    assert!(m.view().selected.is_some());
    assert!(m.view().content.is_none());
    m.tick(None, false, &serde_yaml::Value::Null, 0).unwrap();
    assert!(m.view().updating.is_empty());
    let (ack, done) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut input = Vec::new();
        let mut byte = [0];
        while !input.ends_with(b"\r\n\r\n") {
            socket.read_exact(&mut byte).unwrap();
            input.push(byte[0]);
        }
        let text = "[MITM]\nhostname=restored.example";
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        )
        .unwrap();
        socket.flush().unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    m.request_scan();
    m.tick(None, true, &serde_yaml::Value::Null, 0).unwrap();
    assert!(!m.view().updating.is_empty());
    wait(&mut m).unwrap();
    ack.send(()).unwrap();
    server.join().unwrap();
    assert_eq!(
        m.view().content.as_ref().unwrap().mitm.hostname,
        ["restored.example"]
    );
    assert_eq!(
        repo.compiled(&["-user.example".into()]).unwrap().0.hostname,
        ["-user.example", "restored.example"]
    );
}

#[test]
fn file_import_arguments_attachments_sorting_and_removal_are_real_repository_actions() {
    let f = Fixture::new();
    let mut m = f.manager();
    let path = f.0.join("source.sgmodule");
    std::fs::write(&path,"#!name=File module\n#!arguments=Region:JP,Flag:true\n[MITM]\nhostname=api.{{{Region}}}.example\n[Map Local]\n^https://example/api data=reply.json").unwrap();
    command(&mut m, "module-import-file", &[path.to_str().unwrap()]);
    wait(&mut m).unwrap();
    let id = m.view().modules[0].id.to_string();
    command(&mut m, "module-open", &[&id]);
    assert!(m.view().content.as_ref().unwrap().mitm.map_local.is_empty());
    let attachment = f.0.join("reply.json");
    std::fs::write(&attachment, b"{}").unwrap();
    command(
        &mut m,
        "module-attach",
        &[&id, attachment.to_str().unwrap()],
    );
    assert_eq!(m.view().content.as_ref().unwrap().mitm.map_local.len(), 1);
    let cached = m.view().selected.as_ref().unwrap().resources["reply.json"].clone();
    command(&mut m, "module-argument", &[&id, "Region", "SG"]);
    assert_eq!(
        m.view().content.as_ref().unwrap().mitm.hostname,
        ["api.SG.example"]
    );
    command(&mut m, "module-new", &[]);
    command(
        &mut m,
        "module-save",
        &["", "#!name=Second\n[MITM]\nhostname=second.example"],
    );
    wait(&mut m).unwrap();
    assert_eq!(m.view().modules[0].name, "Second");
    let other = m.view().modules[0].id.to_string();
    command(&mut m, "module-move", &[&id, "0"]);
    assert_eq!(m.view().modules[0].name, "File module");
    command(&mut m, "module-detach", &[&id, "reply.json"]);
    assert!(!f.0.join("mitm/resources").join(cached).exists());
    assert!(m.view().selected.as_ref().unwrap().resources.is_empty());
    command(&mut m, "module-delete", &[&other]);
    assert_eq!(m.view().modules.len(), 1);
    assert!(m.view().modules[0].id.to_string() == id);
}
#[test]
fn review_asks_about_the_next_module_awaiting_an_answer() {
    let f = Fixture::new();
    let mut m = f.manager();
    command(&mut m, "module-new", &[]);
    command(&mut m, "module-save", &["", "[Rule]\nDOMAIN,a.example,REJECT"]);
    wait(&mut m).unwrap();
    assert!(m.view().modules[0].enabled && m.view().consent.is_none());
    // A background update brings network changes to a module never agreed to.
    let row = m.view().modules[0].clone();
    Repository::new(&f.0).unwrap().update(&row, "[Rule]\nDOMAIN,a.example,REJECT\n[Host]\na.example = 0.0.0.0", Default::default(), false).unwrap();
    command(&mut m, "module-review", &[]);
    let consent = m.view().consent.clone().expect("the card's 查看 asks");
    assert_eq!(consent.title, "启用此模块？");
    assert!(consent.message.contains("Hosts: a.example → 0.0.0.0"), "{}", consent.message);
    let id = row.id.to_string();
    command(&mut m, "module-consent-accept", &[&id, &consent.sequence.to_string()]);
    assert!(m.view().modules[0].enabled);
    assert_eq!(m.view().modules[0].accepted, Some(true));
    assert!(m.awaiting().is_empty());
}
#[test]
fn network_changes_name_later_modules_and_the_users_settings() {
    let f = Fixture::new();
    std::fs::write(f.0.join("overrides.yaml"), "hosts:\n  a.example: 9.9.9.9\n").unwrap();
    let mut m = f.manager();
    let add = |m: &mut Manager, text: &str| {
        command(m, "module-new", &[]);
        command(m, "module-save", &["", text]);
        wait(m).unwrap();
        let consent = m.view().consent.clone().expect("network changes ask");
        let id = m.view().modules[0].id.to_string();
        command(m, "module-consent-accept", &[&id, &consent.sequence.to_string()]);
        consent
    };
    let first = add(&mut m, "#!name=First\n[Host]\na.example = 0.0.0.0\nb.example = 1.1.1.1");
    assert!(first.message.contains("Hosts: a.example → 0.0.0.0\n  会盖过你的设置"), "{}", first.message);
    // A new module goes first, so First comes after it and replaces b.
    add(&mut m, "#!name=Second\n[Host]\nb.example = 2.2.2.2");
    let second = m.view().modules[0].id.to_string();
    command(&mut m, "module-open", &[&second]);
    assert_eq!(m.view().network, [("Hosts".to_string(), "b.example → 2.2.2.2\n已被模块 First 覆盖".to_string())]);
    let first_id = m.view().modules[1].id.to_string();
    command(&mut m, "module-open", &[&first_id]);
    assert_eq!(m.view().network[0].1, "a.example → 0.0.0.0\n会盖过你的设置");
    assert_eq!(m.view().network[1].1, "b.example → 1.1.1.1");
    assert_eq!(
        m.view().takeover.hosts,
        [("b.example".to_string(), "First".to_string()), ("a.example".to_string(), "First".to_string())]
    );
}
