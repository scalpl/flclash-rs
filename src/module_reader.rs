//! Which Concord core reads the MITM modules (`mitm/reader.rs`): the running
//! one, else a short-lived one of our own, as upstream's always-running core
//! answers `mitm.readModule`.
use crate::{concord_host::OneShot, event_core::Client, mitm::reader};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the short-lived core outlives its last read.
const IDLE: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Cores {
    running: Mutex<Option<Client>>,
    own: Mutex<Option<(OneShot, Instant)>>,
}

impl Cores {
    fn ask(&self, home: &Path, method: &str, params: Value) -> Result<Value> {
        let running = self.running.lock().ok().and_then(|core| core.clone());
        if let Some(core) = running {
            match core.call_checked(method, params.clone()) {
                // It just stopped: the short-lived one reads instead.
                Err(error) if error.code == crate::event_core::CallError::IPC_ERROR => {}
                reply => return reply.map_err(|e| anyhow::anyhow!(e.message)),
            }
        }
        let mut own = self.own.lock().map_err(|_| anyhow::anyhow!("内核锁异常"))?;
        if !own.as_mut().is_some_and(|(core, _)| core.alive()) {
            let executable = crate::concord_host::executable().context("缺少 Concord 内核")?;
            std::fs::create_dir_all(home)?;
            *own = Some((OneShot::start(&executable, home).map_err(|e| anyhow::anyhow!(e.message))?, Instant::now()));
        }
        let (core, used) = own.as_mut().expect("just started");
        *used = Instant::now();
        let reply = core.call(method, params);
        if reply.as_ref().is_err_and(|e| e.code == crate::event_core::CallError::IPC_ERROR) {
            *own = None;
        }
        reply.map_err(|e| anyhow::anyhow!(e.message))
    }
}

/// The worker's side: keeps the reader of its data directory in place.
pub struct Host {
    data: PathBuf,
    cores: Arc<Cores>,
    reader: Option<Arc<reader::Reader>>,
}

impl Host {
    pub fn new(data: &Path) -> Self {
        Self { data: data.to_path_buf(), cores: Default::default(), reader: None }
    }

    pub fn sync(&mut self, wanted: bool, running: Option<Client>) {
        if let Ok(mut core) = self.cores.running.lock() {
            *core = running;
        }
        if wanted == self.reader.is_some() {
            return;
        }
        if !wanted {
            self.reader = None;
            reader::remove(&self.data);
        } else if crate::concord_host::executable().is_some() {
            let (cores, home) = (self.cores.clone(), self.data.join("updates/module-core"));
            let made = Arc::new(reader::Reader::new(move |method, params| cores.ask(&home, method, params)));
            reader::install(&self.data, made.clone());
            self.reader = Some(made);
        }
    }

    pub fn retry_due(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.retry_due())
    }

    /// Ends the short-lived core once nothing has been read for a while.
    pub fn rest(&self) {
        if let Ok(mut own) = self.cores.own.try_lock() {
            if own.as_ref().is_some_and(|(_, used)| used.elapsed() > IDLE) {
                *own = None;
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if self.reader.is_some() {
            reader::remove(&self.data);
        }
    }
}
