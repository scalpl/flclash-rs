//! Worker-owned module actions and background downloads. UI never performs I/O.
use super::{
    module::{self, Content},
    modules::{self, EnableResult, Module, Repository},
};
use anyhow::{bail, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

pub const TEMPLATE: &str =
    "#!name=MITM 模块\n#!desc=\n\n[URL Rewrite]\n\n[MITM]\nhostname = %APPEND%\n";
#[derive(Clone, Default)]
pub struct Editor {
    pub sequence: u64,
    pub id: String,
    pub title: String,
    pub text: Arc<String>,
    pub modified: bool,
}
#[derive(Clone, Default)]
pub struct Consent {
    pub sequence: u64,
    pub id: i64,
    pub name: String,
    pub scripts: usize,
    /// module_editor.dart answerMitmModule: the title, the emphasised
    /// skipped-verification line and the rest of the message.
    pub title: String,
    pub emphasis: String,
    pub message: String,
    /// What was shown; agreeing to a module that changed since asks again.
    shown: String,
}
impl Consent {
    /// For the offscreen previews: a module with a script, network changes,
    /// skipped verification and limited clients.
    pub fn preview(id: i64, name: &str, scripts: usize) -> Self {
        let content = module::parse(
            "[General]\ndns-server = %INSERT% 223.5.5.5\nskip-proxy = %APPEND% *.corp\n[Host]\nads.example = 0.0.0.0\n[MITM]\nhostname = api.example\nskip-server-cert-verify = true\nclient-source-address = 192.168.1.0/24",
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        let mut consent = consent_text(id, name, scripts, Some(&content), &serde_yaml::Value::Null);
        consent.sequence = 1;
        consent
    }
}

/// answerMitmModule's prompt for the module's file as it reads now (None
/// when it cannot be read).
fn consent_text(id: i64, name: &str, scripts: usize, content: Option<&Content>, overrides: &serde_yaml::Value) -> Consent {
    let asks = content.is_none_or(Content::asks_consent);
    let mut lines = Vec::new();
    if content.is_none() {
        lines.push("无法读取模块文件，不清楚它会改动什么。只在信任其来源时开启。".to_string());
    }
    if scripts > 0 {
        lines.push("它的脚本能读取并修改所匹配主机的流量，包括 Cookie 和令牌，还能自行发送请求。只在信任其来源时开启。开启后，它之后的更新会直接生效。".into());
    }
    if let Some(content) = content {
        if !content.client_source_address.is_empty() {
            lines.push(format!(
                "它只为这些客户端解密：{}。开启 TUN 时，本机应用经 TUN 地址连入 FlClash，可能因此不再解密。",
                content.client_source_address.join(", ")
            ));
        }
        let changes = content.network.changes();
        if !changes.is_empty() {
            let mut block = vec!["生成配置时，它会修改下列网络设置，并优先于你在 FlClash 中对同一项的设置。关闭或删除模块后即恢复。".to_string()];
            for change in changes {
                block.push(format!("• {}: {}", change.key.title(), change.value_text()));
                if change.overrides_user(overrides) {
                    block.push("  会盖过你的设置".into());
                }
            }
            lines.push(block.join("\n"));
        }
    }
    let emphasis = content
        .filter(|c| !c.skip_verify_hostname.is_empty())
        .map(|c| format!("开启后，将不再校验下列主机的服务器证书，冒充这些服务器的连接不会被发现：{}", c.skip_verify_hostname.join(", ")))
        .unwrap_or_default();
    let message = lines.join("\n\n");
    Consent {
        sequence: 0,
        id,
        name: name.into(),
        scripts,
        title: if asks { "启用此模块？" } else { "运行此模块的脚本？" }.into(),
        // Kept from before: scripts resolving differently also ask again.
        shown: format!("{emphasis}\n{message}\n{:?}", content.map(module::script_scope)),
        emphasis,
        message,
    }
}
#[derive(Clone, Default)]
pub struct View {
    pub revision: u64,
    pub modules: Vec<Module>,
    pub selected: Option<Module>,
    pub content: Option<Content>,
    pub updating: Vec<i64>,
    pub editor: Option<Editor>,
    pub editor_saving: bool,
    pub saved: u64,
    pub consent: Option<Consent>,
    pub note: String,
    /// mitmModuleNetworkChanges for the selected module: title and value,
    /// with whether a later module replaces it or it goes over the user's.
    pub network: Vec<(String, String)>,
    /// mitmTakeover over the enabled modules.
    pub takeover: super::network::Takeover,
    /// Why the core could not read the selected module.
    pub read_error: String,
    /// mitmModuleStatus of the selected module.
    pub status: super::reader::Status,
    /// mitmRunScriptItem: decryption is on, so scripts can run now.
    pub tasks_available: bool,
    /// The cron, event and generic scripts run now and not yet finished.
    pub running_tasks: Vec<String>,
    /// The last run's name and _runOutput text, numbered so each shows once.
    pub task_output: Option<(u64, String, String)>,
}
/// The app overrides the module's changes are weighed against.
fn user_overrides(data: &std::path::Path) -> serde_yaml::Value {
    std::fs::read_to_string(data.join("overrides.yaml"))
        .ok()
        .and_then(|text| serde_yaml::from_str(&text).ok())
        .unwrap_or_default()
}
#[derive(Clone)]
enum Source {
    Text(String),
    File(PathBuf),
    Url(String),
}
#[derive(Clone)]
struct Job {
    module: Module,
    source: Source,
    added: bool,
    edited: bool,
    resources_only: bool,
    /// An update from the schedule: a module it turns off awaits an answer
    /// on the dashboard instead of asking at once.
    background: bool,
    editor_sequence: Option<u64>,
    expected: Option<String>,
    attachments: BTreeMap<String, Arc<Vec<u8>>>,
}
struct Download {
    job: Job,
    text: String,
    resources: BTreeMap<String, String>,
    failed: usize,
}
struct Running {
    job: Job,
    rx: mpsc::Receiver<Result<Download>>,
}
pub struct Manager {
    data: PathBuf,
    view: Arc<View>,
    queue: VecDeque<Job>,
    running: Option<Running>,
    sequence: u64,
    editor_base: Option<String>,
    editor_attachments: BTreeMap<String, Arc<Vec<u8>>>,
    scan: Instant,
    task_runs: Vec<(String, mpsc::Receiver<super::tasks::TaskOutput>)>,
    statuses: BTreeMap<i64, super::reader::Status>,
}
impl Manager {
    pub fn new(data: PathBuf) -> Self {
        Self {
            data,
            view: Arc::new(View::default()),
            queue: VecDeque::new(),
            running: None,
            sequence: 0,
            editor_base: None,
            editor_attachments: BTreeMap::new(),
            scan: Instant::now() - Duration::from_secs(60),
            task_runs: Vec::new(),
            statuses: BTreeMap::new(),
        }
    }
    /// The running core's `mitm.moduleStatus`, empty without one.
    pub fn set_statuses(&mut self, statuses: BTreeMap<i64, super::reader::Status>) {
        self.statuses = statuses;
        let status = self.view.selected.as_ref().and_then(|m| self.statuses.get(&m.id)).cloned().unwrap_or_default();
        if self.view.status != status {
            let view = self.state();
            view.status = status;
            view.revision = view.revision.wrapping_add(1);
        }
    }
    /// Reads the modules again after the core failed to.
    pub fn reread(&mut self) -> Result<()> {
        self.refresh()
    }
    /// Whether decryption is on, which the run-now item needs.
    pub fn set_tasks_available(&mut self, available: bool) {
        if self.view.tasks_available != available {
            let view = self.state();
            view.tasks_available = available;
            view.revision = view.revision.wrapping_add(1);
        }
    }
    /// _runScript: runs a cron, event or generic script now; one of a name
    /// at a time. The output shows once the run ends.
    pub fn run_task(
        &mut self,
        name: &str,
        runner: impl FnOnce() -> super::tasks::TaskOutput + Send + 'static,
    ) -> Result<()> {
        if self.task_runs.iter().any(|(n, _)| n == name) {
            bail!("脚本 {name} 仍在运行");
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("mitm-run-script".into())
            .spawn(move || {
                let _ = tx.send(runner());
            })?;
        self.task_runs.push((name.to_string(), rx));
        self.publish_tasks();
        Ok(())
    }
    fn publish_tasks(&mut self) {
        let running = self.task_runs.iter().map(|(n, _)| n.clone()).collect();
        let view = self.state();
        view.running_tasks = running;
        view.revision = view.revision.wrapping_add(1);
    }
    /// The runs that ended since the last call, shown in order.
    fn finish_tasks(&mut self) -> bool {
        let mut finished = Vec::new();
        self.task_runs.retain(|(name, rx)| match rx.try_recv() {
            Ok(output) => {
                finished.push((name.clone(), super::tasks::output_text(&output)));
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                finished.push((name.clone(), "脚本运行中断".into()));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
        });
        if finished.is_empty() {
            return false;
        }
        for (name, text) in finished {
            let sequence = self.next();
            self.state().task_output = Some((sequence, name, text));
        }
        self.publish_tasks();
        true
    }
    pub fn view(&self) -> Arc<View> {
        self.view.clone()
    }
    pub fn needs_config(&self) -> bool {
        self.scan.elapsed() >= Duration::from_secs(60)
            && self.running.is_none()
            && self.queue.is_empty()
            && self.data.join("mitm/modules.json").is_file()
    }
    pub fn request_scan(&mut self) {
        self.scan = Instant::now() - Duration::from_secs(60);
    }
    pub fn ensure_restore_idle(&self) -> Result<()> {
        if self.running.is_some() || !self.queue.is_empty() {
            bail!("MITM 模块正在下载，请完成后再恢复备份");
        }
        if self.view.editor.is_some() || self.view.consent.is_some() {
            bail!("请先完成或取消 MITM 模块编辑和脚本确认，再恢复备份");
        }
        Ok(())
    }
    pub fn rule(
        &mut self,
        target: Option<i64>,
        kind: &str,
        exchange: &super::MitmExchange,
        response: Option<&super::MitmBody>,
    ) -> Result<Option<String>> {
        if self.view.editor.is_some() {
            bail!("请先保存或取消当前模块草稿");
        }
        let row = target.map(|id| self.row(id)).transpose()?;
        if row.as_ref().is_some_and(|m| m.url.is_some()) {
            bail!("只能向本地模块添加规则");
        }
        let text = target
            .map(|id| self.repo()?.read(id))
            .transpose()?
            .unwrap_or(TEMPLATE.into());
        let names = row
            .as_ref()
            .map(|r| r.attachments().into_keys().collect())
            .unwrap_or_default();
        let draft = super::exchange_rule::prepare(kind, exchange, response, &names)?;
        let Some(edited) = module::links::add_line(&text, draft.section, &draft.line) else {
            return Ok(Some(draft.line));
        };
        self.command(
            if target.is_some() {
                "module-edit"
            } else {
                "module-new"
            },
            &target.map(|id| vec![id.to_string()]).unwrap_or_default(),
        )?;
        self.editor_attachments = draft.attachments;
        let view = self.state();
        let editor = view.editor.as_mut().context("模块编辑器未打开")?;
        editor.text = Arc::new(edited);
        editor.modified = true;
        view.revision = view.revision.wrapping_add(1);
        Ok(None)
    }
    fn state(&mut self) -> &mut View {
        Arc::make_mut(&mut self.view)
    }
    fn next(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1);
        self.sequence
    }
    fn repo(&self) -> Result<Repository> {
        Repository::new(&self.data)
    }
    fn row(&self, id: i64) -> Result<Module> {
        self.repo()?
            .list()?
            .into_iter()
            .find(|m| m.id == id)
            .context("MITM 模块不存在")
    }
    fn refresh(&mut self) -> Result<()> {
        let mut repo = self.repo()?;
        repo.migrate_consent()?;
        let rows = repo.list()?;
        let selected = self
            .view
            .selected
            .as_ref()
            .and_then(|old| rows.iter().find(|m| m.id == old.id))
            .cloned();
        let mut read_error = String::new();
        let content = selected
            .as_ref()
            .map(|m| match repo.read(m.id) {
                Ok(text) => Ok(repo
                    .parse(&text, &m.arguments, &m.resources)
                    .map_err(|error| read_error = format!("{error:#}"))
                    .ok()),
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            })
            .transpose()?
            .flatten();
        let updating = self
            .queue
            .iter()
            .map(|j| j.module.id)
            .chain(self.running.iter().map(|r| r.job.module.id))
            .collect();
        let editor_saving = self.view.editor.as_ref().is_some_and(|e| {
            self.queue
                .iter()
                .chain(self.running.iter().map(|r| &r.job))
                .any(|j| j.editor_sequence == Some(e.sequence))
        });
        let networks = repo.networks()?;
        let overrides = user_overrides(&self.data);
        let position = |id: i64| rows.iter().position(|m| m.id == id);
        let network = match (&selected, &content) {
            (Some(module), Some(content)) => content
                .network
                .changes()
                .into_iter()
                .map(|change| {
                    // A later enabled module replacing it names that module;
                    // otherwise whether it goes over the user's setting.
                    let replaced_by = networks
                        .iter()
                        .filter(|(id, _, _)| position(*id) > position(module.id))
                        .rfind(|(_, _, later)| change.replaced_by(later))
                        .map(|(_, name, _)| format!("已被模块 {name} 覆盖"));
                    let note = replaced_by.or_else(|| change.overrides_user(&overrides).then(|| "会盖过你的设置".to_string()));
                    let value = change.value_text().lines().map(str::to_string).chain(note).collect::<Vec<_>>().join("\n");
                    (change.key.title().to_string(), value)
                })
                .collect(),
            _ => Vec::new(),
        };
        let takeover = super::network::Takeover::of(networks.iter().map(|(_, name, n)| (name.as_str(), n)));
        let status = selected.as_ref().and_then(|m| self.statuses.get(&m.id)).cloned().unwrap_or_default();
        let v = self.state();
        v.status = status;
        v.read_error = read_error;
        v.modules = rows;
        v.selected = selected;
        v.content = content;
        v.network = network;
        v.takeover = takeover;
        if v.selected.is_some() && v.content.is_none() && v.read_error.is_empty() {
            v.note = "模块正文缺失；远程模块可以通过更新恢复".into();
        } else if v.note == "模块正文缺失；远程模块可以通过更新恢复" {
            v.note.clear();
        }
        v.updating = updating;
        v.editor_saving = editor_saving;
        v.revision = v.revision.wrapping_add(1);
        Ok(())
    }
    /// The consent prompt for a module, or turning it on at once when it
    /// asks about nothing (answerMitmModule / offerMitmModule).
    fn offer(&mut self, module: &Module) -> Result<()> {
        if module.enabled {
            return Ok(());
        }
        let consent = self.consent_for(module);
        if consent.title == "运行此模块的脚本？" && module.scripts == 0 {
            self.repo()?.set_enabled(module.id, true, false)?;
            return Ok(());
        }
        let mut consent = consent;
        consent.sequence = self.next();
        self.state().consent = Some(consent);
        Ok(())
    }
    fn consent_for(&self, module: &Module) -> Consent {
        let content = self
            .repo()
            .and_then(|repo| repo.parse(&repo.read(module.id)?, &module.arguments, &module.resources))
            .ok();
        consent_text(module.id, &module.name, content.as_ref().map_or(module.scripts, |c| c.declared_script_lines.len()), content.as_ref(), &user_overrides(&self.data))
    }
    /// The modules awaiting an answer, for the dashboard card.
    pub fn awaiting(&self) -> Vec<Module> {
        self.repo().and_then(|repo| repo.awaiting()).unwrap_or_default()
    }
    /// The dashboard card's 查看: ask about the next module awaiting one.
    pub fn review_next(&mut self) -> Result<bool> {
        let Some(module) = self.awaiting().into_iter().next() else {
            return Ok(false);
        };
        self.offer(&module)?;
        self.refresh()?;
        Ok(true)
    }
    fn enqueue(&mut self, job: Job) {
        if !self
            .queue
            .iter()
            .any(|j| j.module.id == job.module.id && (!job.resources_only || j.resources_only))
            && (job.resources_only
                || !self
                    .running
                    .as_ref()
                    .is_some_and(|r| r.job.module.id == job.module.id))
        {
            self.queue.push_back(job);
        }
    }
    pub fn command(&mut self, action: &str, args: &[String]) -> Result<()> {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        let id = || arg(0).parse::<i64>().context("无效的 MITM 模块 ID");
        match action {
            "module-list" => {
                self.state().selected = None;
            }
            "module-open" => {
                self.state().selected = Some(self.row(id()?)?);
            }
            "module-back" => {
                self.state().selected = None;
            }
            "module-new" | "module-edit" => {
                if self.view.editor.is_some() {
                    bail!("请先保存或取消当前模块草稿");
                }
                let row = if action == "module-edit" {
                    Some(self.row(id()?)?)
                } else {
                    None
                };
                if row.as_ref().is_some_and(|m| m.url.is_some()) {
                    bail!("远程模块不能直接编辑，请使用更新");
                }
                let text = row
                    .as_ref()
                    .map(|m| self.repo()?.read(m.id))
                    .transpose()?
                    .unwrap_or(TEMPLATE.into());
                self.editor_base = row.as_ref().map(|_| text.clone());
                let editor = Editor {
                    sequence: self.next(),
                    id: row.as_ref().map(|m| m.id.to_string()).unwrap_or_default(),
                    title: row.map(|m| m.name).unwrap_or("新建 MITM 模块".into()),
                    text: Arc::new(text),
                    modified: false,
                };
                self.state().editor = Some(editor);
                self.editor_attachments.clear();
            }
            "module-cancel-edit" => {
                self.state().editor = None;
                self.editor_base = None;
                self.editor_attachments.clear();
            }
            "module-save" => {
                let editor = self
                    .view
                    .editor
                    .as_ref()
                    .context("模块编辑器已关闭")?
                    .clone();
                if editor.id != arg(0) {
                    bail!("模块编辑上下文已变化");
                }
                if self
                    .queue
                    .iter()
                    .chain(self.running.iter().map(|r| &r.job))
                    .any(|j| j.editor_sequence == Some(editor.sequence))
                {
                    bail!("模块正在保存");
                }
                let added = editor.id.is_empty();
                let row = if added {
                    new_module("MITM 模块".into(), None)
                } else {
                    self.row(id()?)?
                };
                if !added
                    && self
                        .queue
                        .iter()
                        .chain(self.running.iter().map(|r| &r.job))
                        .any(|j| j.module.id == row.id)
                {
                    bail!("该模块正在更新，请稍后保存；草稿已保留");
                }
                self.enqueue(Job {
                    module: row,
                    source: Source::Text(arg(1).into()),
                    added,
                    edited: true,
                    resources_only: false,
                    background: false,
                    editor_sequence: Some(editor.sequence),
                    expected: self.editor_base.clone(),
                    attachments: self.editor_attachments.clone(),
                });
            }
            "module-import-url" => {
                let urls = module::links::urls(arg(0));
                if urls.is_empty() {
                    bail!("请输入有效的模块 URL 或安装链接");
                }
                let existing = self.repo()?.list()?;
                let mut added = false;
                for url in urls {
                    if existing.iter().any(|m| m.url.as_deref() == Some(&url))
                        || self
                            .queue
                            .iter()
                            .any(|j| j.module.url.as_deref() == Some(&url))
                        || self
                            .running
                            .as_ref()
                            .is_some_and(|r| r.job.module.url.as_deref() == Some(&url))
                    {
                        continue;
                    }
                    let name = url::Url::parse(&url)
                        .ok()
                        .and_then(|u| {
                            u.path_segments()
                                .and_then(|mut p| p.rfind(|p| !p.is_empty()))
                                .map(str::to_string)
                        })
                        .unwrap_or("MITM 模块".into());
                    self.enqueue(Job {
                        module: new_module(stem(&name), Some(url.clone())),
                        source: Source::Url(url),
                        added: true,
                        edited: false,
                        resources_only: false,
                        background: false,
                        editor_sequence: None,
                        expected: None,
                        attachments: BTreeMap::new(),
                    });
                    added = true;
                }
                if !added {
                    bail!("模块已存在或正在导入");
                }
            }
            "module-import-file" => {
                let path = PathBuf::from(arg(0));
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("MITM 模块")
                    .to_string();
                self.enqueue(Job {
                    module: new_module(name, None),
                    source: Source::File(path),
                    added: true,
                    edited: false,
                    resources_only: false,
                    background: false,
                    editor_sequence: None,
                    expected: None,
                    attachments: BTreeMap::new(),
                });
            }
            "module-update" => {
                let row = self.row(id()?)?;
                self.queue_update(row, false)?;
            }
            "module-delete" => {
                self.repo()?.delete(id()?)?;
                self.queue.retain(|j| j.module.id != id().unwrap_or(0));
            }
            "module-move" => {
                let rows = self.repo()?.list()?;
                let mut ids: Vec<_> = rows.iter().map(|m| m.id).collect();
                let at = ids
                    .iter()
                    .position(|v| *v == id().unwrap_or(0))
                    .context("MITM 模块不存在")?;
                let to = arg(1).parse::<usize>().ok().filter(|to| *to < ids.len()).context("无效的位置")?;
                let moved = ids.remove(at);
                ids.insert(to, moved);
                self.repo()?.reorder(&ids)?;
            }
            "module-enabled" => {
                let enabled = match arg(1) {
                    "true" => true,
                    "false" => false,
                    _ => bail!("无效的模块开关"),
                };
                if self.repo()?.set_enabled(id()?, enabled, false)? != EnableResult::Saved {
                    let row = self.row(id()?)?;
                    let mut consent = self.consent_for(&row);
                    consent.sequence = self.next();
                    self.state().consent = Some(consent);
                }
            }
            // The dashboard card's 查看: the next module awaiting an answer.
            "module-review" => {
                self.review_next()?;
            }
            // Only an explicit cancel records a decline.
            "module-consent-cancel" => {
                if let Some(consent) = self.view.consent.clone() {
                    let _ = self.repo()?.decline(consent.id);
                }
                self.state().consent = None;
            }
            "module-consent-accept" => {
                let consent = self
                    .view
                    .consent
                    .as_ref()
                    .context("脚本确认已失效")?
                    .clone();
                if consent.id != id()? || consent.sequence.to_string() != arg(1) {
                    bail!("脚本确认上下文已变化");
                }
                let row = self.row(consent.id)?;
                if self.consent_for(&row).shown != consent.shown {
                    let mut again = self.consent_for(&row);
                    again.sequence = self.next();
                    self.state().consent = Some(again);
                    bail!("模块内容已变化，请重新确认");
                }
                self.repo()?.set_enabled(row.id, true, true)?;
                self.state().consent = None;
            }
            "module-argument" => {
                let mut row = self.row(id()?)?;
                let repo = self.repo()?;
                let parsed = repo.parse(&repo.read(row.id)?, &row.arguments, &row.resources)?;
                if !parsed.arguments.iter().any(|a| a.name == arg(1)) {
                    bail!("模块参数已变化，请重新打开");
                }
                row.arguments.insert(arg(1).into(), arg(2).into());
                let missing = self.repo()?.set_arguments(row.id, row.arguments)?;
                let current = self.row(row.id)?;
                if row.enabled && !current.enabled {
                    self.offer(&current)?;
                }
                if !missing.is_empty() {
                    self.queue_update(current, true)?;
                }
            }
            "module-attach" => {
                let path = PathBuf::from(arg(1));
                let data = read_file(&path)?;
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .context("附件文件名无效")?;
                self.repo()?.attach(id()?, name, &data)?;
            }
            "module-detach" => {
                self.repo()?.detach(id()?, arg(1))?;
            }
            _ => bail!("未知的 MITM 模块操作"),
        }
        if matches!(action, "module-delete" | "module-detach")
            && self.running.is_none()
            && self.queue.is_empty()
        {
            self.repo()?.clean(&BTreeSet::new())?;
        }
        self.refresh()
    }
    /// resources.dart: single sync offers review immediately. Batch updates
    /// retain pending consent instead of replacing one prompt with another.
    pub fn sync_resources(&mut self, only: Option<i64>) -> Result<Vec<i64>> {
        let mut ids = Vec::new();
        for row in self.repo()?.list()? {
            if only.is_some_and(|id| row.id != id) || row.url.as_deref().is_none_or(str::is_empty) {
                continue;
            }
            ids.push(row.id);
            if !self.view.updating.contains(&row.id) {
                self.queue_job(row, false, only.is_none())?;
            }
        }
        if only.is_some() && ids.is_empty() {
            bail!("远程模块已不存在");
        }
        self.refresh()?;
        Ok(ids)
    }

    fn queue_update(&mut self, row: Module, resources_only: bool) -> Result<()> {
        self.queue_job(row, resources_only, false)
    }
    fn queue_job(&mut self, row: Module, resources_only: bool, background: bool) -> Result<()> {
        let source = if !resources_only {
            match &row.url {
                Some(url) => Source::Url(url.clone()),
                None => Source::Text(self.repo()?.read(row.id)?),
            }
        } else {
            Source::Text(self.repo()?.read(row.id)?)
        };
        let expected = self.repo()?.read(row.id).ok();
        self.enqueue(Job {
            module: row,
            source,
            added: false,
            edited: false,
            resources_only,
            background,
            editor_sequence: None,
            expected,
            attachments: BTreeMap::new(),
        });
        Ok(())
    }
    pub fn tick(
        &mut self,
        proxy: Option<String>,
        enabled: bool,
        config: &serde_yaml::Value,
        now: u64,
    ) -> Result<bool> {
        let mut changed = self.finish_tasks();
        if self.scan.elapsed() >= Duration::from_secs(60)
            && self.running.is_none()
            && self.queue.is_empty()
        {
            self.scan = Instant::now();
            if enabled && self.data.join("mitm/modules.json").is_file() {
                let repo = self.repo()?;
                let (automatic, hours) = crate::tools::geo_update(config);
                let interval = hours * 3600;
                for row in repo.list()? {
                    let has_text = repo.read(row.id).is_ok();
                    if row.url.is_none() && !has_text {
                        continue;
                    }
                    let missing = !has_text
                        || row
                            .resources
                            .values()
                            .any(|name| !self.data.join("mitm/resources").join(name).is_file());
                    let last = chrono::DateTime::parse_from_rfc3339(&row.last_update_time)
                        .ok()
                        .map(|d| d.timestamp().max(0) as u64)
                        .unwrap_or(0);
                    let due = automatic
                        && row.url.is_some()
                        && last.saturating_add(interval) < now;
                    if missing || due {
                        self.queue_job(row, false, true)?;
                        changed = true;
                    }
                }
            }
        }
        let done = self.running.as_ref().and_then(|r| match r.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("MITM 模块下载任务中断")))
            }
            Err(_) => None,
        });
        if let Some(done) = done {
            self.running = None;
            changed = true;
            let result = self.apply(done);
            self.refresh()?;
            if self.queue.is_empty() {
                self.repo()?.clean(&BTreeSet::new())?;
            }
            result?;
        }
        if self.running.is_none() {
            if let Some(job) = self.queue.pop_front() {
                let (tx, rx) = mpsc::channel();
                let task = job.clone();
                let data = self.data.clone();
                std::thread::Builder::new()
                    .name("mitm-module-download".into())
                    .spawn(move || {
                        let _ = tx.send(download(task, &data, proxy.as_deref()));
                    })?;
                self.running = Some(Running { job, rx });
                changed = true;
            }
        }
        if changed {
            self.refresh()?;
        }
        Ok(changed)
    }
    fn apply(&mut self, result: Result<Download>) -> Result<()> {
        let done = result?;
        let mut repo = self.repo()?;
        let saved = if done.job.added {
            repo.create(
                done.job.module.clone(),
                &done.text,
                done.resources,
                done.job.edited,
                done.job.edited,
            )?
        } else {
            let current = self.row(done.job.module.id)?;
            for name in done.job.attachments.keys() {
                if current.resources.get(name) != done.job.module.resources.get(name) {
                    bail!("附件已变化，未应用旧草稿；请重新选择附件名称");
                }
            }
            // A stale local editor/download must not overwrite a later edit.
            if repo.read(done.job.module.id).ok() != done.job.expected {
                bail!("模块正文已变化，未应用旧下载结果");
            }
            if done.job.resources_only {
                repo.extend_resources(&done.job.module, &done.resources)?;
                self.row(done.job.module.id)?
            } else {
                repo.update(
                    &done.job.module,
                    &done.text,
                    done.resources,
                    done.job.edited,
                )?
            }
        };
        let reopen = done
            .job
            .editor_sequence
            .is_some_and(|s| self.view.editor.as_ref().is_some_and(|e| e.sequence == s));
        if reopen {
            let view = self.state();
            view.editor = None;
            view.saved = view.saved.wrapping_add(1);
            self.editor_base = None;
            self.editor_attachments.clear();
        }
        if done.job.added || (done.job.module.enabled && !saved.enabled && !done.job.background) {
            self.offer(&saved)?;
        }
        self.state().note = if done.failed == 0 {
            "模块已保存".into()
        } else {
            format!(
                "模块已保存；{} 项资源下载失败，保留可用的旧缓存",
                done.failed
            )
        };
        Ok(())
    }
}
fn download(job: Job, data: &std::path::Path, proxy: Option<&str>) -> Result<Download> {
    let text = match &job.source {
        Source::Text(s) => s.clone(),
        Source::File(p) => String::from_utf8(read_file(p)?).context("模块不是 UTF-8 文本")?,
        Source::Url(url) => String::from_utf8(modules::fetch_resource(url, proxy)?)
            .context("模块不是 UTF-8 文本")?,
    };
    let mut repo = Repository::new(data)?;
    let mut known = job.module.resources.clone();
    let mut attached = BTreeMap::new();
    for (name, bytes) in &job.attachments {
        if known.contains_key(name) {
            bail!("附件名称已存在，请重新打开规则草稿");
        }
        let cached = repo.store_resource(name, bytes)?;
        known.insert(name.clone(), cached.clone());
        attached.insert(name.clone(), cached);
    }
    // With the core reading modules there are none here to fetch: it keeps
    // their remote files and inline scripts itself.
    let content = repo.parse(&text, &job.module.arguments, &known)?;
    let urls: BTreeSet<String> = if job.resources_only {
        content
            .resource_urls
            .difference(&job.module.resources.keys().cloned().collect())
            .cloned()
            .collect()
    } else {
        content.resource_urls.clone()
    };
    let (mut resources, failed) =
        repo.fetch_resources(&urls, &known, |url| modules::fetch_resource(url, proxy))?;
    resources.extend(attached);
    // _writeInline: the scripts the module carries in its text.
    for (key, script) in &content.inline_resources {
        if !(job.resources_only && job.module.resources.contains_key(key)) {
            resources.insert(key.clone(), repo.store_resource(key, script.as_bytes())?);
        }
    }
    Ok(Download {
        job,
        text,
        resources,
        failed: failed.len(),
    })
}
fn read_file(path: &std::path::Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(modules::MAX_RESOURCE_SIZE as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > modules::MAX_RESOURCE_SIZE {
        bail!("MITM 文件超过 16 MiB");
    }
    Ok(bytes)
}
fn stem(name: &str) -> String {
    name.rsplit_once('.')
        .filter(|(s, _)| !s.is_empty())
        .map(|(s, _)| s)
        .unwrap_or(name)
        .into()
}
fn new_module(name: String, url: Option<String>) -> Module {
    use std::sync::atomic::{AtomicI64, Ordering};
    static ID: AtomicI64 = AtomicI64::new(0);
    let clock = chrono::Utc::now().timestamp_millis().saturating_mul(1000);
    let id = ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
            Some(clock.max(old + 1))
        })
        .unwrap();
    Module {
        id: clock.max(id + 1),
        name,
        url,
        ..Default::default()
    }
}

