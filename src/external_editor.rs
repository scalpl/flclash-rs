//! Not in upstream (user-approved 2026-12-06, in place of porting
//! `lib/pages/editor.dart`'s code_forge editor): an editor page can hand its
//! draft to another program. The draft is written under `<data>/editing/`,
//! opened with the chosen program (or the system's default), and every save
//! there is read back into the page's draft. Saving still happens in this
//! program, through the page's own validation and rollback.
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

/// The same bound as an uploaded profile file.
const LIMIT: u64 = 4 * 1024 * 1024;
/// Drafts watched at once; opening another drops the oldest.
const SESSIONS: usize = 8;
const POLL: Duration = Duration::from_millis(400);

type Notify = Arc<dyn Fn(String, String) + Send + Sync>;

struct Session {
    key: String,
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
}

#[derive(Default)]
struct State {
    sessions: Vec<Session>,
    notify: Option<Notify>,
    polling: bool,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

pub fn dir(data: &Path) -> PathBuf {
    data.join("editing")
}

/// Drafts left by an earlier run hold profile text; nothing reads them again.
pub fn clear(data: &Path) {
    let _ = std::fs::remove_dir_all(dir(data));
}

/// `notify(key, text)` runs on the watcher thread for each save.
pub fn install(notify: impl Fn(String, String) + Send + Sync + 'static) {
    state().lock().unwrap().notify = Some(Arc::new(notify));
}

fn file_name(key: &str, extension: &str) -> String {
    let stem: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .take(64)
        .collect();
    format!("{stem}.{extension}")
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub fn read(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        bail!("外部编辑器保存的文件超过 4 MiB");
    }
    let text = String::from_utf8(bytes).context("外部编辑器保存的文件不是 UTF-8 文本")?;
    // Notepad and others may add a byte-order mark.
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

/// Writes the draft and starts watching it; the program is launched by
/// [`launch`] so tests can watch without opening anything.
pub fn start(data: &Path, key: &str, extension: &str, text: &str) -> Result<PathBuf> {
    let folder = dir(data);
    std::fs::create_dir_all(&folder).context("无法创建外部编辑目录")?;
    let path = folder.join(file_name(key, extension));
    std::fs::write(&path, text).context("无法写入外部编辑文件")?;
    let mut state = state().lock().unwrap();
    state.sessions.retain(|s| s.key != key);
    if state.sessions.len() >= SESSIONS {
        state.sessions.remove(0);
    }
    state.sessions.push(Session {
        key: key.into(),
        path: path.clone(),
        stamp: stamp(&path),
    });
    if !state.polling {
        state.polling = true;
        std::thread::Builder::new()
            .name("external-editor".into())
            .spawn(poll)
            .context("无法监视外部编辑文件")?;
    }
    Ok(path)
}

/// Stops watching a page's draft once the page closes.
pub fn stop(key: &str) {
    state().lock().unwrap().sessions.retain(|s| s.key != key);
}

pub fn launch(editor: &str, path: &Path) -> Result<()> {
    let editor = editor.trim();
    if editor.is_empty() {
        return crate::platform::open_with_default(path);
    }
    std::process::Command::new(editor)
        .arg(path)
        .spawn()
        .with_context(|| format!("无法启动外部编辑器 {editor}"))?;
    Ok(())
}

fn poll() {
    loop {
        std::thread::sleep(POLL);
        let mut changed = Vec::new();
        let notify = {
            let mut state = state().lock().unwrap();
            for session in &mut state.sessions {
                let now = stamp(&session.path);
                if now.is_some() && now != session.stamp {
                    session.stamp = now;
                    changed.push((session.key.clone(), session.path.clone()));
                }
            }
            state.notify.clone()
        };
        let Some(notify) = notify else { continue };
        for (key, path) in changed {
            // An editor may still be writing; a partial read is followed by
            // the next change, and an unreadable file keeps the old draft.
            if let Ok(text) = read(&path) {
                notify(key, text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_in_the_other_program_come_back_and_stop_after_closing() {
        let data = std::env::temp_dir().join(format!("flclash-external-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        install(move |key, text| {
            let _ = tx.lock().unwrap().send((key, text));
        });
        let path = start(&data, "profile-file:1", "yaml", "proxies: []\n").unwrap();
        assert_eq!(path.file_name().unwrap(), "profile-file-1.yaml");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "proxies: []\n");
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(&path, "\u{feff}mode: global\n").unwrap();
        let (key, text) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((key.as_str(), text.as_str()), ("profile-file:1", "mode: global\n"));
        stop("profile-file:1");
        std::fs::write(&path, "mode: direct\n").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(1200)).is_err());
        std::fs::write(&path, vec![b'a'; LIMIT as usize + 1]).unwrap();
        assert!(read(&path).is_err());
        clear(&data);
        assert!(!dir(&data).exists());
        let _ = std::fs::remove_dir_all(&data);
    }
}
