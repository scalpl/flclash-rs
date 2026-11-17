use super::manager::*;
use super::modules::Repository;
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
fn install_link_import_runs_off_worker_and_keeps_latest_arguments() {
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