#[cfg(test)]
mod inline_script_tests {
    use super::*;
    use crate::profile_ops::tests::Fixture;

    const SOURCE: &str = "name: Inline\narguments:\n  host:\n    type: input\n    default: a.test\nhttp:\n  script:\n    - match: ^https?://a\\.test/list\n      name: inline\n      type: response\nscript-providers:\n  inline:\n    payload: $done({\"host\":\"${args.host}\"})\n";

    fn settle(manager: &mut Manager) {
        for _ in 0..500 {
            manager.tick(None, true, &serde_yaml::Value::Null, 0).unwrap();
            if manager.running.is_none() && manager.queue.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the module task did not finish");
    }
    fn script(data: &std::path::Path, row: &Module) -> String {
        let (key, name) = row.resources.first_key_value().unwrap();
        assert!(key.starts_with(module::INLINE_RESOURCE));
        std::fs::read_to_string(data.join("mitm/resources").join(name)).unwrap()
    }

    #[test]
    fn resources_only_queue_remote_modules_once_and_show_progress() {
        let fixture = Fixture::new();
        let home = &fixture.0.dir;
        let mut manager = Manager::new(home.clone());
        let mut repo = manager.repo().unwrap();
        let local = new_module("local".into(), None);
        let remote = new_module("remote".into(), Some("https://example.invalid/module.yaml".into()));
        for row in [&local, &remote] {
            repo.create(row.clone(), "rules: ['DOMAIN,example.invalid,DIRECT']", Default::default(), false, false).unwrap();
        }
        assert!(manager.sync_resources(Some(local.id)).is_err());
        assert_eq!(manager.sync_resources(None).unwrap(), [remote.id]);
        manager.sync_resources(Some(remote.id)).unwrap();
        assert_eq!(manager.queue.len(), 1);
        assert!(manager.queue[0].background);
        let view = manager.view();
        let rows = crate::resources::rows(home, &serde_yaml::Value::Null, &Default::default(), &[], &view,
            crate::resources::Updating {
                geo: &Default::default(), scripts: vec![], icon_sets: vec![], rule_sets: vec![],
            });
        let modules: Vec<_> = rows.iter().filter(|r| r.id.starts_with("module:")).collect();
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].section, "模块");
        assert_eq!(modules[0].title, "remote");
        assert!(modules[0].updating && !modules[0].editable && modules[0].chip.is_empty());
        manager.queue.clear();
        manager.refresh().unwrap();
        manager.sync_resources(Some(remote.id)).unwrap();
        assert!(!manager.queue[0].background);
    }

    /// 'a script a module carries in its text is written out', then follows an
    /// argument and comes back after a restore that leaves it out.
    #[test]
    fn a_script_a_module_carries_is_written_out_and_comes_back_after_a_restore() {
        let fixture = Fixture::new();
        let data = fixture.0.dir.clone();
        let mut manager = Manager::new(data.clone());
        manager.command("module-new", &[]).unwrap();
        manager.command("module-save", &["".into(), SOURCE.into()]).unwrap();
        settle(&mut manager);
        let row = manager.repo().unwrap().list().unwrap().remove(0);
        assert_eq!(script(&data, &row), r#"$done({"host":"a.test"})"#);
        assert_eq!(row.scripts, 1);
        assert!(row.attachments().is_empty(), "it is not one of the user's attachments");

        manager.command("module-argument", &[row.id.to_string(), "host".into(), "b.test".into()]).unwrap();
        settle(&mut manager);
        let row = manager.row(row.id).unwrap();
        assert_eq!(row.resources.len(), 2, "setArguments keeps the earlier one until the module is saved");
        let content = module::parse(&manager.repo().unwrap().read(row.id).unwrap(), &row.arguments, &row.resources);
        assert!(content.skipped.is_empty());
        let current = &row.resources[content.inline_resources.keys().next().unwrap()];
        assert_eq!(std::fs::read_to_string(data.join("mitm/resources").join(current)).unwrap(), r#"$done({"host":"b.test"})"#);

        let saved = crate::mitm::backup::capture(&data, usize::MAX).unwrap().unwrap();
        assert!(saved.attachments.is_empty(), "mitmAttachments leaves it out");
        let other = Fixture::new();
        let target = other.0.dir.clone();
        saved.install(&target, false).unwrap().commit();
        let mut restored = Manager::new(target.clone());
        restored.request_scan();
        settle(&mut restored);
        let row = restored.repo().unwrap().list().unwrap().remove(0);
        assert_eq!(script(&target, &row), r#"$done({"host":"b.test"})"#);
        assert_eq!(row.resources.len(), 1);
    }
}
