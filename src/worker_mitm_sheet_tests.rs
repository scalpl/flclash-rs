//! No proxy/core/socket is started: missing records still complete a sheet load.
use super::*;

struct Session {
    commands: mpsc::Sender<Command>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

#[test]
fn missing_exchange_replaces_selection_without_stale_fields_or_capabilities() {
    let fixture = crate::profile_ops::tests::Fixture::new();
    let home = fixture.0.dir.clone();
    let (commands, receive) = mpsc::channel();
    let (publish, snapshots) = mpsc::sync_channel(8);
    let thread = std::thread::spawn(move || {
        run(
            Store { dir: home },
            Settings {
                auto_run: Some(false),
                ..Default::default()
            },
            receive,
            publish,
            Arc::new(AtomicBool::new(false)),
        )
    });
    let session = Session {
        commands,
        thread: Some(thread),
    };
    let initial = snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(!initial.connected && !initial.owned_core);
    for (id, url) in [
        ("41", "https://example.invalid/old"),
        ("42", "https://example.invalid/new"),
    ] {
        session
            .commands
            .send(Command::Tool(
                "mitm-exchange".into(),
                vec![id.into(), url.into()],
            ))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = snapshots.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(Instant::now() < deadline);
            if state.mitm_detail_id != id {
                continue;
            }
            assert!(state.error_message.is_empty(), "{}", state.error_message);
            assert!(!state.mitm_detail_exists);
            assert!(state.mitm_detail.contains("已清除"));
            assert!(state.mitm_detail_request.is_empty());
            assert!(state.mitm_detail_response.is_empty());
            assert!(!state.mitm_detail_request_body);
            assert_eq!(state.mitm_menu.url, url);
            assert!(
                !state.mitm_menu.response && !state.mitm_menu.body && !state.mitm_menu.map_local
            );
            break;
        }
    }
}
