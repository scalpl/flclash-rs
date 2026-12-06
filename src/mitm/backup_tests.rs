use super::*;
use crate::{
    store::{Settings, Store},
    tools,
};

struct Fixture(Store);
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "flclash-mitm-backup-{}",
            crate::configuration::fresh_id()
        ));
        fs::create_dir_all(dir.join("profiles")).unwrap();
        Self(Store { dir })
    }
    fn repo(&self) -> Repository {
        Repository::new(&self.0.dir).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.dir.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("flclash-mitm-backup-")
        {
            let _ = fs::remove_dir_all(&self.0.dir);
        }
    }
}
fn fixture_modules(f: &Fixture) -> String {
    let mut repo = f.repo();
    repo.create(
        Module {
            id: 1,
            arguments: BTreeMap::from([("Enabled".into(), "false".into())]),
            ..Default::default()
        },
        "#!name=Local\n[MITM]\nhostname=local.example",
        BTreeMap::new(),
        false,
        false,
    )
    .unwrap();
    repo.attach(1, "response.bin", &[0, 255, 17]).unwrap();
    let cache = repo
        .store_resource(
            "https://example.invalid/script.js",
            b"REMOTE CACHE MUST NOT BE EXPORTED",
        )
        .unwrap();
    repo.create(
        Module {
            id: 2,
            url: Some("https://example.invalid/module".into()),
            ..Default::default()
        },
        "#!name=Remote\n[MITM]\nhostname=remote.example",
        BTreeMap::from([("https://example.invalid/script.js".into(), cache)]),
        false,
        false,
    )
    .unwrap();
    repo.set_enabled(1, false, false).unwrap();
    fs::write(f.0.dir.join("mitm/ca.key.dpapi"), b"CA PRIVATE MATERIAL").unwrap();
    repo.list().unwrap()[0].attachments()["response.bin"].clone()
}
fn names(path: &Path) -> BTreeSet<String> {
    fs::read_dir(path)
        .unwrap()
        .map(|r| r.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn archive_roundtrip_keeps_local_attachments_excludes_downloads_and_ca_and_updates_same_ids() {
    let source = Fixture::new();
    let target = Fixture::new();
    let attachment = fixture_modules(&source);
    target
        .repo()
        .create(
            Module {
                id: 1,
                ..Default::default()
            },
            "#!name=Existing\n[MITM]\nhostname=existing.example",
            BTreeMap::new(),
            false,
            false,
        )
        .unwrap();
    fs::write(target.0.dir.join("mitm/ca.key.dpapi"), b"LOCAL KEY").unwrap();
    let path = source.0.dir.join("backup.zip");
    tools::create_backup(&source.0, &Settings::default(), &path).unwrap();
    let mut zip = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(zip.len(), 1);
    let mut manifest = String::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(!manifest.contains("CA PRIVATE MATERIAL"));
    assert!(!manifest.contains("REMOTE CACHE MUST NOT BE EXPORTED"));
    let value: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(
        value["mitm_modules"]["bodies"].as_object().unwrap().len(),
        1
    );
    let mut settings = Settings::default();
    tools::restore_backup(&target.0, &mut settings, &path).unwrap();
    // RestoreStrategy.compatible (insertOnConflictUpdate): the backup's
    // module 1 updates this device's module 1 in place.
    let rows = target.repo().list().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "Local");
    let local = rows.iter().find(|r| r.name == "Local").unwrap();
    assert_eq!(local.id, 1);
    assert!(!target.repo().read(1).unwrap().contains("existing.example"));
    assert!(!local.enabled);
    assert_eq!(local.arguments["Enabled"], "false");
    assert!(target
        .repo()
        .read(local.id)
        .unwrap()
        .contains("local.example"));
    assert_eq!(
        fs::read(target.0.dir.join("mitm/resources").join(attachment)).unwrap(),
        [0, 255, 17]
    );
    let remote = rows.iter().find(|r| r.name == "Remote").unwrap();
    assert!(target.repo().read(remote.id).is_err());
    assert!(remote.resources.values().all(|name| !target
        .0
        .dir
        .join("mitm/resources")
        .join(name)
        .exists()));
    assert_eq!(
        fs::read(target.0.dir.join("mitm/ca.key.dpapi")).unwrap(),
        b"LOCAL KEY"
    );
    let ids: Vec<_> = rows.iter().map(|r| r.id).collect();
    tools::restore_backup(&target.0, &mut settings, &path).unwrap();
    let again: Vec<_> = target.repo().list().unwrap().iter().map(|r| r.id).collect();
    assert_eq!(again, ids, "restoring the same backup again updates, not copies");
    assert_eq!(names(&target.0.dir.join("mitm/resources")).len(), 1);
}

#[test]
fn restore_global_commit_failure_rolls_back_module_files_index_and_existing_resources() {
    let source = Fixture::new();
    let target = Fixture::new();
    fixture_modules(&source);
    target
        .repo()
        .create(
            Module {
                id: 3,
                ..Default::default()
            },
            "[MITM]\nhostname=keep.example",
            BTreeMap::new(),
            false,
            false,
        )
        .unwrap();
    let old_index = fs::read(target.0.dir.join("mitm/modules.json")).unwrap();
    let keep = target.repo().store_resource("keep.bin", b"keep").unwrap();
    let path = source.0.dir.join("backup.zip");
    tools::create_backup(&source.0, &Settings::default(), &path).unwrap();
    // Fail settings commit, after module files and index have been installed.
    fs::create_dir(target.0.dir.join("settings.json")).unwrap();
    let mut settings = Settings::default();
    assert!(tools::restore_backup(&target.0, &mut settings, &path).is_err());
    assert_eq!(
        fs::read(target.0.dir.join("mitm/modules.json")).unwrap(),
        old_index
    );
    assert_eq!(
        names(&target.0.dir.join("mitm/modules")),
        BTreeSet::from(["3.txt".into()])
    );
    assert_eq!(
        names(&target.0.dir.join("mitm/resources")),
        BTreeSet::from([keep])
    );
    assert!(target.0.profiles().unwrap().is_empty());
}

#[test]
fn restore_rejects_bad_hash_paths_duplicates_and_remote_bodies_before_install() {
    let f = Fixture::new();
    fixture_modules(&f);
    let saved = capture(&f.0.dir, 32 << 20).unwrap().unwrap();
    let encoded = serde_json::to_value(&saved).unwrap();
    for kind in 0..5 {
        let mut bad: Saved = serde_json::from_value(encoded.clone()).unwrap();
        match kind {
            0 => {
                let row = bad.modules[0].clone();
                bad.modules.push(row);
            }
            1 => {
                bad.modules[0]
                    .resources
                    .insert("response.bin".into(), "../ca.key.dpapi".into());
            }
            2 => {
                bad.attachments.values_mut().next().unwrap().push('!');
            }
            3 => {
                *bad.attachments.values_mut().next().unwrap() = base64::encode(b"changed");
            }
            _ => {
                bad.bodies.insert("2".into(), "remote body".into());
            }
        }
        let target = Fixture::new();
        assert!(bad.install(&target.0.dir, false).is_err());
        assert!(!target.0.dir.join("mitm").exists());
    }
}

#[test]
fn missing_local_files_and_small_budget_follow_archive_policy() {
    let f = Fixture::new();
    let attachment = fixture_modules(&f);
    assert!(capture(&f.0.dir, 2).is_err());
    fs::remove_file(f.0.dir.join("mitm/modules/1.txt")).unwrap();
    fs::remove_file(f.0.dir.join("mitm/resources").join(attachment)).unwrap();
    let saved = capture(&f.0.dir, 32 << 20).unwrap().unwrap();
    assert_eq!(saved.modules.len(), 2);
    assert!(saved.bodies.is_empty());
    assert!(saved.attachments.is_empty());
    assert!(capture(&Fixture::new().0.dir, 32 << 20).unwrap().is_none());
}

#[test]
fn uncommitted_restore_removes_new_index_and_preserves_identical_existing_attachment() {
    let source = Fixture::new();
    let target = Fixture::new();
    let attachment = fixture_modules(&source);
    let saved = capture(&source.0.dir, 32 << 20).unwrap().unwrap();
    target
        .repo()
        .store_resource("response.bin", &[0, 255, 17])
        .unwrap();
    {
        let _guard = saved.install(&target.0.dir, false).unwrap();
        assert_eq!(target.repo().list().unwrap().len(), 2);
    }
    assert!(!target.0.dir.join("mitm/modules.json").exists());
    assert!(names(&target.0.dir.join("mitm/modules")).is_empty());
    assert_eq!(
        names(&target.0.dir.join("mitm/resources")),
        BTreeSet::from([attachment])
    );
    // Index creation may itself fail before a new index exists. File rollback
    // must still run when there is no previous index to restore.
    let missing_index = Fixture::new();
    let guard = saved.install(&missing_index.0.dir, false).unwrap();
    fs::remove_file(missing_index.0.dir.join("mitm/modules.json")).unwrap();
    drop(guard);
    assert!(names(&missing_index.0.dir.join("mitm/modules")).is_empty());
    assert!(names(&missing_index.0.dir.join("mitm/resources")).is_empty());
}

#[test]
fn restored_remote_source_downloads_after_mitm_enabled_with_auto_update_off() {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::{Duration, Instant},
    };
    let source = Fixture::new();
    let target = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/module", listener.local_addr().unwrap());
    source
        .repo()
        .create(
            Module {
                id: 4,
                url: Some(url),
                ..Default::default()
            },
            "[MITM]\nhostname=old.example",
            BTreeMap::new(),
            false,
            false,
        )
        .unwrap();
    let saved = capture(&source.0.dir, 32 << 20).unwrap().unwrap();
    saved.install(&target.0.dir, false).unwrap().commit();
    let server = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = BufReader::new(socket);
        loop {
            let mut line = String::new();
            socket.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            assert!(!line.is_empty());
        }
        let body = "#!name=Recovered\n[MITM]\nhostname=recovered.example";
        write!(
            socket.get_mut(),
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        socket
            .get_mut()
            .shutdown(std::net::Shutdown::Write)
            .unwrap();
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).unwrap();
    });
    let mut manager = super::super::manager::Manager::new(target.0.dir.clone());
    manager.command("module-list", &[]).unwrap();
    assert_eq!(manager.view().modules.len(), 1);
    manager
        .tick(None, false, &serde_yaml::Value::Null, 0)
        .unwrap();
    assert!(manager.view().updating.is_empty());
    manager.request_scan();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        manager
            .tick(
                None,
                true,
                &serde_yaml::from_str("geo-auto-update: false").unwrap(),
                1,
            )
            .unwrap();
        if manager.view().modules[0].name == "Recovered" {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(target
        .repo()
        .read(manager.view().modules[0].id)
        .unwrap()
        .contains("recovered.example"));
    server.join().unwrap();
}
