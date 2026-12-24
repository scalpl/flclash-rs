use crate::{
    api::{bytes, Api},
    banners::{Failure, Notices, COPIED, EXPORTED},
    platform,
    store::{Settings, Store},
    ItemRow, MitmRow, NodeRow,
};
use anyhow::{anyhow, bail, Context, Result};
use reqwest::Method;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    net::SocketAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    time::{Duration, Instant},
};

pub enum Command {
    Configuration(String, Vec<String>),
    LoadProfileFile(String, String),
    SaveProfileFile(String, String),
    /// edit.dart _handleSaveEdit: validate the editor's text and hand it back
    /// to the form, which commits it with its own Save.
    StageProfileFile(String, String),
    /// The form's fields plus the staged file (edit.dart _handleConfirm).
    /// id, name, source, auto update, minutes, age key, staged file, and
    /// "信任此订阅" (None keeps it, as a rename does).
    SaveProfile(String, String, String, bool, String, String, Option<String>, Option<bool>),
    /// The age secret key for a new import the core found encrypted; empty cancels.
    AgeKey(String, String),
    Connect(Settings),
    Action(String),
    Navigate(i32),
    ProxyPicker(bool, String, String),
    Mode(String),
    Group(String),
    Choose(String),
    /// Name, source (a URL, a file or a share link) and age secret key.
    Import(String, String, String),
    /// add.dart batch: a link a line.
    ImportLinks(String),
    Profile(String, String),
    Close(String),
    Search(String),
    Theme(bool),
    Visible(bool),
    CloseToTray(bool),
    ClearError,
    Tool(String, Vec<String>),
    Shutdown,
}
/// globalState.loadingRun's tags (LoadingTag) for the commands that run here:
/// switching profiles applies the config (setup_apply.dart LoadingTag.proxies)
/// and the backup page's backups and restores (LoadingTag.backup_restore).
fn loading_tag(command: &Command) -> &'static str {
    match command {
        Command::Profile(_, action) if action == "apply" => "proxies",
        Command::Tool(action, _)
            if matches!(
                action.as_str(),
                "backup" | "dav-backup" | "backup-upstream" | "dav-backup-upstream" | "restore" | "dav-restore"
            ) =>
        {
            "backup"
        }
        _ => "",
    }
}
struct CustomImportDownload {
    profile: String,
    token: String,
    receive: mpsc::Receiver<Result<Vec<u8>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
struct PendingCustomImport {
    profile: String,
    token: String,
    nonce: String,
    plan: crate::custom_import::CustomProfileImport,
}
/// common.dart checkUpdateResultHandle's outcome for the window: a new
/// release (its tag and notes), "current" or "error", once per revision.
#[derive(Clone, Debug, Default)]
pub struct UpdateState {
    pub checking: bool,
    pub revision: u64,
    pub kind: String,
    pub user: bool,
    pub tag: String,
    pub text: String,
    pub download: Option<UpdateDownload>,
    /// The installer has started and waits for this program to exit.
    pub quit: bool,
    installing: bool,
    /// Moves with everything a thread changes here.
    moves: u64,
    told: Vec<UpdateNews>,
}

/// app_update.dart UpdateDownload: UpdateReady once `ready` is there.
#[derive(Clone, Debug)]
pub struct UpdateDownload {
    pub tag: String,
    pub received: u64,
    /// Zero until the server reports a length.
    pub total: u64,
    pub ready: Option<crate::app_update::Verified>,
}

#[derive(Clone, Debug)]
enum UpdateNews {
    Ready,
    /// ReleaseFileMissingException: the page opens instead.
    Missing(String),
    /// 更新下载测试 found this release.
    Test(String),
}

impl UpdateState {
    /// common.dart _showUpdateFailure: 更新失败, with the way to the page.
    fn failed(&mut self, tag: String, text: String) {
        self.revision += 1;
        self.kind = "failed".into();
        self.user = true;
        self.tag = tag;
        self.text = text;
    }
}

/// What the Tailscale page shows (tailscale.dart).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tailnet {
    pub phase: crate::tailscale::Phase,
    pub status: Option<crate::tailscale::Status>,
    /// Why the status could not be read.
    pub error: String,
    /// Whether the core is (or would start as) Concord, the only one with a tailnet.
    pub concord: bool,
    pub signing_in: bool,
    /// (group | node, name, type).
    pub targets: Vec<(String, String, String)>,
    /// The current profile's name and the proxy Tailscale dials through.
    pub profile: Option<(String, Option<String>)>,
    /// The device whose sheet is open (_PeerSheet).
    pub peer: Option<String>,
    /// _PingItemState: the address pinged, and its label once answered.
    pub ping: Option<(String, Option<String>)>,
    /// TailnetExit: the name being switched to ("" for none).
    pub exit_pending: Option<String>,
}

#[derive(Default)]
pub struct Snapshot {
    /// tailnet.dart: the tailnet's phase and the core's latest status.
    pub tailnet: Tailnet,
    /// usage.dart: what 流量统计 shows, while it is open.
    pub usage: Option<crate::usage_ui::View>,
    /// usageRecentProvider: the last seven days, while a dashboard card shows them.
    pub usage_recent: Option<crate::usage_ui::Recent>,
    /// on_demand.dart / system.dart suspend.
    pub on_demand: crate::on_demand::Status,
    pub configuration_view: u64,
    pub configuration_custom_section: String,
    pub configuration_custom_rows: Vec<crate::ConfigurationCustomRow>,
    pub configuration_custom_token: String,
    pub configuration_custom_overview: crate::CustomOverview,
    pub configuration_delete_revision: u64,
    pub configuration_delete: Vec<String>,
    /// custom.dart import: [kind ("confirm" | "notice"), message, nonce].
    pub custom_import_revision: u64,
    pub custom_import_prompt: Vec<String>,
    pub custom_import_busy: bool,
    /// Shared proxy names and every custom profile's group names, for the
    /// node form's duplicate-name issue (customProxyIssues).
    pub configuration_taken_names: Vec<String>,
    /// The group form's context (group_form::Context as JSON).
    pub configuration_group_context: String,
    /// Node form core replies: [ticket, kind ("validate" | "encode" |
    /// "decode"), value, error].
    pub proxy_core_revision: u64,
    pub proxy_core_reply: Vec<String>,
    pub script_updating: Vec<String>,
    /// ClashProvidersView rows and the open / delete replies.
    pub rule_set_rows: Vec<crate::ConfigurationRuleSetRow>,
    /// The rows carry this per set; tests wait on the queue itself.
    #[cfg_attr(not(test), allow(dead_code))]
    pub rule_set_updating: Vec<String>,
    pub rule_set_reply_revision: u64,
    pub rule_set_reply: Vec<String>,
    pub configuration_profile: Option<crate::store::Profile>,
    pub configuration_targets: Vec<String>,
    pub configuration_exits: crate::configuration::ExitContext,
    pub configuration_open: u64,
    pub configuration_saved: u64,
    pub document_file_load: bool,
    pub document_edit_id: String,
    pub file_saved: u64,
    pub file_staged: u64,
    pub clipboard_revision: u64,
    pub clipboard_text: String,
    pub proxy_groups: Vec<crate::proxies::Group>,
    /// Moves when a group icon finished downloading.
    pub icon_revision: u64,
    /// icon_sets.dart: the sets and recent icons, and the sets syncing.
    pub icon_sets: std::sync::Arc<crate::icon_sets::IconSets>,
    pub icon_sets_revision: u64,
    pub icon_set_updating: Vec<String>,
    pub request_page: i32,
    pub proxy_picker: bool,
    pub request_records: Vec<crate::requests::Record>,
    /// The connection log, when it changed since the last snapshot sent it.
    pub connection_log: Option<std::sync::Arc<Vec<crate::connection_log::Tracker>>>,
    pub active_connections: usize,
    pub connection_context: Option<std::sync::Arc<crate::connection_log::Context>>,
    /// The requests page's capture overview, when it has moved.
    pub capture_overview: Option<std::sync::Arc<crate::capture_overview::Overview>>,
    /// The DNS queries, when they changed since the DNS segment last took them.
    pub dns_queries: Option<std::sync::Arc<Vec<crate::dns_ui::DnsQuery>>>,
    pub dashboard_live: Vec<crate::FeedRow>,
    pub dashboard_recent: Vec<crate::FeedRow>,
    pub dashboard_dns: Vec<crate::FeedRow>,
    pub locate_nonce: i32,
    pub history_rows: Vec<ItemRow>,
    pub history_detail: String,
    pub request_total: u64,
    pub dns_total: u64,
    pub event_source: bool,
    pub events_dropped: u64,
    pub override_text: String,
    /// backup_and_restore.dart _DavConnectionIndicator: -1 checking, 0 failed, 1 connected.
    pub dav_connected: i32,
    /// _run's success alert: (title, message), shown once per revision.
    pub backup_alert: (u64, String, String),
    pub update: UpdateState,
    pub resources: Vec<crate::ResourceRow>,
    pub general: Value,
    pub error_message: String,
    pub settings_revision: u64,
    pub settings: Settings,
    pub mitm_status: String,
    pub mitm_address: String,
    pub mitm_fingerprint: String,
    pub mitm_subject: String,
    pub mitm_not_after: String,
    /// _MitmCaptureView's footers.
    pub mitm_capture_footer: String,
    pub mitm_capture_no_host: bool,
    pub mitm_capture_limit_desc: String,
    pub mitm_ca_path: String,
    pub mitm_trusted: bool,
    pub mitm_rows: Vec<MitmRow>,
    /// The captured requests, when they changed since the HTTP segment took them.
    pub http_exchanges: Option<std::sync::Arc<Vec<crate::mitm::MitmExchangeSummary>>>,
    /// None once the record is gone.
    pub mitm_detail: Option<Arc<crate::mitm::detail::Detail>>,
    /// The connection it ran on and its app's icon file.
    pub mitm_detail_connection: Option<(crate::connection_log::Tracker, Option<String>)>,
    pub module_exits: Option<Arc<crate::configuration::ModuleExits>>,
    /// Concord decrypts, not the app's own proxy.
    pub mitm_by_core: bool,
    pub mitm_body_view: Option<Arc<crate::mitm::hex::View>>,
    pub mitm_detail_id: String,
    pub mitm_menu: crate::mitm::exchange_rule::Menu,
    pub mitm_revision: u64,
    pub mitm_modules: Arc<crate::mitm::manager::View>,
    pub connected: bool,
    pub busy: bool,
    /// globalState.loadingRun's tag for the command under way, which the
    /// page it belongs to shows as its loading bar.
    pub loading: &'static str,
    /// profiles.dart LoadingTag.profilesRefresh: 更新全部 under way.
    pub updating_all: bool,
    /// LoadingTag.scripts, ruleProviders and iconSets.
    pub resources_loading: [bool; 3],
    pub owned_core: bool,
    pub core_starting: bool,
    pub core_stop_reason: String,
    pub notices: Vec<crate::banners::Notice>,
    /// How many commands have run, for a test to wait on one that shows nothing.
    #[cfg(test)]
    pub done: u64,
    pub version: String,
    pub mode: String,
    /// The saved TUN setting every switch shows (8817fa5).
    pub tun: bool,
    /// Whether the running core has TUN on, for the tray icon.
    pub tun_active: bool,
    pub system_proxy: bool,
    pub download: String,
    pub upload: String,
    pub total: String,
    pub count: String,
    pub active_profile: String,
    pub bars: Vec<f32>,
    pub upload_bars: Vec<f32>,
    pub download_bars: Vec<f32>,
    pub group_summary: Vec<crate::SummaryGroup>,
    pub group_timeouts: usize,
    pub proxy_port: String,
    pub uptime: String,
    pub probes: crate::probes::View,
    pub cards: crate::dashboard_cards::Cards,
    /// The app's resident bytes and, once read, the core's.
    pub app_memory: u64,
    pub core_memory: Option<crate::api::MemoryStats>,
    /// (counter, bytes freed; below zero when it failed).
    pub memory_release: (i32, i64),
    /// memory_trend.dart: the line, the newest total and how many seconds
    /// the line spans, while the card shows the trend.
    pub memory_plot: Option<crate::memory_trend::Frame>,
    pub memory_current: u64,
    pub memory_span: u64,
    /// dashboard/traffic.dart: totals and the peak of the shown samples,
    /// upload first.
    pub traffic_totals: [u64; 2],
    pub traffic_peaks: [u64; 2],
    pub groups_ready: bool,
    pub groups: Vec<String>,
    pub selected_group: String,
    pub group_testing: bool,
    pub nodes: Vec<NodeRow>,
    pub profiles: Vec<crate::ProfileRow>,
    pub importing: bool,
    pub profile_saved: u64,
    pub age_request_revision: u64,
    pub age_request_id: String,
    pub age_request_name: String,
    pub document_revision: u64,
    pub document_title: String,
    pub document: Arc<String>,
    pub records: Vec<ItemRow>,
    #[cfg(test)]
    pub logs: String,
    pub log_entries: Vec<crate::logs::Entry>,
    pub log_reset: u64,
}
#[cfg(test)]
impl Snapshot {
    pub fn told(&self, text: &str) -> bool {
        self.notices.iter().any(|n| n.text.contains(text))
    }
}

struct Worker {
    mitm_modules: crate::mitm::manager::Manager,
    module_rules_live: Option<Vec<String>>,
    configuration_view: u64,
    configuration_custom_section: String,
    configuration_custom_rows: Vec<crate::ConfigurationCustomRow>,
    configuration_custom_token: String,
    configuration_custom_overview: crate::CustomOverview,
    configuration_delete_revision: u64,
    configuration_delete: Vec<String>,
    custom_import_revision: u64,
    custom_import_prompt: Vec<String>,
    custom_import_download: Option<CustomImportDownload>,
    custom_import_pending: Option<PendingCustomImport>,
    configuration_taken_names: Vec<String>,
    configuration_group_context: String,
    proxy_core_revision: u64,
    proxy_core_reply: Vec<String>,
    core_helper: Option<(crate::event_core::Helper, Instant)>,
    module_reader: crate::module_reader::Host,
    /// mitmModuleStatusProvider was invalidated.
    module_status_due: bool,
    script_notice: Option<Instant>,
    rule_set_compiles: crate::rule_sets::Compiles,
    rule_sets_checked: bool,
    /// providers.dart replies: [ticket, kind ("open" | "delete"), ...].
    rule_set_reply_revision: u64,
    rule_set_reply: Vec<String>,
    resource_downloads: crate::resource_downloads::Downloads,
    auto_resources: crate::resource_downloads::AutoUpdates,
    last_resource_scan: Instant,
    configuration_targets: Vec<String>,
    configuration_exits: crate::configuration::ExitContext,
    configuration_profile_id: String,
    /// The custom section to go back to after the shared dialog.
    configuration_left_section: Option<String>,
    configuration_open: u64,
    configuration_saved: u64,
    document_file_load: bool,
    file_edit: Option<crate::profile_ops::FileEdit>,
    document_edit_id: String,
    file_saved: u64,
    file_staged: u64,
    clipboard_revision: u64,
    clipboard_text: String,
    age_request: Option<crate::store::Profile>,
    age_request_revision: u64,
    document_revision: u64,
    document_title: String,
    document: Arc<String>,
    updates: crate::subscriptions::Jobs,
    /// The batch import under way: the ids left and the links that failed.
    import_batch: (std::collections::HashSet<String>, Vec<Failure>),
    /// v0.9.6 updateProfiles: the updates still out and what failed, shown
    /// together once all have ended.
    update_batch: (std::collections::HashSet<String>, Vec<Failure>),
    /// The batch's ids as its links were listed.
    import_order: Vec<String>,
    update_errors: std::collections::HashMap<String, String>,
    profile_saved: u64,
    forced_picks: std::collections::HashMap<String, String>,
    state_profile: Option<String>,
    last_theme: Instant,
    traffic_total: Option<[u64; 2]>,
    selections: crate::selection::Queue,
    unfolded: std::collections::HashSet<String>,
    group_order: Vec<String>,
    delays: crate::delay::State,
    /// widgets/icon.dart: group icons downloaded in the background.
    icons: std::sync::Arc<crate::group_icons::Fetcher>,
    /// IconSetsAction / IconRecordsDao, kept in icon-sets.json.
    icon_sets: std::sync::Arc<crate::icon_sets::IconSets>,
    icon_sets_revision: u64,
    icon_set_jobs: crate::icon_sets::Jobs,
    rates: crate::requests::Rates,
    locate_nonce: i32,
    native: Option<crate::event_core::Client>,
    event_rx: Option<Receiver<crate::event_core::Event>>,
    history: crate::history::History,
    /// requestsProvider: every connection of this run, open or closed.
    connection_log: crate::connection_log::ConnectionLog,
    /// The log revision the requests page last took.
    /// By page kind (DNS or connections), as each keeps a copy of its own.
    connection_log_sent: std::cell::Cell<Option<(bool, u64)>>,
    connection_context_sent: std::cell::Cell<Option<(bool, u64, u64)>>,
    /// What the last overview was gathered over.
    capture_overview_sent: std::cell::Cell<Option<(u64, u64, u64, u64, bool, bool)>>,
    /// Whether a decrypted connection is open or has a request in progress,
    /// so the request page keeps refreshing its requests.
    connection_mitm_unsettled: std::cell::Cell<bool>,
    /// app_icon_file results by process path, so each is extracted once.
    app_icons: std::cell::RefCell<std::collections::HashMap<String, Option<String>>>,
    rules_stale: std::cell::Cell<bool>,
    dns_sent: std::cell::Cell<Option<u64>>,
    http_sent: std::cell::Cell<Option<u64>>,
    history_detail: String,
    history_filter: String,
    last_poll: Instant,
    /// DAVConnectionController: (request id, result) of the latest ping.
    dav_ping: std::sync::Arc<std::sync::Mutex<(u64, Option<bool>)>>,
    dav_request: u64,
    backup_alert: (u64, String, String),
    update: std::sync::Arc<std::sync::Mutex<UpdateState>>,
    /// Cancels the download under way; each has its own.
    update_cancel: std::sync::Arc<AtomicBool>,
    update_attempt: u32,
    update_moves: u64,
    geo_updates: crate::resources::GeoUpdates,
    /// 全部更新's failures, shown together once every job it queued is done.
    resource_batch: Option<(std::collections::HashSet<String>, Vec<Failure>)>,
    /// A banner of the core's: cleared once its time is up (banner.dart).
    core_notice: Option<Instant>,
    emit_due: bool,
    error_message: String,
    settings_revision: u64,
    visible: bool,
    store: Store,
    settings: Settings,
    api: Option<Api>,
    child: Option<crate::event_core::CoreChild>,
    page: i32,
    proxy_picker: bool,
    group: String,
    search: String,
    proxy_query: String,
    proxy_search: std::cell::RefCell<crate::proxies::SearchCache>,
    proxies: Value,
    configs: Value,
    connections: Value,
    rules: Value,
    version: String,
    notices: Notices,
    #[cfg(test)]
    done: u64,
    previous: Option<(Instant, u64, u64)>,
    down: String,
    up: String,
    bars: VecDeque<u64>,
    upload_bars: VecDeque<u64>,
    download_bars: VecDeque<u64>,
    connected_since: Option<Instant>,
    probes: crate::probes::Probes,
    counter: crate::dashboard_cards::Counter,
    /// The core session, and the port and account `probes` sends the app's
    /// own requests through.
    probes_http: Option<(u64, u16, Option<String>)>,
    /// How many services the dashboard card has room for, and whether the
    /// sheet listing every one is open.
    shown_services: usize,
    services_open: bool,
    core_memory: Option<crate::api::MemoryStats>,
    memory_release: (i32, i64),
    memory_rx: Option<Receiver<(u64, Option<crate::api::MemoryStats>)>>,
    memory_epoch: u64,
    last_memory: Instant,
    /// memory_trend.dart _MemoryHistory, for the core session it was read in.
    memory_history: crate::memory_trend::History,
    memory_history_epoch: u64,
    memory_read: Option<Instant>,
    logs: VecDeque<crate::logs::Entry>,
    log_sequence: u64,
    log_reset: u64,
    log_stop: Arc<AtomicBool>,
    log_rx: Option<Receiver<String>>,
    native_log_running: bool,
    connected: bool,
    proxy_enabled: bool,
    /// mesh.status, read once a second while the tailnet is on; Err holds
    /// why it could not be read.
    tailnet: Option<std::result::Result<crate::tailscale::Status, String>>,
    tailnet_polled: Option<Instant>,
    /// TailnetSignIn: since when a login link is awaited, and the link before it.
    tailnet_sign_in: Option<(Instant, String)>,
    /// tailnetTargetsProvider: the current profile's groups and nodes.
    tailnet_targets: Vec<(String, String, String)>,
    /// The current profile's name and its pick, read with the targets.
    tailnet_profile: Option<(String, Option<String>)>,
    tailnet_peer: Option<String>,
    tailnet_ping: Option<(String, Option<String>)>,
    tailnet_ping_rx: Option<mpsc::Receiver<(String, String)>>,
    /// database/usage.dart: opened on first use.
    usage_db: Option<std::sync::Arc<std::sync::Mutex<crate::usage::Db>>>,
    /// core_manager.dart _usageTimer: the last take.
    usage_taken: Option<Instant>,
    /// A take in hand; it answers whether a batch was stored.
    usage_rx: Option<mpsc::Receiver<std::result::Result<bool, String>>>,
    /// UsageAction._stopOwed: a usage.stop not yet delivered.
    usage_stop_owed: bool,
    /// Whether a core of ours that records usage was there at the last tick.
    usage_present: bool,
    usage_ui: crate::usage_ui::State,
    usage_view: Option<crate::usage_ui::View>,
    usage_dirty: bool,
    usage_recent: Option<crate::usage_ui::Recent>,
    usage_recent_dirty: bool,
    /// The name switched to, the address saved on success, and the answer.
    tailnet_exit: Option<(String, String, mpsc::Receiver<std::result::Result<(), String>>)>,
    on_demand: crate::on_demand::Status,
    /// setup_tun.dart TunDisabled (v0.9.7 4b96085, 8817fa5): TUN authorization failed
    /// in this run. The saved switch stays; the core runs without TUN until asked again.
    tun_denied: bool,
    loading: &'static str,
    /// What the last build of the active profile ignored (source_restrict),
    /// and the (profile, count) last told.
    ignored_pending: std::cell::Cell<Option<usize>>,
    ignored_shown: (String, usize),
    /// CoreAction._lastNetwork: the uplink of the last network report.
    last_uplink: Option<Option<String>>,
    /// What the current suspension parked; None when not parked.
    on_demand_park: Option<crate::on_demand::Park>,
    on_demand_request: Option<mpsc::Receiver<crate::on_demand::Permission>>,
    /// LocationPermissions._autoRequested.
    on_demand_asked: bool,
    /// live_status.dart CoreStatus.connecting: a start or restart in hand.
    core_starting: bool,
    /// v0.9.4 8298573 coreStopReason: why the core stopped, kept until it
    /// runs again or the user disconnects.
    core_stop_reason: String,
    mitm: Option<crate::mitm::proxy::Proxy>,
    /// The Concord core's capture, when that core decrypts in the proxy's place.
    core_mitm: Option<Arc<crate::mitm::feed::CoreFeed>>,
    mitm_status: String,
    /// A Concord core stands ready to run.
    concord_present: bool,
    mitm_trusted: bool,
    /// The saved CA's details, read without its key.
    mitm_certificate: Option<crate::mitm::MitmCertificate>,
    mitm_rows: Vec<MitmRow>,
    mitm_detail: Option<Arc<crate::mitm::detail::Detail>>,
    /// What mitm_detail was read from.
    mitm_detail_exchange: Option<crate::mitm::MitmExchange>,
    module_exits: Option<Arc<crate::configuration::ModuleExits>>,
    /// The profile and tailnet module_exits was read for.
    module_exits_of: Option<(String, bool)>,
    mitm_body_view: Option<Arc<crate::mitm::hex::View>>,
    mitm_body_sequence: u64,
    mitm_detail_id: String,
    mitm_menu: crate::mitm::exchange_rule::Menu,
    mitm_revision: u64,
    last_mitm: Instant,
}

pub fn run(
    store: Store,
    settings: Settings,
    rx: Receiver<Command>,
    tx: SyncSender<Snapshot>,
    quit: Arc<AtomicBool>,
) {
    let icons = crate::group_icons::shared(&store.dir);
    let icon_sets = std::sync::Arc::new(crate::icon_sets::IconSets::load(&store.dir));
    let probes = crate::probes::Probes::new(&store.dir);
    let mut worker = Worker {
        icons,
        icon_sets,
        icon_sets_revision: 0,
        icon_set_jobs: Default::default(),
        mitm_modules: crate::mitm::manager::Manager::new(store.dir.clone()),
        core_mitm: None,
        module_rules_live: None,
        configuration_view: 0,
        configuration_custom_section: "proxy-groups".into(),
        configuration_custom_rows: Vec::new(),
        configuration_custom_token: String::new(),
        configuration_custom_overview: Default::default(),
        configuration_delete_revision: 0,
        configuration_delete: Vec::new(),
        custom_import_revision: 0,
        custom_import_prompt: Vec::new(),
        custom_import_download: None,
        custom_import_pending: None,
        configuration_taken_names: Vec::new(),
        configuration_group_context: String::new(),
        proxy_core_revision: 0,
        proxy_core_reply: Vec::new(),
        core_helper: None,
        module_reader: crate::module_reader::Host::new(&store.dir),
        module_status_due: false,
        script_notice: None,
        rule_set_compiles: Default::default(),
        rule_sets_checked: false,
        rule_set_reply_revision: 0,
        rule_set_reply: Vec::new(),
        resource_downloads: Default::default(),
        auto_resources: Default::default(),
        last_resource_scan: Instant::now() - crate::subscriptions::CHECK_INTERVAL,
        configuration_targets: Vec::new(),
        configuration_exits: Default::default(),
        configuration_profile_id: String::new(),
        configuration_left_section: None,
        configuration_open: 0,
        configuration_saved: 0,
        document_file_load: false,
        file_edit: None,
        document_edit_id: String::new(),
        file_saved: 0,
        file_staged: 0,
        clipboard_revision: 0,
        clipboard_text: String::new(),
        age_request: None,
        age_request_revision: 0,
        document_revision: 0,
        document_title: String::new(),
        document: Default::default(),
        updates: crate::subscriptions::Jobs::new(quit.clone()),
        import_batch: Default::default(),
        update_batch: Default::default(),
        import_order: Vec::new(),
        update_errors: Default::default(),
        profile_saved: 0,
        forced_picks: Default::default(),
        state_profile: None,
        traffic_total: None,
        last_theme: Instant::now() - Duration::from_secs(3),
        selections: Default::default(),
        unfolded: Default::default(),
        group_order: Vec::new(),
        delays: Default::default(),
        rates: Default::default(),
        locate_nonce: 0,
        native: None,
        event_rx: None,
        history: Default::default(),
        connection_log: crate::connection_log::ConnectionLog::new(crate::connection_log::CAPACITY),
        connection_log_sent: std::cell::Cell::new(None),
        connection_context_sent: std::cell::Cell::new(None),
        capture_overview_sent: std::cell::Cell::new(None),
        connection_mitm_unsettled: std::cell::Cell::new(false),
        app_icons: Default::default(),
        rules_stale: std::cell::Cell::new(false),
        dns_sent: std::cell::Cell::new(None),
        http_sent: std::cell::Cell::new(None),
        history_detail: String::new(),
        history_filter: "全部".into(),
        last_poll: Instant::now(),
        dav_ping: Default::default(),
        dav_request: 0,
        backup_alert: (0, String::new(), String::new()),
        update: Default::default(),
        update_cancel: Default::default(),
        update_attempt: 0,
        update_moves: 0,
        geo_updates: Default::default(),
        resource_batch: None,
        core_notice: None,
        emit_due: false,
        error_message: String::new(),
        settings_revision: 1,
        visible: true,
        // SystemProxyQueue: only a start of this run is ever undone.
        proxy_enabled: false,
        tailnet: None,
        tailnet_polled: None,
        tailnet_sign_in: None,
        tailnet_targets: Vec::new(),
        tailnet_profile: None,
        tailnet_peer: None,
        tailnet_ping: None,
        tailnet_ping_rx: None,
        usage_db: None,
        usage_taken: None,
        usage_rx: None,
        usage_stop_owed: false,
        usage_present: false,
        usage_ui: Default::default(),
        usage_view: None,
        usage_dirty: true,
        usage_recent: None,
        usage_recent_dirty: true,
        tailnet_exit: None,
        on_demand: Default::default(),
        tun_denied: false,
        loading: "",
        ignored_pending: Default::default(),
        ignored_shown: Default::default(),
        last_uplink: None,
        on_demand_park: None,
        on_demand_request: None,
        on_demand_asked: false,
        core_starting: false,
        core_stop_reason: String::new(),
        store,
        settings,
        api: None,
        child: None,
        page: 0,
        proxy_picker: false,
        group: String::new(),
        search: String::new(),
        proxy_query: String::new(),
        proxy_search: Default::default(),
        proxies: Value::Null,
        configs: Value::Null,
        connections: Value::Null,
        rules: Value::Null,
        version: "未连接".into(),
        notices: Notices::default(),
        #[cfg(test)]
        done: 0,
        previous: None,
        down: "—".into(),
        up: "—".into(),
        bars: VecDeque::from(vec![0; 60]),
        upload_bars: VecDeque::from(vec![0; 60]),
        download_bars: VecDeque::from(vec![0; 60]),
        connected_since: None,
        probes,
        counter: Default::default(),
        probes_http: None,
        shown_services: 4,
        services_open: false,
        core_memory: None,
        memory_release: (0, 0),
        memory_rx: None,
        memory_epoch: 0,
        last_memory: Instant::now() - Duration::from_secs(3),
        memory_history: Default::default(),
        memory_history_epoch: 0,
        memory_read: None,
        logs: VecDeque::new(),
        log_sequence: 0,
        log_reset: 0,
        log_stop: Arc::new(AtomicBool::new(true)),
        log_rx: None,
        native_log_running: false,
        connected: false,
        mitm: None,
        mitm_status: "未启动".into(),
        mitm_trusted: false,
        concord_present: crate::concord_host::executable().is_some(),
        mitm_certificate: None,
        mitm_rows: Vec::new(),
        mitm_detail: None,
        mitm_detail_exchange: None,
        module_exits: None,
        module_exits_of: None,
        mitm_body_view: None,
        mitm_body_sequence: 0,
        mitm_detail_id: String::new(),
        mitm_menu: Default::default(),
        mitm_revision: 0,
        last_mitm: Instant::now() - Duration::from_secs(3),
    };
    worker.sync_module_reader();
    if !worker.settings.active_profile.is_empty() {
        if let Err(error) = worker.action("connect") {
            let result = if !worker.settings.auto_run_enabled() {
                worker.api = None;
                worker.stop_logs();
                worker.error_message.clear();
                Ok(())
            } else if worker.settings.managed_port.is_some()
                && crate::bootstrap::controller_port_free(&worker.settings.endpoint)
            {
                worker.action("start")
            } else {
                Err(error)
            };
            if let Err(error) = result {
                worker.error_message = error.to_string();
            }
        }
    }
    // launch/windows.rs: the switch shows the registry, Task Manager's
    // startup choice included. A path an older build wrote (quoted) or one
    // the program has moved from is rewritten without touching that choice.
    let result = (|| -> Result<()> {
        let executable = std::env::current_exe()?.to_string_lossy().into_owned();
        if platform::auto_launch_value()?.is_some_and(|value| value != executable) {
            platform::set_auto_launch_value(Some(&executable))?;
        }
        let enabled = crate::launch::autostart_enabled(crate::launch::ID, &executable);
        if enabled != worker.settings.auto_launch {
            let mut next = worker.settings.clone();
            next.auto_launch = enabled;
            worker.store.save_settings(&next)?;
            worker.settings = next;
        }
        Ok(())
    })();
    if let Err(error) = result {
        worker.error_message = format!("更新开机启动路径失败：{error}");
    }
    // settleUpdateDownloads.
    worker.clear_updates();
    worker.tick_theme();
    worker.tick_memory();
    if let Err(error) = worker.refresh_on_demand() {
        worker.error_message = error.to_string();
    }
    worker.notices.answer(&worker.error_message);
    worker.emit(&tx, false);
    loop {
        if quit.load(Ordering::Relaxed) {
            break;
        }
        let mut emit = true;
        let wait = if worker.native.is_some()
            || worker.resource_downloads.active()
            || worker.icon_set_jobs.active()
            || worker.rule_set_compiles.active()
            || worker.updates.active()
            || worker.delays.active()
            || worker.update_active()
            || worker.selections.active()
            || worker.memory_rx.is_some()
            || (worker.visible && worker.page == 0 && worker.probes.busy())
        {
            Duration::from_millis(100)
        } else if worker.memory_trending() {
            // memory_trend.dart delay: the next reading, at most five seconds off.
            worker.memory_history.delay(Instant::now()).clamp(Duration::from_millis(50), Duration::from_secs(2))
        } else {
            Duration::from_secs(if worker.visible {
                if worker.page == 3 {
                    1
                } else {
                    2
                }
            } else {
                15
            })
        };
        match rx.recv_timeout(wait) {
            Ok(Command::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                worker.stop_mitm();
                if worker.proxy_enabled && crate::system_proxy::stop() {
                    worker.proxy_enabled = false;
                }
                break;
            }
            Ok(command) => {
                worker.error_message.clear();
                worker.notices.asked();
                let local = match &command {
                    Command::Choose(_)
                    | Command::Group(_)
                    | Command::Search(_)
                    | Command::ProxyPicker(_, _, _)
                    | Command::Import(..)
                    | Command::ImportLinks(_)
                    | Command::AgeKey(_, _)
                    | Command::SaveProfile(_, _, _, _, _, _, None, _)
                    | Command::ClearError => true,
                    Command::Profile(_, action) if action == "update" => true,
                    // Node form checks run while the form stays editable.
                    Command::Configuration(action, _)
                        if matches!(
                            action.as_str(),
                            "proxy-validate" | "group-filters-validate" | "share-link-encode" | "share-link-decode"
                        ) =>
                    {
                        true
                    }
                    Command::Action(action)
                        if matches!(
                            action.as_str(),
                            "test-group"
                                | "test-all-groups"
                                | "hotkey-copy-env"
                        ) =>
                    {
                        true
                    }
                    Command::Tool(action, _) => action.starts_with("module-") || matches!(
                        action.as_str(),
                        "proxy-toggle"
                            | "proxy-option"
                            | "proxy-locate"
                            | "request-preferences"
                            | "dashboard-preferences"
                            | "log-column-widths"
                            | "dashboard-cards"
                            | "dashboard-slot"
                            | "dashboard-memory-trend"
                            | "dashboard-status"
                            | "dashboard-probes"
                            | "dashboard-services"
                            | "dashboard-check"
                            | "release-memory"
                            | "group-test"
                            | "node-test"
                            | "group-choose"
                            | "auto-launch"
                            | "startup-preferences"
                            | "traffic-scope"
                            | "external-editor"
                            | "theme-mode"
                            | "appearance"
                            | "requests"
                            | "on-demand"
                            | "on-demand-network"
                            | "on-demand-permission"
                            | "on-demand-location-settings"
                            | "loopback"
                            | "core-hosts"
                            | "ports"
                            | "ports-reset"
                            | "append-system-dns"
                            | "mitm"
                            | "mitm-enable"
                            | "mitm-hostname"
                            | "mitm-capture"
                            | "mitm-capture-entries"
                            | "mitm-option"
                            | "mitm-generate"
                            | "mitm-export-ca"
                            | "mitm-regenerate"
                            | "mitm-trust"
                            | "mitm-trust-check"
                            | "mitm-untrust"
                            | "mitm-refresh"
                            | "mitm-exchange"
                            | "mitm-body"
                            | "mitm-body-copy64"
                            | "mitm-body-discard"
                            | "mitm-copy"
                            | "mitm-copy-link"
                            | "mitm-export"
                            | "mitm-rule"
                            | "log-output"
                            | "proxy-behavior"
                            | "hotkey-save"
                            | "hotkey-remove"
                            | "tray-error"
                            | "client-error"
                            | "usage"
                    ),
                    _ => false,
                };
                worker.core_starting = matches!(&command, Command::Connect(_))
                    || matches!(&command, Command::Action(a) if a == "start" || a == "restart-core");
                worker.loading = loading_tag(&command);
                if !local {
                    worker.emit(&tx, true);
                }
                if let Err(error) = worker.command(command) {
                    if worker.core_starting && !worker.connected {
                        worker.core_stop_reason = error.to_string();
                    }
                    worker.error_message = error.to_string();
                    worker.push_log(format!("[客户端] {error:#}"));
                }
                worker.core_starting = false;
                worker.loading = "";
                #[cfg(test)]
                {
                    worker.done += 1;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                emit = false;
                if worker.api.is_some()
                    && worker.last_poll.elapsed()
                        >= Duration::from_secs(if worker.visible {
                            if worker.page == 3 {
                                1
                            } else {
                                2
                            }
                        } else {
                            15
                        })
                {
                    emit = true;
                    if let Err(error) = worker.poll() {
                        #[cfg(test)]
                        eprintln!("test controller poll failed: {error:#}");
                        worker.delays.cancel();
                        worker.selections.clear();
                        worker.core_stop_reason = error.to_string();
                        worker.error_message = error.to_string();
                        // Told as the connection goes, not at every poll
                        // of a controller that stays away.
                        if !worker.connected {
                            worker.notices.heard(&worker.error_message);
                        }
                        worker.connected = false;
                        worker.down = "—".into();
                        worker.up = "—".into();
                        worker.previous = None;
                    }
                }
            }
        }
        if quit.load(Ordering::Relaxed) {
            break;
        }
        emit |= worker.tick_tailnet();
        emit |= worker.tick_usage();
        match worker.tick_on_demand() {
            Ok(changed) => emit |= changed,
            Err(error) => {
                worker.error_message = error.to_string();
                emit = true;
            }
        }
        match worker.flush_selections(false) {
            Ok(changed) => emit |= changed,
            Err(error) => {
                worker.error_message = error.to_string();
                worker.push_log(format!("[客户端] {error:#}"));
                emit = true;
            }
        }
        if let Some(child) = worker.child.as_mut() {
            if let Ok(Some(code)) = child.try_wait() {
                worker.error_message = format!("本客户端启动的内核已退出 ({code})，请检查 data/core.log");
                worker.core_stop_reason = format!("内核已退出 ({code})");
                worker.connected = false;
                worker.memory_epoch = worker.memory_epoch.wrapping_add(1);
                worker.delays.cancel();
                worker.selections.clear();
                worker.child = None;
                worker.stop_logs();
                worker.api = None;
                worker.native = None;
                worker.event_rx = None;
                emit = true;
                if worker.proxy_enabled {
                    if crate::system_proxy::stop() {
                        worker.proxy_enabled = false;
                    } else {
                        worker.error_message = format!("{}；关闭系统代理失败", worker.error_message);
                    }
                }
            }
        }
        match worker.tick_updates() {
            Ok(changed) => emit |= changed,
            Err(error) => {
                worker.error_message = error.to_string();
                emit = true;
            }
        }
        match worker.tick_resource_downloads() {
            Ok(changed) => emit |= changed,
            Err(error) => {
                worker.error_message = error.to_string();
                emit = true;
            }
        }
        match worker.tick_icon_sets() {
            Ok(changed) => emit |= changed,
            Err(error) => {
                worker.error_message = error.to_string();
                emit = true;
            }
        }
        match worker.tick_mitm_modules() {
            Ok(changed)=>emit|=changed,
            Err(error)=>{worker.error_message=error.to_string();emit=true;}
        }
        emit |= worker.tick_update();
        emit |= worker.tick_memory();
        emit |= worker.tick_theme();
        emit |= worker.tick_probes();
        emit |= worker.tick_counts();
        emit |= worker.tick_ignored_inbounds();
        emit |= worker.delays.tick();
        let logs_changed = worker.drain_logs();
        let changed = worker.drain_events();
        worker.tick_resource_batch();
        let emit = emit | std::mem::take(&mut worker.emit_due);
        if emit
            || (logs_changed && worker.visible && worker.page == 5)
            || (changed && worker.visible && matches!(worker.page, 0 | 1 | 15 | 16))
        {
            worker.notices.answer(&worker.error_message);
            worker.emit(&tx, false);
        }
    }
    if let Err(error) = worker.flush_selections(true) {
        eprintln!("提交待选代理失败：{error:#}");
    }
    worker.delays.cancel();
    worker.update_cancel.store(true, Ordering::Relaxed);
    worker.updates.shutdown();
    worker.stop_logs();
    worker.usage_collect_last();
    if let Some(mut child) = worker.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    // SystemProxyQueue.close: only a start of this run is undone.
    if worker.proxy_enabled && !crate::system_proxy::stop() {
        eprintln!("关闭系统代理失败");
    }
    // Only a core started by this process is stopped; externally connected cores are untouched.
}

impl Worker {
    fn queue_update(&mut self, profile: crate::store::Profile, new: bool) -> Result<()> {
        let id = profile.id.clone();
        self.updates.enqueue(crate::subscriptions::Request {
            profile,
            new,
            automatic: false,
            links: Vec::new(),
        })?;
        self.update_errors.remove(&id);
        Ok(())
    }
    fn tick_updates(&mut self) -> Result<bool> {
        let mut changed = false;
        if let Some(completed) = self.updates.take() {
            let id = completed.request.profile.id.clone();
            let new = completed.request.new;
            let pending = completed.request.profile.clone();
            let batch = self.import_batch.0.remove(&id);
            let updating = !new && self.update_batch.0.remove(&id);
            let label = crate::link_import::label(completed.request.links.first().unwrap_or(&pending.source));
            let label = if new || pending.name.trim().is_empty() { label } else { pending.name.clone() };
            let result = if completed.superseded { Ok(()) } else { self.finish_update(completed) };
            match result {
                Ok(()) => {
                    self.update_errors.remove(&id);
                    if batch {
                        self.store.order_batch(&self.import_order)?;
                    }
                }
                // state.dart batchRun: the rest go on, the failures are shown together.
                Err(error) if batch => self.import_batch.1.push(Failure { label, message: error.to_string() }),
                Err(error) if updating => {
                    self.update_errors.insert(id, error.to_string());
                    self.update_batch.1.push(Failure { label, message: error.to_string() });
                }
                Err(error)
                    if new
                        && error
                            .downcast_ref::<crate::subscriptions::AgeSecretKeyRequired>()
                            .is_some() =>
                {
                    // profiles.dart _withAgeSecretKey: ask, then retry the same import.
                    self.age_request = Some(pending);
                    self.age_request_revision = self.age_request_revision.wrapping_add(1);
                }
                Err(error) => {
                    let message = error.to_string();
                    if !new {
                        self.update_errors.insert(id, message.clone());
                    }
                    self.error_message = message;
                }
            }
            if batch && self.import_batch.0.is_empty() && !self.import_batch.1.is_empty() {
                let failures = std::mem::take(&mut self.import_batch.1);
                self.notices.failures(failures);
            }
            if updating && self.update_batch.0.is_empty() && !self.update_batch.1.is_empty() {
                let failures = std::mem::take(&mut self.update_batch.1);
                self.notices.failures(failures);
            }
            changed = true;
        }
        if self.updates.needs_check(Instant::now()) {
            let profiles = self.store.profiles();
            self.updates.scan(
                profiles.as_ref().cloned().unwrap_or_default(),
                crate::subscriptions::unix_now(),
                Instant::now(),
            );
            profiles?;
            changed = true;
        }
        let proxy = self.local_proxy();
        changed |= self.tick_custom_import();
        changed |= self.tick_rule_sets();
        changed |= self
            .updates
            .start(self.store.dir.clone(), self.settings.clone(), proxy)?;
        changed |= self.tick_mitm();
        self.refresh_module_exits()?;
        // The helper core serves bursts of form edits, then goes away.
        if self
            .core_helper
            .as_ref()
            .is_some_and(|(_, used)| used.elapsed() > Duration::from_secs(120))
        {
            self.core_helper = None;
        }
        self.module_reader.rest();
        Ok(changed)
    }
    /// The owned core's local mixed port, for downloads made through it.
    /// The core's first `user:pass`, as upstream's findProxy sends it.
    fn proxy_credentials(&self) -> Option<String> {
        // MITM takes no connection that carries the host credential.
        if let Some(own) = self.native.as_ref().and_then(|core| core.host_credential()) {
            return Some(own.to_owned());
        }
        self.configs["authentication"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .filter(|auth| auth.contains(':'))
            .map(String::from)
            .or_else(|| self.settings.network.authentication.credentials().into_iter().next())
    }
    /// The mixed port as this app's own requests use it.
    fn own_proxy(&self, port: u16) -> String {
        let mut address = url::Url::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        if let Some((user, pass)) = self.proxy_credentials().as_deref().and_then(|auth| auth.split_once(':')) {
            let _ = address.set_username(user);
            let _ = address.set_password(Some(pass));
        }
        address.to_string()
    }
    fn local_proxy(&self) -> Option<String> {
        // common/http.dart findProxyForReader: DIRECT while suspended.
        if self.connected
            && self.on_demand_park.is_none()
            && url::Url::parse(&self.settings.endpoint)
                .ok()
                .is_some_and(|u| matches!(u.host_str(), Some("localhost" | "127.0.0.1")))
        {
            self.configs["mixed-port"]
                .as_u64()
                .or_else(|| self.configs["port"].as_u64())
                .filter(|p| *p > 0 && *p <= 65535)
                .and_then(|port| u16::try_from(port).ok())
                .map(|port| self.own_proxy(port))
        } else {
            None
        }
    }
    fn finish_update(&mut self, completed: crate::subscriptions::Completed) -> Result<()> {
        self.flush_selections(true)?;
        let downloaded = completed.result?;
        let request = completed.request;
        let mut profile = if request.new {
            request.profile.clone()
        } else {
            let current = self
                .store
                .profiles()?
                .into_iter()
                .find(|p| p.id == request.profile.id);
            let Some(current) = current else {
                return Ok(());
            };
            if current.source != request.profile.source {
                self.notices.info("来源已修改，已跳过旧下载");
                return Ok(());
            }
            current
        };
        if profile.name.trim().is_empty() {
            profile.name = downloaded.suggested_name.clone().unwrap_or_else(|| {
                url::Url::parse(&profile.source)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
                    .unwrap_or_else(|| profile.id.clone())
            });
        }
        let mut candidate = self.settings.clone();
        candidate.active_profile = profile.id.clone();
        let runtime = self.store.runtime_content(&candidate, &downloaded.bytes)?;
        if runtime != downloaded.runtime {
            bail!("下载期间配置设置发生变化，已保留旧配置，请重新更新");
        }
        let active = profile.id == self.settings.active_profile;
        let apply = active && self.child.is_some() && self.api.is_some();
        let old_runtime = if apply {
            Some(std::fs::read_to_string(
                self.store.dir.join("runtime.yaml"),
            )?)
        } else {
            None
        };
        if apply {
            if let Err(error) = self.reload_profile(&String::from_utf8_lossy(&runtime), &profile.id)
            {
                if let Some(old) = &old_runtime {
                    if self.reload_profile(old, &profile.id).is_err() {
                        bail!("更新内核失败且恢复失败，请重新应用旧配置");
                    }
                }
                return Err(error.context("更新未生效，已保留旧配置"));
            }
        }
        profile.last_update = Some(crate::subscriptions::unix_now());
        profile.subscription = downloaded.info;
        if let Err(error) = self.store.commit_profile(
            &profile,
            &downloaded.bytes,
            apply.then_some(runtime.as_slice()),
        ) {
            if let Some(old) = old_runtime {
                if self.reload_profile(&old, &profile.id).is_err() {
                    bail!("保存更新失败且恢复内核失败，请重新应用旧配置");
                }
            }
            return Err(error);
        }
        if !apply {
            self.refresh_referenced_profile(&profile.id);
        }
        if !apply && active && self.api.is_some() {
            self.notices.info("配置已更新；外部内核需手动点击应用");
        }
        if apply {
            if let Err(error) = self.poll() {
                self.error_message = error.to_string();
            }
        }
        Ok(())
    }
    fn delete_profile(&mut self, id: &str) -> Result<()> {
        let list = self.store.profiles()?;
        let target = list.iter().find(|p| p.id == id).context("配置不存在")?;
        let active = self.settings.active_profile == id;
        let next = list.iter().find(|p| p.id != id);
        let owned = self.child.is_some();
        let was_proxy = self.proxy_enabled;
        let old_settings = self.settings.clone();
        let old_runtime = if active && owned {
            Some(std::fs::read(self.store.dir.join("runtime.yaml"))?)
        } else {
            None
        };
        let mut settings = self.settings.clone();
        if active {
            settings.active_profile = next.map(|p| p.id.clone()).unwrap_or_default();
        }
        let runtime = if active && next.is_some() {
            let raw = crate::profile_ops::raw(&self.store, &settings.active_profile)?;
            let runtime = self.store.runtime_content(&settings, &raw)?;
            // Validate a candidate without touching the live runtime file.
            let path = self.store.dir.join("delete-candidate.yaml");
            std::fs::write(&path, &runtime)?;
            let result = crate::bootstrap::validate(
                &crate::bootstrap::bundled_core().context("缺少校验内核")?,
                &self.store.dir,
                &path,
            );
            let _ = std::fs::remove_file(&path);
            result?;
            Some(runtime)
        } else {
            None
        };
        if active && owned {
            if let Some(runtime) = &runtime {
                if let Err(error) =
                    self.reload_profile(&String::from_utf8_lossy(runtime), &settings.active_profile)
                {
                    if let Some(old) = &old_runtime {
                        self.reload_profile(
                            &String::from_utf8_lossy(old),
                            &self.settings.active_profile,
                        )
                        .context("切换失败，恢复旧内核配置也失败")?;
                    }
                    return Err(error.context("切换配置失败，未删除原配置"));
                }
            } else {
                self.action("stop")?;
            }
        }
        if let Err(error) =
            self.store
                .remove_profile(id, active.then_some(&settings), runtime.as_deref())
        {
            self.settings = old_settings;
            if active && owned {
                if let Some(old) = old_runtime {
                    if self.child.is_some() {
                        self.reload_profile(
                            &String::from_utf8_lossy(&old),
                            &self.settings.active_profile,
                        )
                        .context("删除失败，恢复旧内核也失败")?;
                    } else {
                        self.action("start").context("删除失败，重启旧内核也失败")?;
                        if was_proxy {
                            self.apply_system_proxy()?;
                        }
                    }
                }
            }
            return Err(error);
        }
        self.settings = settings;
        self.sync_profile_state()?;
        if active {
            self.settings_revision = self.settings_revision.wrapping_add(1);
        }
        if let (Some(core), Ok(number)) = (&self.native, id.parse::<i64>()) {
            if let Err(error) = core.call("profile.clearEffect", json!({"profile-id":number})) {
                self.push_log(format!(
                    "[客户端] 配置已删除，内核关联缓存清理失败：{error}"
                ));
            }
        }
        self.update_errors.remove(id);
        self.profile_saved = self.profile_saved.wrapping_add(1);
        if active && !owned && self.api.is_some() {
            self.notices.info("已删除配置；外部内核保持运行，切换需手动应用");
        }
        if active && owned && next.is_some() {
            if let Err(error) = self.poll() {
                self.error_message = error.to_string();
            }
        }
        Ok(())
    }
    fn api(&self) -> Result<Api> {
        self.api.clone().context("请先连接内核")
    }
    fn selected_for(&self, id: &str) -> Result<std::collections::HashMap<String, String>> {
        Ok(self
            .store
            .profiles()?
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.selected_map)
            .unwrap_or_default())
    }
    fn sync_profile_state(&mut self) -> Result<()> {
        if self.state_profile.as_deref() == Some(&self.settings.active_profile) {
            return Ok(());
        }
        let profile = self
            .store
            .profiles()?
            .into_iter()
            .find(|p| p.id == self.settings.active_profile)
            .unwrap_or_default();
        self.group = profile.current_group_name;
        self.unfolded = profile.unfold_set;
        self.forced_picks = profile.selected_map;
        self.state_profile = Some(self.settings.active_profile.clone());
        Ok(())
    }
    fn save_group_state(
        &mut self,
        group: String,
        unfolded: std::collections::HashSet<String>,
    ) -> Result<()> {
        self.store
            .update_proxy_state(&self.settings.active_profile, |p| {
                p.current_group_name = group.clone();
                p.unfold_set = unfolded.clone();
            })?;
        self.group = group;
        self.unfolded = unfolded;
        Ok(())
    }
    fn queue_proxy(&mut self, group: &str, name: &str) -> Result<()> {
        if !self.connected {
            bail!("请先连接内核");
        }
        let p = &self.proxies["proxies"][group];
        let kind = p["type"].as_str().unwrap_or("");
        if !crate::proxies::selectable(kind) {
            bail!("当前代理组无法选中");
        }
        if !p["all"]
            .as_array()
            .is_some_and(|members| members.iter().any(|n| n.as_str() == Some(name)))
        {
            bail!("节点已不存在，请刷新策略组");
        }
        let current = self
            .selections
            .value(group)
            .or_else(|| self.forced_picks.get(group).map(String::as_str))
            .unwrap_or("");
        let value = if crate::proxies::computed(kind) && current == name {
            ""
        } else {
            name
        };
        self.selections.push(group, value.into(), Instant::now());
        Ok(())
    }
    fn flush_selections(&mut self, all: bool) -> Result<bool> {
        let choices = self.selections.take(Instant::now(), all);
        let changed = !choices.is_empty();
        let mut first_error = None;
        for (group, value) in choices {
            if let Err(error) = self.choose_proxy(&group, &value) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(changed)
    }
    fn choose_proxy(&mut self, group: &str, value: &str) -> Result<()> {
        let p = &self.proxies["proxies"][group];
        let kind = p["type"].as_str().unwrap_or("");
        if !crate::proxies::selectable(kind) {
            bail!("当前策略组不支持手动选择");
        }
        if !p["all"]
            .as_array()
            .is_some_and(|members| members.iter().any(|n| n.as_str() == Some(value)))
            && !(value.is_empty() && crate::proxies::computed(kind))
        {
            bail!("节点已不存在，请刷新策略组");
        }
        let computed = crate::proxies::computed(kind);
        let old = if computed {
            self.forced_picks
                .get(group)
                .filter(|name| {
                    p["all"]
                        .as_array()
                        .is_some_and(|members| members.iter().any(|n| n.as_str() == Some(name)))
                })
                .cloned()
                .unwrap_or_default()
        } else {
            p["now"].as_str().unwrap_or("").into()
        };
        let api = self.api()?;
        let old_actual = p["now"].as_str().unwrap_or("").to_owned();
        // proxies.dart changeProxy: the pick it showed goes back.
        let response = match api.select(group, value) {
            Ok(response) => response,
            Err(error) => {
                self.push_log(format!("[客户端] 切换代理失败：{error:#}"));
                bail!("切换代理失败，已恢复上一次的选择");
            }
        };
        if let Err(error) = self
            .store
            .update_proxy_state(&self.settings.active_profile, |p| {
                p.selected_map.insert(group.into(), value.into());
            })
        {
            api.select(group, &old)
                .context("保存选择失败，恢复内核选择也失败")?;
            return Err(error.context("保存选择失败，已恢复旧选择"));
        }
        self.forced_picks.insert(group.into(), value.into());
        self.probes.picked();
        self.proxies = api.get(&["proxies"])?;
        *self.proxy_search.get_mut() = Default::default();
        let changed = response["changed"].as_bool().unwrap_or_else(|| {
            self.proxies["proxies"][group]["now"].as_str().unwrap_or("") != old_actual
        });
        if changed {
            if let Err(error) = api.after_selection(self.settings.proxy_behavior.close_connections)
            {
                self.push_log(format!("[客户端] 节点选择已生效，连接处理失败：{error}"));
            }
        }
        Ok(())
    }
    /// setup.dart requestAdmin before a core of ours starts with the TUN
    /// on: the helper is installed with one UAC prompt if it is not ready;
    /// a refusal turns the switch off (tunAuthorizationFailed) and the core
    /// starts without it.
    /// The core the helper is installed for and starts: Concord behind the
    /// stage 1 switch (UPSTREAM_SYNC.md), otherwise the Go event core.
    fn event_core_executable(&self) -> Result<std::path::PathBuf> {
        match crate::concord_host::executable() {
            Some(concord) => Ok(concord),
            None => crate::event_core::bundled().context("缺少 core/FlClashCore.exe 事件内核，请检查程序包"),
        }
    }
    /// The profile the core runs: TUN stays off while this run's authorization failed.
    fn runtime_for(&self, settings: &crate::store::Settings) -> Result<std::path::PathBuf> {
        let path = if self.tun_denied && settings.network.tun_enable {
            let mut settings = settings.clone();
            settings.network.tun_enable = false;
            self.store.runtime(&settings)
        } else {
            self.store.runtime(settings)
        }?;
        self.ignored_pending.set(Some(crate::source_restrict::last().1));
        Ok(path)
    }
    /// app_manager.dart _showIgnoredInbounds: an apply of the active
    /// profile that ignored a subscription's inbounds says so, once until
    /// the profile or the count changes; tapping it opens the profile.
    fn tick_ignored_inbounds(&mut self) -> bool {
        let Some(count) = self.ignored_pending.take() else {
            return false;
        };
        let key = (self.settings.active_profile.clone(), count);
        if self.ignored_shown == key {
            return false;
        }
        self.ignored_shown = key;
        if count == 0 {
            return false;
        }
        self.notices.offer(
            crate::banners::Level::Warning,
            format!("已忽略此订阅的 {count} 个入站，可在订阅设置中信任"),
            "edit-active-profile",
        );
        true
    }
    fn authorize_tun(&mut self) -> Result<()> {
        if !self.settings.network.tun_enable || self.tun_denied || crate::platform::is_elevated() {
            return Ok(());
        }
        let authorized = if self.settings.event_core {
            self.event_core_executable().and_then(|core| crate::helper_client::authorize(&core).map(|_| ()))
        } else {
            Err(anyhow::anyhow!("自定义 mihomo 内核需以管理员身份运行本程序"))
        };
        if let Err(error) = authorized {
            // disableTunThisRun: only this run goes without TUN; the saved choice stays.
            self.tun_denied = true;
            self.notices.error(format!("虚拟网卡授权失败，本次运行不使用虚拟网卡。{error:#}"));
        }
        Ok(())
    }
    fn reload_profile(&self, payload: &str, id: &str) -> Result<()> {
        self.api()?.reload_profile(
            payload,
            &self.selected_for(id)?,
            &self.selected_for(&self.settings.active_profile)?,
        )?;
        if let Some(proxy) = &self.mitm {
            proxy.event("profile-reloaded");
        }
        // A reload may have put another rule where a connection's stood.
        self.rules_stale.set(true);
        Ok(())
    }
    fn command(&mut self, command: Command) -> Result<()> {
        let barrier = match &command {
            Command::Connect(_)
            | Command::Profile(_, _)
            | Command::SaveProfileFile(_, _)
            | Command::StageProfileFile(_, _)
            | Command::SaveProfile(_, _, _, _, _, _, Some(_), _) => true,
            Command::Configuration(action, _) => action == "custom-save",
            Command::Action(action) => matches!(
                action.as_str(),
                "connect"
                    | "disconnect"
                    | "setup"
                    | "start"
                    | "stop"
                    | "enable-events"
                    | "test-group"
                    | "test-all-groups"
                    | "hotkey-start"
                    | "hotkey-cycle-mode"
            ),
            Command::Tool(action, _) => matches!(
                action.as_str(),
                "save-overrides"
                    | "network"
                    | "controller"
                    | "save-app-override"
                    | "save-general"
                    | "backup"
                    | "backup-upstream"
                    | "restore"
                    | "dav-backup"
                    | "dav-backup-upstream"
                    | "dav-save"
                    | "dav-delete"
                    | "dav-file"
                    | "restore-strategy"
                    | "update-auto"
                    | "developer-mode"
                    | "update-channel"
                    | "locale"
                    | "dav-restore"
                    | "node-test"
                    | "group-test"
            ),
            _ => false,
        };
        if barrier {
            self.flush_selections(true)?;
        }
        match command {
            Command::Configuration(action, args) => self.configuration_command(&action, &args)?,
            Command::LoadProfileFile(id, path) => {
                self.file_edit
                    .as_ref()
                    .filter(|e| e.id == id)
                    .context("编辑会话已失效，请重新打开配置文件")?;
                let text = crate::profile_ops::load_file(std::path::Path::new(&path))?;
                // edit.dart _uploadProfileFile -> saveFile -> validateProfile:
                // an encrypted file or a share-link list becomes the config draft.
                let profile = self
                    .store
                    .profiles()?
                    .into_iter()
                    .find(|p| p.id == id)
                    .context("配置不存在")?;
                let text = crate::subscriptions::plaintext_config(
                    &self.store.dir,
                    &profile,
                    text.into_bytes(),
                )
                .and_then(|bytes| String::from_utf8(bytes).context("配置不是 UTF-8 文本"))?;
                self.document = Arc::new(text);
                self.document_edit_id = id;
                self.document_file_load = true;
                self.document_revision = self.document_revision.wrapping_add(1);
            }
            Command::SaveProfileFile(id, text) => self.save_profile_file(&id, &text)?,
            Command::StageProfileFile(id, text) => {
                self.check_profile_file(&id, &text)?;
                self.file_staged = self.file_staged.wrapping_add(1);
            }
            Command::SaveProfile(id, name, source, auto, minutes, age_key, file, trust) => {
                let old = self
                    .store
                    .profiles()?
                    .into_iter()
                    .find(|p| p.id == id)
                    .context("配置不存在")?;
                let mut saved = old.clone();
                Store::configure_profile_value(&mut saved, &name, &source, auto, &minutes)?;
                if !saved.custom {
                    saved.age_secret_key = age_key.trim().into();
                }
                // edit.dart: only a subscription shows "信任此订阅".
                if let Some(trust) = trust.filter(|_| !saved.custom && saved.remote()) {
                    saved.trust_inbounds = trust;
                }
                if !old.custom
                    && old.name != saved.name
                    && self
                        .store
                        .profiles()?
                        .iter()
                        .any(|p| p.id != id && !p.custom && p.name == saved.name)
                {
                    bail!("配置名称与已有订阅重复，请使用不同名称");
                }
                // profile.saveFile first: a rejected file leaves the settings too.
                if let Some(text) = &file {
                    self.save_profile_file(&id, text)?;
                }
                let mut profiles = self.store.profiles()?;
                *profiles
                    .iter_mut()
                    .find(|p| p.id == id)
                    .context("配置不存在")? = saved.clone();
                let mut edits = Vec::new();
                if !old.custom && old.name != saved.name {
                    if profiles
                        .iter()
                        .any(|p| p.id != id && !p.custom && p.name == saved.name)
                    {
                        bail!("配置名称与已有订阅重复，请使用不同名称");
                    }
                    for p in profiles.iter().filter(|p| p.custom) {
                        let raw = crate::profile_ops::raw(&self.store, &p.id)?;
                        if let Some(raw) = crate::custom_profiles::rename_subscription(
                            &raw,
                            &old.name,
                            &saved.name,
                        )? {
                            edits.push((p.id.clone(), raw));
                        }
                    }
                }
                self.commit_configuration_files(self.settings.clone(), profiles, edits)?;
                if file.is_none()
                    && (old.source != saved.source || old.age_secret_key != saved.age_secret_key)
                {
                    self.queue_update(saved, false)?;
                }
                self.profile_saved = self.profile_saved.wrapping_add(1);
            }
            Command::Connect(settings) => {
                if self.child.is_some()
                    && (settings.endpoint != self.settings.endpoint
                        || settings.secret != self.settings.secret)
                {
                    bail!("更改控制器地址或密钥前，请先停止本客户端的内核");
                }
                let mut api = Api::new(&settings.endpoint, &settings.secret)?;
                if let Some(core) = &self.native {
                    api = api.with_events(core.clone());
                }
                self.settings.endpoint = settings.endpoint;
                self.settings.secret = settings.secret;
                self.settings.core_path = settings.core_path;
                self.settings.dark = settings.dark;
                self.settings_revision += 1;
                self.store.save_settings(&self.settings)?;
                self.delays.cancel();
                self.memory_epoch = self.memory_epoch.wrapping_add(1);
                self.core_memory = None;
                self.last_memory = Instant::now() - Duration::from_secs(3);
                self.stop_logs();
                self.api = Some(api);
                self.previous = None;
                self.connected = false;
                self.proxies = Value::Null;
                *self.proxy_search.get_mut() = Default::default();
                self.connections = Value::Null;
                self.rules = Value::Null;
                self.poll()?;
                self.refresh_mitm();
                self.sync_logs();
            }
            Command::ProxyPicker(open, group, query) => {
                self.proxy_picker = open;
                if open || matches!(self.page, 0 | 1) {
                    self.search = if open {
                        String::new()
                    } else {
                        query.to_lowercase()
                    };
                }
                if open {
                    if !group.is_empty() && self.groups().contains(&group) {
                        self.save_group_state(group, self.unfolded.clone())?;
                    }
                    // Publish the existing cache first; refresh at the normal worker tick.
                    self.last_poll = Instant::now() - Duration::from_secs(2);
                }
            }
            Command::Navigate(page) => {
                if self.page == 21 && page != 21 { self.mitm_body_view = None; }
                // _UsageViewState.didStartPolling: shown afresh, it takes at once.
                if page == 31 && !matches!(self.page, 31 | 32) {
                    self.usage_action("open", "")?;
                }
                self.page = page;
                self.module_exits_of = None;
                if page == 20 || (matches!(page, 11 | 12 | 18 | 19) && self.store.dir.join("mitm/modules.json").is_file()) {
                    self.mitm_modules.command("module-list",&[])?;
                }
                if matches!(page, 11 | 18) {
                    self.refresh_mitm_trust();
                }
                self.proxy_picker = false;
                self.search = if page == 1 {
                    self.proxy_query.clone()
                } else {
                    String::new()
                };
                self.history_filter = "全部".into();
                self.history_detail.clear();
                self.sync_logs();
                if page == 12 {
                    self.load_resources()?;
                }
                if self.api.is_some() {
                    if page == 5 || (page == 1 && self.proxies["proxies"].is_object()) {
                        self.last_poll = Instant::now() - Duration::from_secs(2);
                    } else {
                        self.poll()?;
                    }
                }
                if page == 9 {
                    self.settings_revision += 1;
                }
            }
            Command::Theme(dark) => {
                self.settings.dark = dark;
                self.settings.theme_mode = Some(if dark { "dark" } else { "light" }.into());
                self.settings_revision += 1;
                self.store.save_settings(&self.settings)?;
            }
            Command::Visible(visible) => {
                self.visible = visible;
                if !visible {
                    self.connections = Value::Null;
                    self.rules = Value::Null;
                } else if self.api.is_some() {
                    self.poll()?;
                    self.sync_logs();
                }
            }
            Command::CloseToTray(value) => {
                self.settings.close_to_tray = value;
                self.store.save_settings(&self.settings)?;
            }
            Command::ClearError => {
                self.error_message.clear();
            }
            Command::Mode(mode) => {
                if !matches!(mode.as_str(), "rule" | "global" | "direct") {
                    bail!("无效出站模式");
                }
                self.api()?.patch(json!({"mode":mode}))?;
                self.poll()?;
            }
            Command::Group(group) => {
                self.save_group_state(group, self.unfolded.clone())?;
            }
            Command::Search(search) => {
                self.search = search.to_lowercase();
                if self.page == 1 && !self.proxy_picker {
                    self.proxy_query = self.search.clone();
                }
            }
            Command::Choose(name) => {
                self.queue_proxy(&self.displayed_group(), &name)?;
            }
            Command::AgeKey(id, key) => {
                let Some(mut profile) = self.age_request.take().filter(|p| p.id == id) else {
                    bail!("该导入已结束，请重新添加配置");
                };
                if !key.trim().is_empty() {
                    profile.age_secret_key = key.trim().into();
                    self.queue_update(profile, true)?;
                }
            }
            Command::ImportLinks(text) => {
                let held = self.store.profiles()?.into_iter().map(|p| p.source).filter(|s| !s.is_empty()).collect();
                let parsed = crate::link_import::parse(&text, &held);
                let issue = crate::link_import::issue(&parsed, true);
                if !issue.is_empty() {
                    bail!(issue);
                }
                // The share links among them make up one profile, in the
                // place of the first.
                let links: Vec<String> =
                    parsed.entries.iter().filter(|l| crate::link_import::is_share_link(l)).cloned().collect();
                let first = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
                let mut count = 0;
                if self.import_batch.0.is_empty() {
                    self.import_order.clear();
                }
                for (index, entry) in parsed.entries.iter().enumerate() {
                    let shared = crate::link_import::is_share_link(entry);
                    if shared && links.first() != Some(entry) {
                        continue;
                    }
                    let id = (first + index as u128).to_string();
                    self.updates.enqueue(crate::subscriptions::Request {
                        profile: crate::store::Profile {
                            id: id.clone(),
                            source: if shared { String::new() } else { entry.clone() },
                            auto_update: !shared,
                            ..Default::default()
                        },
                        new: true,
                        automatic: false,
                        links: if shared { links.clone() } else { Vec::new() },
                    })?;
                    self.import_order.push(id.clone());
                    self.import_batch.0.insert(id);
                    count += 1;
                }
            }
            Command::Import(name, source, age_secret_key) => {
                if source.trim().is_empty() {
                    bail!("请输入订阅 URL 或本地 YAML 文件路径");
                }
                let source = source.trim().trim_matches('"').to_owned();
                if crate::link_import::is_share_link(&source) {
                    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos().to_string();
                    self.updates.enqueue(crate::subscriptions::Request {
                        profile: crate::store::Profile { id, name: name.trim().into(), auto_update: false, ..Default::default() },
                        new: true,
                        automatic: false,
                        links: vec![source],
                    })?;
                    return Ok(());
                }
                let remote = url::Url::parse(&source).is_ok_and(|u| {
                    matches!(u.scheme(), "http" | "https") && u.host_str().is_some()
                });
                let profile = crate::store::Profile {
                    id: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_nanos()
                        .to_string(),
                    name: name.trim().into(),
                    source,
                    auto_update: remote,
                    age_secret_key: age_secret_key.trim().into(),
                    ..Default::default()
                };
                self.queue_update(profile, true)?;
            }
            Command::Profile(id, action) => {
                let profile = self
                    .store
                    .profiles()?
                    .into_iter()
                    .find(|p| p.id == id)
                    .context("配置不存在")?;
                if action == "preview" || action == "edit-file" {
                    self.document_file_load = false;
                    let text = if action == "edit-file" {
                        let (edit, text) = crate::profile_ops::FileEdit::open(&self.store, &id)?;
                        self.file_edit = Some(edit);
                        self.document_edit_id = id.clone();
                        text
                    } else {
                        self.document_edit_id.clear();
                        crate::profile_ops::preview(&self.store, &self.settings, &id)?
                    };
                    self.document = Arc::new(text);
                    self.document_title = profile.name;
                    self.document_revision = self.document_revision.wrapping_add(1);
                } else if action == "delete" {
                    self.delete_profile(&id)?;
                } else if action == "update" {
                    self.queue_update(profile, false)?;
                } else if action == "apply" {
                    let old_runtime = std::fs::read(self.store.dir.join("runtime.yaml")).ok();
                    let mut candidate = self.settings.clone();
                    candidate.active_profile = id.clone();
                    self.delays.cancel();
                    let mut attempted_reload = false;
                    let result = (|| -> Result<()> {
                        let path = self.runtime_for(&candidate)?;
                        if self.api.is_some() {
                            let url = url::Url::parse(&self.settings.endpoint)?;
                            if !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
                                bail!("本地配置不能应用到远程内核");
                            }
                            // Send payload so it also works when the external core has a different working directory.
                            let payload = std::fs::read_to_string(path)?;
                            attempted_reload = true;
                            self.reload_profile(&payload, &id)?;
                        }
                        self.store.save_settings(&candidate)?;
                        Ok(())
                    })();
                    if let Err(error) = result {
                        if let Some(old) = old_runtime {
                            if attempted_reload {
                                self.reload_profile(
                                    &String::from_utf8_lossy(&old),
                                    &self.settings.active_profile,
                                )
                                .context("应用失败，恢复旧内核配置也失败")?;
                            }
                            self.store.write("runtime.yaml", &old)?;
                        }
                        return Err(error);
                    }
                    self.settings = candidate;
                    self.sync_profile_state()?;
                    if self.api.is_some() {
                        self.poll()?;
                    }
                }
            }
            Command::Close(id) => {
                self.api()?
                    .request(Method::DELETE, &["connections", &id], None)?;
                self.poll()?;
            }
            Command::Action(action) => self.action(&action)?,
            Command::Tool(action, args) => self.tool(&action, &args)?,
            Command::Shutdown => {}
        }
        Ok(())
    }
    fn action(&mut self, action: &str) -> Result<()> {
        match action {
            "hotkey-start" => {
                return self.action(if self.child.is_some() {
                    "stop"
                } else if self.connected {
                    "disconnect"
                } else {
                    "start"
                });
            }
            "hotkey-cycle-mode" => {
                let mode =
                    crate::hotkeys::next_mode(self.configs["mode"].as_str().unwrap_or("rule"));
                return self.command(Command::Mode(mode.into()));
            }
            "hotkey-copy-env" => {
                let port = self.configs["mixed-port"]
                    .as_u64()
                    .filter(|p| *p > 0)
                    .or_else(|| self.configs["port"].as_u64().filter(|p| *p > 0))
                    .context("内核未启用本地代理端口")?;
                self.clipboard_text = crate::hotkeys::proxy_env(u16::try_from(port)?);
                self.clipboard_revision = self.clipboard_revision.wrapping_add(1);
                self.notices.info(COPIED);
            }
            "test-all-groups" => {
                let api = self.api()?;
                self.proxies = api.get(&["proxies"])?;
                *self.proxy_search.get_mut() = Default::default();
                for group in self.groups() {
                    let targets = self.proxies["proxies"][&group]["all"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(|name| {
                            self.delays
                                .context
                                .resolve(&self.proxies["proxies"], name, &group)
                                .0
                        })
                        .collect();
                    self.delays.start(
                        &group,
                        targets,
                        api.clone(),
                        true,
                        self.settings.proxy_behavior.delay_timeout,
                    );
                }
            }
            "clear-recent" => {
                self.history.clear(false);
                self.connection_log.clear();
                self.history_detail.clear();
            }
            "clear-dns-cache" => {
                self.api()?.clear_dns_cache()?;
                self.notices.info("DNS缓存已清除");
            }
            "clear-dns" => {
                self.history.clear(true);
                self.history_detail.clear();
            }
            "enable-events" => {
                if self.child.is_some() {
                    self.action("stop")?;
                } else if self.api.is_some() {
                    bail!("请先断开外部控制器；事件内核需要由本客户端独立启动");
                }
                self.settings.event_core = true;
                self.store.save_settings(&self.settings)?;
                self.settings_revision += 1;
                self.action("start")?;
            }
            "setup" => {
                if self.child.is_some() {
                    bail!("请先停止本程序已经启动的内核");
                }
                self.stop_logs();
                self.api = None;
                self.connected = false;
                crate::bootstrap::initialize(&self.store, &mut self.settings)?;
                self.settings_revision += 1;
                self.action("start")?;
            }
            "detect-ip" => self.probes.refresh_ip(),
            "connect" => {
                let settings = self.settings.clone();
                return self.command(Command::Connect(settings));
            }
            "disconnect" => {
                self.memory_epoch = self.memory_epoch.wrapping_add(1);
                self.delays.cancel();
                self.stop_logs();
                self.stop_mitm();
                self.stop_system_proxy()?;
                self.api = None;
                self.connected = false;
                self.core_stop_reason.clear();
                self.previous = None;
                self.connected_since = None;
                self.proxies = Value::Null;
                *self.proxy_search.get_mut() = Default::default();
                self.connections = Value::Null;
                self.rules = Value::Null;
                self.down = "—".into();
                self.up = "—".into();
                self.notices.info("界面已断开连接，内核继续运行");
            }
            "refresh" => {
                if self.api.is_some() {
                    self.poll()?;
                }
            }
            "start" => {
                if self.settings.active_profile.is_empty() {
                    crate::bootstrap::initialize(&self.store, &mut self.settings)?;
                    self.settings_revision += 1;
                }
                if self.child.is_some() {
                    bail!("本客户端已经启动过内核，请先连接或检查 core.log");
                }
                let mut api = Api::new(&self.settings.endpoint, &self.settings.secret)?;
                // Refuse to launch a second core if a controller is already serving this address.
                if api.get(&["version"]).is_ok() {
                    bail!("此地址已有内核运行，请直接点击连接内核");
                }
                self.authorize_tun()?;
                self.sync_module_reader();
                self.refresh_mitm_trust();
                self.share_mitm_ca()?;
                let runtime = self.runtime_for(&self.settings)?;
                self.group_order = std::fs::read(&runtime)
                    .ok()
                    .and_then(|raw| serde_yaml::from_slice::<serde_yaml::Value>(&raw).ok())
                    .and_then(|yaml| {
                        yaml["proxy-groups"].as_sequence().map(|groups| {
                            groups
                                .iter()
                                .filter_map(|g| g["name"].as_str().map(str::to_owned))
                                .collect()
                        })
                    })
                    .unwrap_or_default();
                if !crate::bootstrap::controller_port_free(&self.settings.endpoint) {
                    bail!(
                        "控制器端口已被占用。已有内核请使用“连接”并核对 Secret，或更换控制器地址。"
                    );
                }
                // A core that reports nothing supports everything; Concord
                // reports its own as it starts.
                crate::core_capabilities::set(crate::core_capabilities::Capabilities::everything());
                // UPSTREAM_SYNC.md v0.9.6 stage 1: FLCLASH_RS_CONCORD starts
                // Concord in the Go event core's place.
                if let Some(executable) = crate::concord_host::executable().filter(|_| self.settings.event_core) {
                    let through_helper = crate::helper_client::readiness(&executable)
                        == crate::helper_client::Readiness::Ready;
                    let host = crate::concord_host::start(
                        &executable,
                        &self.store.dir,
                        &runtime,
                        &self.settings.endpoint,
                        &self.settings.secret,
                        self.settings.external_controller && self.settings.external_controller_cors,
                        self.settings.tailscale.open_inbound(),
                        json!(self.selected_for(&self.settings.active_profile)?),
                        self.settings.proxy_behavior.delay_timeout,
                        self.settings.mitm.capture,
                        through_helper,
                    )?;
                    api = api.with_events(host.client.clone());
                    self.native = Some(host.client);
                    self.event_rx = Some(host.events);
                    self.child = Some(host.child);
                } else if self.settings.event_core {
                    let executable = crate::event_core::bundled()
                        .context("缺少 core/FlClashCore.exe 事件内核，请检查程序包")?;
                    // HelperLauncherResolver: a ready helper starts the core.
                    let through_helper = crate::helper_client::readiness(&executable)
                        == crate::helper_client::Readiness::Ready;
                    let host = crate::event_core::start(
                        &executable,
                        &self.store.dir,
                        &runtime,
                        &self.settings.endpoint,
                        &self.settings.secret,
                        json!(self.selected_for(&self.settings.active_profile)?),
                        self.settings.proxy_behavior.delay_timeout,
                        through_helper,
                    )?;
                    api = api.with_events(host.client.clone());
                    self.native = Some(host.client);
                    self.event_rx = Some(host.events);
                    self.child = Some(host.child);
                } else {
                    self.child = Some(crate::event_core::CoreChild::Direct(platform::start_core(
                        &self.settings.core_path,
                        &self.store.dir,
                        &runtime,
                    )?));
                }
                self.api = Some(api);
                self.previous = None;
                let started = Instant::now();
                loop {
                    if self.poll().is_ok() {
                        break;
                    }
                    if let Some(child) = self.child.as_mut() {
                        if child.try_wait()?.is_some() {
                            self.child = None;
                            bail!("内核启动后退出，请检查数据目录 core.log");
                        }
                    }
                    if started.elapsed() > Duration::from_secs(15) {
                        bail!("内核未在 15 秒内就绪，请检查 core.log");
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                if self.native.is_none() {
                    self.api()?
                        .restore_selections(&self.selected_for(&self.settings.active_profile)?)?;
                }
                self.poll()?;
                self.module_status_due = true;
                self.module_rules_live = Some(self.mitm_live_key()?);
                self.refresh_mitm();
                // SystemProxyQueue.apply on start; a failure is reported
                // and leaves the core running, as upstream logs it.
                if let Err(error) = self.apply_system_proxy() {
                    self.notices.say(crate::banners::Level::Error, format!("{error:#}"));
                }
            }
            // live_status_deck.dart restartCore: a stopped card restarts the
            // core, a running one forces a restart of the core this client
            // started. An external core that answers is connected instead.
            "restart-core" => {
                if self.child.is_some() {
                    self.action("stop")?;
                } else if self.connected {
                    bail!("只能重启本客户端启动的内核");
                }
                let answers = Api::new(&self.settings.endpoint, &self.settings.secret)
                    .is_ok_and(|api| api.get(&["version"]).is_ok());
                if answers {
                    let settings = self.settings.clone();
                    return self.command(Command::Connect(settings));
                }
                self.action("start")?;
            }
            "stop" => {
                // actions/core.dart _relaunch / system.dart closeCore: the
                // last batches go first.
                self.usage_collect_last();
                let child = self.child.as_mut().context("只能停止本客户端启动的内核")?;
                child.kill().context("停止内核失败")?;
                child.wait()?;
                self.child = None;
                self.stop_mitm();
                self.stop_system_proxy()?;
                self.action("disconnect")?;
                self.native = None;
                self.event_rx = None;
            }
            "tun" => {
                // setTun (8817fa5): every TUN switch writes the saved setting.
                // A refused authorization disables TUN for this run only; the
                // saved setting and the switch stay on, and turning it on
                // again asks again.
                let next = !self.settings.network.tun_enable;
                self.tun_denied = false;
                self.settings.network.tun_enable = next;
                self.store.save_settings(&self.settings)?;
                self.settings_revision = self.settings_revision.wrapping_add(1);
                if !self.connected {
                    return Ok(());
                }
                let enabled = self.configs["tun"]["enable"].as_bool().unwrap_or(false);
                if !next {
                    if enabled {
                        self.api()?.patch(json!({"tun":{"enable":false}}))?;
                        self.poll()?;
                    }
                    return Ok(());
                }
                if enabled {
                    return Ok(());
                }
                // setup.dart requestAdmin: a core of ours without system
                // rights is first moved onto the helper service, installing
                // it with one UAC prompt (system.dart registerService), then
                // restarted through it.
                let direct = self.child.as_ref().is_some_and(|child| !child.through_helper());
                let refuse = |worker: &mut Self, message: String| -> Result<()> {
                    worker.tun_denied = true;
                    bail!(message)
                };
                if direct && self.settings.event_core && !crate::platform::is_elevated() {
                    let core = self.event_core_executable()?;
                    if let Err(error) = crate::helper_client::authorize(&core) {
                        return refuse(self, format!("虚拟网卡授权失败，本次运行不使用虚拟网卡。{error:#}"));
                    }
                    let system_proxy = self.proxy_enabled;
                    self.action("restart-core")?;
                    if system_proxy && !self.proxy_enabled {
                        self.apply_system_proxy()?;
                    }
                    if !self.child.as_ref().is_some_and(|child| child.through_helper()) {
                        return refuse(self, "虚拟网卡授权失败，本次运行不使用虚拟网卡。助手服务未能启动内核".into());
                    }
                }
                self.api()?.patch(json!({"tun":{"enable":true}}))?;
                self.poll()?;
                let now = self.configs["tun"]["enable"].as_bool().unwrap_or(false);
                let unauthorised = self.child.as_ref().is_some_and(|child| !child.through_helper())
                    && !crate::platform::is_elevated();
                if !now || unauthorised {
                    if now {
                        let _ = self.api()?.patch(json!({"tun":{"enable":false}}));
                        self.poll()?;
                    }
                    let message = if self.settings.event_core {
                        "虚拟网卡授权失败，本次运行不使用虚拟网卡。"
                    } else {
                        "虚拟网卡授权失败，本次运行不使用虚拟网卡。自定义 mihomo 内核需以管理员身份运行本程序"
                    };
                    return refuse(self, message.into());
                }
            }
            // system.dart updateSystemProxy: the switch is a setting; a
            // running core follows it, a stopped one takes it at start.
            "system-proxy" => {
                let next = !self.settings.network.system_proxy;
                let port = if next && self.connected && !self.on_demand.suspended {
                    let url = url::Url::parse(&self.settings.endpoint)?;
                    if !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
                        bail!("当前版本仅为本地内核设置系统代理");
                    }
                    Some(self.proxy_port().context("内核没有启用 HTTP 或 mixed 代理端口")?)
                } else {
                    None
                };
                if !next {
                    self.stop_system_proxy()?;
                }
                // proxy.dart (8817fa5): a failed start affects only this attempt and
                // leaves the saved switch as the user set it.
                let started = match (next, port) {
                    (true, Some(port)) => self.start_system_proxy(port),
                    _ => Ok(()),
                };
                self.settings.network.system_proxy = next;
                self.store.save_settings(&self.settings)?;
                self.settings_revision = self.settings_revision.wrapping_add(1);
                started?;
            }
            "close-all" => {
                self.api()?
                    .request(Method::DELETE, &["connections"], None)?;
                self.poll()?;
            }
            "clear-logs" => {
                self.logs.clear();
                self.log_reset = self.log_reset.wrapping_add(1);
            }
            "update-profiles" => {
                // profiles.dart updateProfiles: all start at once, a second
                // press while they run does nothing.
                if !self.update_batch.0.is_empty() {
                    return Ok(());
                }
                for profile in self.store.profiles()? {
                    if profile.remote() {
                        let id = profile.id.clone();
                        self.queue_update(profile, false)?;
                        self.update_batch.0.insert(id);
                    }
                }
            }
            "test-group" => {
                let api = self.api()?.clone();
                let group = self.displayed_group();
                let all = &self.proxies["proxies"];
                all[&group]["all"].as_array().context("请先选择策略组")?;
                let hits = crate::proxies::group_query(all, &group, &self.search);
                let targets = crate::proxies::matching_names(all, &group, hits.as_deref())
                    .into_iter()
                    .map(|name| self.delays.context.resolve(all, name, &group).0)
                    .collect();
                self.delays.start(
                    &group,
                    targets,
                    api,
                    true,
                    self.settings.proxy_behavior.delay_timeout,
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn mixed_port(&self) -> Option<u16> {
        self.configs["mixed-port"]
            .as_u64()
            .filter(|port| *port > 0)
            .or_else(|| self.configs["port"].as_u64().filter(|port| *port > 0))
            .and_then(|port| u16::try_from(port).ok())
    }

    /// The Concord core this app runs decrypts by itself.
    fn core_decrypts(&self) -> bool {
        self.child.is_some() && self.native.as_ref().is_some_and(|core| core.is_concord())
    }

    fn mitm_running(&self) -> bool {
        self.mitm.is_some() || self.core_mitm.is_some()
    }

    fn mitm_feed(&self) -> Option<crate::mitm::feed::Feed> {
        use crate::mitm::feed::Feed;
        match (&self.core_mitm, &self.mitm) {
            (Some(feed), _) => Some(Feed::Core(feed.clone())),
            (None, Some(proxy)) => Some(Feed::Own { capture: proxy.capture(), capturing: proxy.capturing() }),
            (None, None) => None,
        }
    }

    /// Gives the CA to Concord, which reads it from disk, while decryption is on.
    fn share_mitm_ca(&mut self) -> Result<()> {
        let on = self.settings.mitm.enable && self.settings.event_core && crate::concord_host::executable().is_some();
        // Settings that came on by a restore may have no certificate yet.
        if on && crate::mitm::ca::read_info(&self.store.dir).is_none() {
            crate::mitm::ca::Authority::load_or_create(&self.store.dir)?;
            self.refresh_mitm_trust();
        }
        crate::mitm::ca::share_with_core(&self.store.dir, on)
    }

    /// What of the modules and the MITM settings the running core was given.
    /// Modules are read by Concord while it is the core in use: the running
    /// one, else a short-lived one. An attached external core leaves them to
    /// this app's own reader and proxy.
    fn sync_module_reader(&mut self) {
        let attached = self.api.is_some() && self.child.is_none();
        let running = self.native.as_ref().filter(|_| self.core_decrypts()).cloned();
        self.module_reader.sync(self.settings.event_core && !attached, running);
    }

    fn mitm_live_key(&self) -> Result<Vec<String>> {
        let mut key = crate::mitm::runtime::live_key(&self.store.dir, self.settings.mitm.enable)?;
        if self.core_decrypts() {
            key.push(format!("mitm:{}", crate::mitm::runtime::core_section(&self.store.dir, &self.settings.mitm, str::to_owned)?));
        }
        Ok(key)
    }

    fn stop_mitm(&mut self) {
        let core = self.core_mitm.take().is_some();
        if self.mitm.take().is_some() || core {
            self.mitm_status = "已停止".into();
            self.module_status_due = true;
        }
        self.mitm_rows.clear();
        self.mitm_detail = None;
        self.mitm_detail_exchange = None;
        self.mitm_detail_id.clear();
        self.mitm_body_view = None;
        self.mitm_menu = Default::default();
        self.mitm_revision = self.mitm_revision.wrapping_add(1);
    }

    fn proxy_port(&self) -> Option<u16> {
        self.mitm
            .as_ref()
            .map(|proxy| proxy.address().port())
            .or_else(|| self.mixed_port())
    }

    /// The saved switch onto a core of ours: on when it runs, off otherwise.
    fn apply_system_proxy(&mut self) -> Result<()> {
        if !self.settings.network.system_proxy || self.child.is_none() || !self.connected || self.on_demand.suspended {
            return self.stop_system_proxy();
        }
        if self.proxy_enabled {
            return Ok(());
        }
        let port = self.proxy_port().context("内核没有启用 HTTP 或 mixed 代理端口，未设置系统代理")?;
        self.start_system_proxy(port)
    }

    fn repoint_proxy(&mut self) -> Result<()> {
        if !self.proxy_enabled {
            return Ok(());
        }
        let Some(port) = self.proxy_port() else {
            return self.stop_system_proxy();
        };
        self.start_system_proxy(port)
    }

    /// SystemProxyQueue: a start that reports failure may still have
    /// written the setting, so it is turned off again.
    fn start_system_proxy(&mut self, port: u16) -> Result<()> {
        self.proxy_enabled = true;
        let modules = crate::mitm::runtime::network(&self.store.dir, self.settings.mitm.enable).map(|n| n.0).unwrap_or_default();
        if !crate::system_proxy::start_for(&self.settings.network, modules.bypass_domain.as_ref(), port) {
            let _ = self.stop_system_proxy();
            // proxy.dart systemProxyFailed (v0.9.7 8817fa5): the banner says why.
            bail!("系统代理设置失败：Windows 未能应用代理设置");
        }
        Ok(())
    }

    fn stop_system_proxy(&mut self) -> Result<()> {
        if !self.proxy_enabled {
            return Ok(());
        }
        if !crate::system_proxy::stop() {
            bail!("关闭系统代理失败");
        }
        self.proxy_enabled = false;
        Ok(())
    }

    /// httpCaptureHasNoHost: no listed host and no module to list one.
    fn capture_has_no_host(&self) -> bool {
        self.settings.mitm.hostname.iter().all(|l| l.starts_with('-')) && !self.mitm_modules.view().modules.iter().any(|m| m.enabled)
    }

    fn mitm_pem(&self) -> Option<String> {
        std::fs::read_to_string(self.store.dir.join("mitm/ca.pem")).ok()
    }

    fn mitm_rows(&self) -> Vec<MitmRow> {
        let Some(feed) = self.mitm_feed() else {
            return Vec::new();
        };
        let mut summaries = feed.summaries();
        summaries.reverse();
        summaries
            .into_iter()
            .map(|summary| crate::mitm_ui::exchange_row(&summary))
            .collect()
    }

    fn refresh_mitm_rows(&mut self) {
        self.mitm_rows = self.mitm_rows();
        self.refresh_mitm_detail();
        self.mitm_revision = self.mitm_revision.wrapping_add(1);
        self.last_mitm = Instant::now();
    }

    fn refresh_mitm_detail(&mut self) {
        if let Ok(id) = self.mitm_detail_id.parse::<i64>() {
            if !self.load_mitm_detail(id) {
                self.mitm_menu.response = false;
                self.mitm_menu.body = false;
                self.mitm_menu.map_local = false;
            }
        }
    }

    fn tick_mitm(&mut self) -> bool {
        // mitmExchangesProvider: a connection's requests are read again every
        // two seconds until it has closed with none in progress.
        if matches!(self.page, 3 | 15) && self.mitm_running() && self.connection_mitm_unsettled.get() {
            if self.last_mitm.elapsed() < Duration::from_secs(2) {
                return false;
            }
            self.refresh_mitm_detail();
            self.mitm_revision = self.mitm_revision.wrapping_add(1);
            self.last_mitm = Instant::now();
            return true;
        }
        if !matches!(self.page, 18 | 19 | 24) || !self.mitm_running() {
            return false;
        }
        if self.last_mitm.elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.refresh_mitm_rows();
        true
    }

    fn open_mitm_exchange(&mut self, id: i64, url: &str) -> Result<()> {
        if !self.load_mitm_detail(id) {
            self.mitm_menu=crate::mitm::exchange_rule::Menu {url:url.into(),..Default::default()};
        }
        self.mitm_detail_id = id.to_string();
        self.mitm_revision = self.mitm_revision.wrapping_add(1);
        Ok(())
    }

    fn load_mitm_detail(&mut self, id: i64) -> bool {
        let feed = self.mitm_feed();
        // _BodyHold: an ended request is read and decoded once.
        let known = self.mitm_detail_exchange.as_ref().filter(|e| e.id == id && !e.pending && self.mitm_detail.is_some());
        if known.is_some() && feed.as_ref().and_then(|f| f.exchange(id)).as_ref() == known {
            return true;
        }
        let Some((exchange, detail)) = feed.and_then(|feed| crate::mitm::detail::Detail::load(&feed, id)) else {
            self.mitm_detail = None;
            self.mitm_detail_exchange = None;
            return false;
        };
        self.mitm_menu = crate::mitm::exchange_rule::Menu::for_exchange(&exchange);
        self.mitm_detail = Some(Arc::new(detail));
        self.mitm_detail_exchange = Some(exchange);
        true
    }

    /// showsConnection: the HTTP segment's request names its connection while
    /// the log keeps it; from a connection's detail it would name itself.
    fn mitm_detail_connection(&self) -> Option<(crate::connection_log::Tracker, Option<String>)> {
        if !matches!(self.page, 19 | 24) {
            return None;
        }
        let id = self.mitm_detail_exchange.as_ref()?.connection_id?;
        let tracker = self.connection_log.get(&id.to_string())?.clone();
        let icon = self.app_icon(tracker.metadata["processPath"].as_str().unwrap_or(""));
        Some((tracker, icon))
    }

    /// OwnPackageIcon: the app's icon by its executable, cached under the
    /// data directory as upstream's app_icon_file does.
    fn app_icon(&self, path: &str) -> Option<String> {
        if path.is_empty() {
            return None;
        }
        self.app_icons
            .borrow_mut()
            .entry(path.to_string())
            .or_insert_with(|| {
                crate::app_icon::icon_file(path, 80, &self.store.dir.join("app-icons"))
                    .ok()
                    .flatten()
                    .map(|f| f.to_string_lossy().into_owned())
            })
            .clone()
    }

    /// ExitsSection.module follows the profile in use while the modules show.
    fn refresh_module_exits(&mut self) -> Result<()> {
        let key = (self.settings.active_profile.clone(), self.settings.tailscale.enable);
        if self.page != 20 || self.module_exits_of.as_ref() == Some(&key) {
            return Ok(());
        }
        // Taken as read first, so that a profile that cannot be read says so once.
        self.module_exits_of = Some(key.clone());
        self.module_exits = None;
        let profile = self.store.profiles()?.into_iter().find(|p| p.id == key.0);
        self.module_exits = match profile {
            Some(p) => {
                let mut context = crate::configuration::ExitContext::read(
                    &crate::profile_ops::raw(&self.store, &p.id)?,
                    &p.extension,
                    &self.settings.config_resources,
                );
                context.mesh = crate::configuration::mesh_outbounds(key.1);
                Some(Arc::new(crate::configuration::ModuleExits { profile: p.name, targets: p.extension.exit_targets, context }))
            }
            None => None,
        };
        self.emit_due = true;
        Ok(())
    }

    /// Whether Concord decrypts: the running core, or the one a start would run.
    fn mitm_by_core(&self) -> bool {
        if self.child.is_some() {
            return self.core_decrypts();
        }
        self.settings.event_core && self.concord_present
    }

    fn refresh_mitm_trust(&mut self) {
        self.mitm_certificate = crate::mitm::ca::read_info(&self.store.dir);
        self.mitm_trusted = self
            .mitm_pem()
            .and_then(|pem| crate::mitm::ca::trusted(&pem).ok())
            .unwrap_or(false);
        // MitmTrustState._record: the CA found trusted is the one the core
        // decrypts with.
        let trusted = self.mitm_certificate.as_ref().filter(|_| self.mitm_trusted).map(|ca| ca.fingerprint.clone());
        if self.settings.mitm.trusted_fingerprint != trusted {
            let mut settings = self.settings.clone();
            settings.mitm.trusted_fingerprint = trusted;
            if self.store.save_settings(&settings).is_ok() {
                self.settings = settings;
                self.settings_revision += 1;
            }
        }
    }

    fn refresh_mitm(&mut self) {
        self.refresh_mitm_trust();
        if !self.settings.mitm.enable {
            self.stop_mitm();
            if self.mitm.is_none() {
                self.mitm_status = "未启用".into();
            }
            return;
        }
        if self.core_decrypts() {
            if self.core_mitm.is_none() {
                self.stop_mitm();
                let client = self.native.clone();
                self.core_mitm = Some(Arc::new(crate::mitm::feed::CoreFeed::new(move |method, params| {
                    client.as_ref().context("内核未运行")?.call(method, params)
                })));
                self.mitm_status = "已启动 · Concord 内核".into();
            }
            return;
        }
        if self.mitm.is_some() {
            return;
        }
        match self.start_mitm() {
            Ok(()) => {}
            Err(error) => self.mitm_status = format!("未启动：{error}"),
        }
    }

    fn start_mitm(&mut self) -> Result<()> {
        let upstream = self
            .mixed_port()
            .context("内核没有启用 HTTP 或 mixed 代理端口")?;
        let config = crate::mitm::proxy::Config {
            data: self.store.dir.clone(),
            listen: SocketAddr::from(([127, 0, 0, 1], 0)),
            upstream: Some(SocketAddr::from(([127, 0, 0, 1], upstream))),
            upstream_auth: self.proxy_credentials(),
            decrypt: self.module_hosts()?,
            capture: self.settings.mitm.capture,
            capture_entries: self
                .settings
                .mitm
                .capture_limit(crate::mitm::Platform::Desktop),
            capture_bytes: crate::mitm::capture_bytes(crate::mitm::Platform::Desktop) as usize,
            max_body: crate::mitm::max_body_size(crate::mitm::Platform::Desktop) as usize,
            extra_roots: Vec::new(),
        };
        let mut proxy = crate::mitm::proxy::Proxy::start(config)?;
        proxy.set_module(self.mitm_module_settings()?)?;
        proxy.start_tasks();
        self.mitm_status = format!("已启动 · 127.0.0.1:{}", proxy.address().port());
        self.mitm = Some(proxy);
        Ok(())
    }

    fn request_location_permission(&mut self) {
        if self.on_demand_request.is_some() {
            return;
        }
        if self.on_demand.permission == crate::on_demand::Permission::PermanentlyDenied {
            self.on_demand.prompt += 1;
            return;
        }
        let (send, receive) = mpsc::channel();
        if std::thread::Builder::new()
            .name("wifi-consent".into())
            .spawn(move || {
                let _ = send.send(crate::on_demand::request_permission());
            })
            .is_ok()
        {
            self.on_demand_request = Some(receive);
        }
    }

    /// application.dart's connectivity handler and
    /// CoreAction.reportNetworkChange: every settled change reaches the
    /// running core, and only another default uplink resets its connections.
    fn report_network_change(&mut self, uplink: &str) {
        let uplink = (!uplink.is_empty()).then_some(uplink);
        let last = self.last_uplink.replace(uplink.map(str::to_owned));
        if self.child.is_none() || !self.connected {
            return;
        }
        let Some(core) = &self.native else {
            return;
        };
        let changed = crate::network_watch::interface_changed(last.as_ref(), uplink);
        if let Err(error) = core.report_network_change(changed) {
            eprintln!("reportNetworkChange error: {error:#}");
        }
    }

    /// connectivity_manager.dart _updateSsid, LocationPermissions.refresh
    /// and system.dart suspend: the SSID is read only on Wi-Fi with
    /// something excluded.
    fn refresh_on_demand(&mut self) -> Result<()> {
        use crate::on_demand::Permission;
        let state = crate::on_demand::network_state().unwrap_or_default();
        self.on_demand.wifi = state.wifi;
        // Only a request tells a permanent denial apart, so a check leaves
        // that answer until it sees the grant.
        let permission = crate::on_demand::check_permission();
        if permission == Permission::Granted || self.on_demand.permission != Permission::PermanentlyDenied {
            self.on_demand.permission = permission;
        }
        if self.settings.exclude_ssids.is_empty() {
            self.on_demand_asked = false;
        } else if permission == Permission::Denied && !self.on_demand_asked {
            self.on_demand_asked = true;
            self.request_location_permission();
        }
        self.on_demand.ssid = if state.wifi && !self.settings.exclude_ssids.is_empty() {
            crate::on_demand::ssid().ok().flatten()
        } else {
            None
        };
        self.on_demand.suspended = crate::on_demand::suspended(&self.settings.exclude_ssids, self.on_demand.ssid.as_deref());
        self.sync_suspend()
    }

    /// The answer to a consent request, and a suspension that a reload or a
    /// start has undone.
    fn tick_on_demand(&mut self) -> Result<bool> {
        let mut changed = false;
        if let Some(receive) = &self.on_demand_request {
            if let Ok(permission) = receive.try_recv() {
                self.on_demand_request = None;
                self.on_demand.permission = permission;
                if permission != crate::on_demand::Permission::Granted {
                    self.on_demand.prompt += 1;
                }
                self.refresh_on_demand()?;
                changed = true;
            }
        }
        if self.on_demand.suspended && self.connected {
            let reopened = self.on_demand_park.is_some_and(|p| p.ports)
                && self.configs["mixed-port"].as_u64().is_some_and(|p| p > 0);
            if self.on_demand_park.is_none() || reopened {
                self.sync_suspend()?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// setup.dart syncSuspend: an excluded SSID parks the listeners without
    /// ending the run. mihomo has no setCoreRunning, so parking drops the
    /// system proxy, turns the TUN off and, for the owned core, closes its
    /// inbound ports; ending it restores what was parked.
    fn sync_suspend(&mut self) -> Result<()> {
        let local = url::Url::parse(&self.settings.endpoint)
            .is_ok_and(|u| matches!(u.host_str(), Some("127.0.0.1" | "localhost")));
        if self.on_demand.suspended && self.connected {
            let mut park = self.on_demand_park.unwrap_or_default();
            if self.proxy_enabled {
                self.stop_system_proxy()?;
                park.system_proxy = true;
            }
            if self.configs["tun"]["enable"].as_bool() == Some(true) {
                self.api()?.patch(json!({"tun": {"enable": false}}))?;
                park.tun = true;
            }
            if local && self.settings.managed_port.is_some() {
                self.api()?.patch(json!({"mixed-port": 0, "port": 0, "socks-port": 0, "redir-port": 0, "tproxy-port": 0}))?;
                park.ports = true;
            }
            self.on_demand_park = Some(park);
            self.poll()?;
        } else if !self.on_demand.suspended {
            let Some(park) = self.on_demand_park.take() else {
                return Ok(());
            };
            if !self.connected {
                return Ok(());
            }
            if park.ports {
                if let Some(mixed) = self.settings.managed_port {
                    let p = self.settings.inbound_ports;
                    self.api()?.patch(json!({"mixed-port": mixed, "port": p.http, "socks-port": p.socks, "redir-port": p.redir, "tproxy-port": p.tproxy}))?;
                }
            }
            if park.tun {
                self.api()?.patch(json!({"tun": {"enable": true}}))?;
            }
            self.poll()?;
            // The MITM proxy's upstream dials were refused while parked.
            if park.ports && self.mitm.is_some() {
                self.stop_mitm();
                self.refresh_mitm();
            }
            if park.system_proxy {
                let port = self.proxy_port().context("内核没有启用 HTTP 或 mixed 代理端口")?;
                self.start_system_proxy(port)?;
            }
        }
        Ok(())
    }

    fn tool(&mut self, action: &str, args: &[String]) -> Result<()> {
        if action == "module-run-script" {
            // mitmRunScriptItem: only while decryption is on.
            let name = args.first().context("缺少脚本名称")?;
            if self.core_mitm.is_some() {
                // mitm.runScript on the running core.
                let client = self.native.clone().context("内核未运行")?;
                let script = name.clone();
                return self.mitm_modules.run_task(name, move || {
                    match client.call("mitm.runScript", json!({"name": script})) {
                        Ok(reply) => {
                            let output: crate::mitm::MitmScriptOutput =
                                serde_json::from_value(reply["result"].clone()).unwrap_or_default();
                            crate::mitm::tasks::TaskOutput { logs: output.logs, result: output.result, error: output.error }
                        }
                        Err(error) => crate::mitm::tasks::TaskOutput { error: format!("{error:#}"), ..Default::default() },
                    }
                });
            }
            let proxy = self.mitm.as_ref().filter(|_| self.settings.mitm.enable).context("HTTPS 解密未开启")?;
            let runner = proxy.task(name).context("没有找到这个脚本；模块可能已关闭")?;
            return self.mitm_modules.run_task(name, runner);
        }
        if action == "module-fetch" {
            // MitmModulesAction.fetchResources.
            let id = args.first().context("无效的 MITM 模块 ID")?;
            let core = self.native.as_ref().filter(|_| self.core_mitm.is_some()).context("HTTPS 解密未开启")?;
            core.call("mitm.fetchModule", json!({"name": id}))?;
            self.module_status_due = true;
            return Ok(());
        }
        if action == "module-exit-target" {
            // A module's page has no apply button: the profile applies at once.
            self.flush_selections(true)?;
            let mut profiles = self.store.profiles()?;
            let mut next = self.settings.clone();
            let active = self.settings.active_profile.clone();
            crate::configuration::mutate("exit-target", args, &active, &mut profiles, &mut next.config_resources)?;
            self.commit_configuration(next, profiles)?;
            self.module_exits_of = None;
            return self.refresh_module_exits();
        }
        if action.starts_with("module-") {
            self.sync_module_reader();
            self.module_status_due = true;
            let before=self.mitm_modules.view();
            self.mitm_modules.command(action,args)?;
            if before.modules!=self.mitm_modules.view().modules{self.apply_module_changes()?;}
            return Ok(());
        }
        let a = args.first().map(String::as_str).unwrap_or("");
        match action {
            // mitm.dart: each setting applies as it changes.
            "mitm" | "mitm-enable" | "mitm-hostname" | "mitm-capture" | "mitm-capture-entries" | "mitm-option" => {
                let flag = |value: &str| match value {
                    "true" => Ok(true),
                    "false" => Ok(false),
                    _ => Err(anyhow!("无效的 MITM 开关")),
                };
                let lines = |text: &str| -> Vec<String> {
                    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
                };
                let mut next = self.settings.mitm.clone();
                match action {
                    // The former single form, kept for the tests and tools.
                    "mitm" => {
                        next.enable = flag(a)?;
                        next.hostname = lines(args.get(1).map(String::as_str).unwrap_or(""));
                        next.capture = flag(args.get(2).map(String::as_str).unwrap_or("false"))?;
                    }
                    "mitm-enable" => {
                        next.enable = flag(a)?;
                        // MitmEnableItem: a certificate first.
                        if next.enable && crate::mitm::ca::read_info(&self.store.dir).is_none() {
                            crate::mitm::ca::Authority::load_or_create(&self.store.dir)?;
                            self.refresh_mitm_trust();
                        }
                    }
                    "mitm-hostname" => next.hostname = lines(a),
                    "mitm-capture" => next.capture = flag(a)?,
                    "mitm-capture-entries" => {
                        next.capture_entries = Some(a.parse().context("无效的最多记录条数")?);
                    }
                    _ => {
                        let value = flag(args.get(1).map(String::as_str).unwrap_or(""))?;
                        match a {
                            "skip-server-cert-verify" => next.skip_server_cert_verify = value,
                            "auto-quic-block" => next.auto_quic_block = value,
                            "h2" => next.h2 = value,
                            "decrypt-untrusted" => next.decrypt_untrusted = value,
                            _ => bail!("未知的 MITM 选项"),
                        }
                    }
                }
                self.apply_mitm(next)?;
                if action != "mitm-capture" && !self.mitm_running() && self.mitm_status.starts_with("未启动：") {
                    let text = format!("MITM {}", self.mitm_status);
                    self.notices.error(text);
                }
                return Ok(());
            }
            "mitm-generate" => {
                crate::mitm::ca::Authority::load_or_create(&self.store.dir)?;
                self.refresh_mitm_trust();
                return Ok(());
            }
            "mitm-export-ca" => {
                let pem = self.mitm_pem().context("尚未生成证书")?;
                crate::mitm::export::save(std::path::Path::new(a), &pem)?;
                self.notices.success(EXPORTED);
                return Ok(());
            }
            // mitm.dart _regenerate: the old CA leaves the root store where
            // it can, a new one replaces it and is installed if the old was.
            "mitm-regenerate" => {
                let was_trusted = self.mitm_trusted;
                let old = self.mitm_pem();
                let subject = self.mitm_certificate.as_ref().map(|c| c.subject.clone()).unwrap_or_default();
                let mut left = false;
                if was_trusted {
                    if let Some(old) = &old {
                        left = crate::mitm::ca::uninstall(old).is_err() || crate::mitm::ca::trusted(old).unwrap_or(false);
                    }
                }
                self.stop_mitm();
                crate::mitm::ca::remove(&self.store.dir)?;
                crate::mitm::ca::Authority::load_or_create(&self.store.dir)?;
                if was_trusted {
                    let _ = crate::mitm::ca::install(&self.store.dir.join("mitm/ca.pem"));
                }
                self.refresh_mitm_trust();
                self.share_mitm_ca()?;
                self.apply_module_rules()?;
                self.refresh_mitm();
                if self.proxy_enabled && self.settings.mitm.enable {
                    self.repoint_proxy()?;
                }
                if left {
                    self.notices.error(format!("无法移除旧证书 {subject}，请自行从信任的根证书中移除。"));
                }
                return Ok(());
            }
            "mitm-trust-check" => {
                self.refresh_mitm_trust();
                return Ok(());
            }
            "mitm-trust" => {
                let path = self.store.dir.join("mitm/ca.pem");
                if !path.is_file() {
                    bail!("尚未生成证书");
                }
                crate::mitm::ca::install(&path)?;
                self.refresh_mitm_trust();
                self.apply_module_rules()?;
                if let Some(proxy) = &self.mitm {
                    proxy.set_module(self.mitm_module_settings()?)?;
                }
                if self.mitm_trusted {
                    self.notices.success("证书已安装");
                } else {
                    self.notices.error("certutil 已返回，但当前用户根证书库中仍未找到该 CA；可能取消了系统确认");
                }
                return Ok(());
            }
            "mitm-untrust" => {
                let pem = self
                    .mitm_pem()
                    .context("尚未生成证书")?;
                let _ = crate::mitm::ca::uninstall(&pem);
                self.refresh_mitm_trust();
                self.apply_module_rules()?;
                if let Some(proxy) = &self.mitm {
                    proxy.set_module(self.mitm_module_settings()?)?;
                }
                if self.mitm_trusted {
                    self.notices.error("无法把证书从系统信任的根证书中移除");
                } else {
                    self.notices.success("已移除证书");
                }
                return Ok(());
            }
            "mitm-copy-link" => {
                self.clipboard_text = a.to_owned();
                self.clipboard_revision = self.clipboard_revision.wrapping_add(1);
                self.notices.success(COPIED);
                return Ok(());
            }
            "mitm-body" => {
                let id: i64 = a.parse().context("无效的交换记录 ID")?;
                let response = match args.get(1).map(String::as_str) {
                    Some("request") => false,
                    Some("response") => true,
                    _ => bail!("无效的正文方向"),
                };
                let capture = self.mitm_feed().context("HTTPS 解密未启动")?;
                let (exchange, request, reply) = capture.snapshot(id).context(crate::mitm::detail::CLEARED_MESSAGE)?;
                let sequence = self.mitm_body_sequence.wrapping_add(1).max(1);
                let mut view = crate::mitm::hex::View::new(sequence, &exchange, if response {&reply} else {&request}, response)?;
                view.show_content = match args.get(2).map(String::as_str).unwrap_or("") {
                    "" | "hex" => false,
                    "preview" => true,
                    _ => bail!("无效的正文显示方式"),
                };
                view.ticket = args.get(3).cloned().unwrap_or_default();
                self.mitm_body_sequence = sequence;
                self.mitm_body_view = Some(Arc::new(view));
                return Ok(());
            }
            "mitm-body-discard" => {
                crate::mitm::hex::View::discard_if_ticket(&mut self.mitm_body_view,a);
                return Ok(());
            }
            "mitm-body-copy64" => {
                let view = self.mitm_body_view.as_ref().context("正文已清理，请重新打开")?;
                self.clipboard_text = view.base64(a)?;
                self.clipboard_revision = self.clipboard_revision.wrapping_add(1);
                self.notices.info(COPIED);
                return Ok(());
            }
            "mitm-rule" => {
                let id: i64 = a.parse().context("无效的交换记录 ID")?;
                let kind = args.get(1).map(String::as_str).unwrap_or("");
                let target = args.get(2).filter(|s| !s.is_empty()).map(|s| s.parse::<i64>()).transpose().context("无效的模块 ID")?;
                let capture = self.mitm_feed().context("HTTPS 解密未启动")?;
                let (exchange, _, response) = capture.snapshot(id).context(crate::mitm::detail::CLEARED_MESSAGE)?;
                if let Some(line) = self.mitm_modules.rule(target, kind, &exchange, Some(&response))? {
                    self.clipboard_text = line;
                    self.clipboard_revision = self.clipboard_revision.wrapping_add(1);
                    self.notices.info("Stash 模块不支持直接追加 INI 规则，规则已复制");
                }
                return Ok(());
            }
            "mitm-copy" | "mitm-export" => {
                let id: i64 = a.parse().context("无效的交换记录 ID")?;
                let capture = self.mitm_feed().context("HTTPS 解密未启动")?;
                let (exchange, request, response) = capture
                    .snapshot(id)
                    .context(crate::mitm::detail::CLEARED_MESSAGE)?;
                let request = (exchange.request_size != 0 && !exchange.pending).then_some(request);
                let response =
                    (exchange.response_size != 0 && !exchange.pending).then_some(response);
                let format = args.get(1).map(String::as_str).unwrap_or("");
                let menu = crate::mitm::exchange_rule::Menu::for_exchange(&exchange);
                if action == "mitm-copy" && ((format == "response" && !menu.response) || (format == "body" && !menu.body)) {
                    bail!("当前交换记录没有可复制的响应内容");
                }
                if action == "mitm-export" {
                    if format.is_empty() {
                        bail!("请选择 HAR 文件保存位置");
                    }
                    let text = crate::mitm::export::har(
                        &exchange,
                        request.as_ref(),
                        response.as_ref(),
                        env!("CARGO_PKG_VERSION"),
                    );
                    crate::mitm::export::save(std::path::Path::new(format), &text)?;
                    self.notices.info(EXPORTED);
                } else {
                    self.clipboard_text = match format {
                        "link" => exchange.url.clone(),
                        "curl" => crate::mitm::export::curl(&exchange, request.as_ref()),
                        "request" => crate::mitm::export::request(&exchange, request.as_ref()),
                        "response" => crate::mitm::export::response(&exchange, response.as_ref()),
                        "body" => response
                            .as_ref()
                            .map(crate::mitm::body::copy_text)
                            .unwrap_or_default(),
                        _ => bail!("未知的交换记录复制格式"),
                    };
                    self.clipboard_revision = self.clipboard_revision.wrapping_add(1);
                    self.notices.info(if request.as_ref().is_some_and(|b| b.truncated)
                        || response.as_ref().is_some_and(|b| b.truncated)
                    {
                        "已复制；抓包正文存在截断"
                    } else {
                        COPIED
                    });
                }
                return Ok(());
            }
            "mitm-refresh" => {
                self.refresh_mitm_rows();
                return Ok(());
            }
            "mitm-exchange" => {
                let id: i64 = a.parse().context("无效的交换记录 ID")?;
                self.open_mitm_exchange(id, args.get(1).map(String::as_str).unwrap_or(""))?;
                return Ok(());
            }
            "tray-error" => self.push_log(format!("[error] [客户端] {a}")),
            "client-error" => bail!("{a}"),
            "hotkey-save" | "hotkey-remove" => {
                self.settings_revision = self.settings_revision.wrapping_add(1);
                let (action, binding) = if action == "hotkey-save" {
                    let binding: crate::hotkeys::Binding = serde_json::from_str(a)?;
                    (binding.action, Some(binding))
                } else {
                    (
                        crate::hotkeys::Action::from_id(a.parse()?).context("未知的快捷键动作")?,
                        None,
                    )
                };
                let mut next = self.settings.clone();
                next.hotkeys =
                    crate::hotkeys::with_binding(&self.settings.hotkeys, action, binding)?;
                self.store.save_settings(&next)?;
                self.settings = next;
                return Ok(());
            }
            "auto-launch" => {
                self.settings_revision += 1;
                let enabled = match a {
                    "true" => true,
                    "false" => false,
                    _ => bail!("无效的开机启动选项"),
                };
                let executable = std::env::current_exe()?.to_string_lossy().into_owned();
                let set = |on| crate::launch::set_autostart(crate::launch::ID, crate::launch::DISPLAY_NAME, &executable, on);
                if !set(enabled) {
                    bail!("设置开机启动失败");
                }
                let mut next = self.settings.clone();
                next.auto_launch = enabled;
                if let Err(error) = self.store.save_settings(&next) {
                    if !set(!enabled) {
                        bail!("保存失败，恢复启动项也失败：{error}");
                    }
                    return Err(error);
                }
                self.settings = next;
                return Ok(());
            }
            "startup-preferences" => {
                self.settings_revision += 1;
                let parse = |v: &str| -> Result<bool> {
                    match v {
                        "true" => Ok(true),
                        "false" => Ok(false),
                        _ => bail!("无效的启动选项"),
                    }
                };
                let mut next = self.settings.clone();
                next.auto_run = Some(parse(a)?);
                next.silent_launch = parse(args.get(1).context("缺少静默启动选项")?)?;
                self.store.save_settings(&next)?;
                self.settings = next;
                return Ok(());
            }
            "external-editor" => {
                let path = a.trim();
                if !path.is_empty() && !std::path::Path::new(path).is_file() {
                    bail!("外部编辑器程序不存在");
                }
                self.settings_revision += 1;
                let mut next = self.settings.clone();
                next.external_editor = path.into();
                self.store.save_settings(&next)?;
                self.settings = next;
                return Ok(());
            }
            "traffic-scope" => {
                self.settings_revision += 1;
                let mut next = self.settings.clone();
                next.only_statistics_proxy = match a {
                    "true" => true,
                    "false" => false,
                    _ => bail!("无效的统计范围"),
                };
                self.store.save_settings(&next)?;
                self.settings = next;
                self.traffic_total = None;
                self.previous = None;
                self.up = "—".into();
                self.down = "—".into();
                self.bars.iter_mut().for_each(|v| *v = 0);
                self.upload_bars.iter_mut().for_each(|v| *v = 0);
                self.download_bars.iter_mut().for_each(|v| *v = 0);
                self.last_poll = Instant::now() - Duration::from_secs(3);
                return Ok(());
            }
            // general.dart HostsItem / appendSystemDns: saved, then the owned
            // core reloads the runtime config.
            // port_form.dart: saved, reloaded, then the system proxy and
            // the MITM proxy follow a new mixed port.
            "ports" | "ports-reset" => {
                let Some(old_mixed) = self.settings.managed_port else {
                    bail!("端口只适用于本程序启动的内核");
                };
                let controller = url::Url::parse(&self.settings.endpoint).ok().and_then(|u| u.port_or_known_default());
                let (mixed, ports) = if action == "ports-reset" {
                    (crate::ports::DEFAULT_MIXED, crate::ports::InboundPorts::default())
                } else {
                    // The form sends the five fields in one argument.
                    let fields: Vec<&str> = a.split(' ').collect();
                    let arg = |i: usize| fields.get(i).copied().unwrap_or("");
                    crate::ports::parse(&[arg(0), arg(1), arg(2), arg(3), arg(4)], controller)?
                };
                if controller == Some(mixed) {
                    bail!("请输入不同的端口");
                }
                let old = self.settings.inbound_ports;
                if mixed != old_mixed {
                    crate::ports::ensure_free(crate::ports::LABELS[0], mixed)?;
                }
                for (i, ((_, new), (_, before))) in ports.keys().into_iter().zip(old.keys()).enumerate() {
                    if new != before {
                        crate::ports::ensure_free(crate::ports::LABELS[i + 1], new)?;
                    }
                }
                if mixed == old_mixed && ports == old {
                    return Ok(());
                }
                let mut next = self.settings.clone();
                next.managed_port = Some(mixed);
                next.inbound_ports = ports;
                self.settings_revision += 1;
                self.save_runtime_settings(next, "端口")?;
                if mixed != old_mixed {
                    if self.mitm.is_some() {
                        self.stop_mitm();
                        self.refresh_mitm();
                    }
                    self.repoint_proxy()?;
                }
                return Ok(());
            }
            "core-hosts" | "append-system-dns" => {
                let mut next = self.settings.clone();
                if action == "core-hosts" {
                    next.hosts = serde_json::from_str(a).context("无效的 Hosts")?;
                } else {
                    next.append_system_dns = match a {
                        "true" => true,
                        "false" => false,
                        _ => bail!("无效的追加系统DNS设置"),
                    };
                }
                self.settings_revision += 1;
                self.save_runtime_settings(next, if action == "core-hosts" { "Hosts" } else { "追加系统DNS" })?;
                return Ok(());
            }
            // on_demand.dart's list; the SSID is read again for it.
            "on-demand" => {
                let mut next = self.settings.clone();
                next.exclude_ssids = crate::on_demand::edit(&self.settings.exclude_ssids, a, args.get(1).map(String::as_str).unwrap_or(""))?;
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.refresh_on_demand()?;
                return Ok(());
            }
            // connectivity_manager.dart: the watcher's settled network change.
            "on-demand-network" => {
                self.report_network_change(a);
                self.refresh_on_demand()?;
                return Ok(());
            }
            // _handleRequestLocationPermission: Windows asks on its own
            // thread; the answer comes back in tick_on_demand.
            "on-demand-permission" => {
                self.request_location_permission();
                return Ok(());
            }
            // _promptLocationSettings: ms-settings:privacy-location.
            "on-demand-location-settings" => {
                std::process::Command::new("explorer.exe").arg("ms-settings:privacy-location").spawn().context("无法打开位置设置")?;
                return Ok(());
            }
            // network.dart LoopbackItem: runas the bundled EnableLoopback.exe.
            "loopback" => {
                let tool = std::env::current_exe()?.parent().context("无法定位程序目录")?.join("EnableLoopback.exe");
                if !tool.is_file() {
                    bail!("未找到 EnableLoopback.exe，请将其放在程序目录");
                }
                platform::open_elevated(&tool)?;
                return Ok(());
            }
            "requests" => {
                self.settings_revision += 1;
                let mut next = self.settings.clone();
                next.requests = self.settings.requests.edit(a, args.get(1).map(String::as_str).unwrap_or(""))?;
                self.store.save_settings(&next)?;
                self.settings = next;
                return Ok(());
            }
            "appearance" => {
                self.settings_revision += 1;
                let mut next = self.settings.clone();
                next.appearance = self.settings.appearance.edit(a, args.get(1).map(String::as_str).unwrap_or(""))?;
                self.store.save_settings(&next)?;
                self.settings = next;
                return Ok(());
            }
            "theme-mode" => {
                self.settings_revision += 1;
                let mode = match a {
                    "跟随系统" => "system",
                    "浅色" => "light",
                    "深色" => "dark",
                    _ => bail!("无效的主题模式"),
                };
                let mut next = self.settings.clone();
                next.theme_mode = Some(mode.into());
                next.dark = if mode == "system" {
                    platform::system_dark()
                } else {
                    mode == "dark"
                };
                self.store.save_settings(&next)?;
                self.settings = next;
                return Ok(());
            }
            "log-output" => {
                let mut next = self.settings.clone();
                next.open_logs = match a {
                    "true" => true,
                    "false" => false,
                    _ => bail!("无效的日志输出设置"),
                };
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.sync_logs();
                return Ok(());
            }
            "network" => {
                let next = self.settings.network.edit(a, args.get(1).map(String::as_str).unwrap_or(""))?;
                self.settings_revision = self.settings_revision.wrapping_add(1);
                let credentials = self.settings.network.authentication.credentials();
                self.save_network(next)?;
                // The MITM proxy dials the core with the credentials it started with.
                if credentials != self.settings.network.authentication.credentials() && self.mitm.is_some() {
                    self.stop_mitm();
                    self.refresh_mitm();
                    self.repoint_proxy()?;
                }
                return Ok(());
            }
            // general.dart externalController / ExternalControllerSecretItem:
            // ["enable", "true"|"false"] or ["secret", text]; an empty
            // secret closes the controller as upstream's effective config does.
            "controller" => {
                return self.external_controller(a, args.get(1).map(String::as_str).unwrap_or(""));
            }
            "proxy-behavior" => {
                self.settings_revision = self.settings_revision.wrapping_add(1);
                let mut next = self.settings.clone();
                next.proxy_behavior = crate::selection::Preferences {
                    close_connections: match a {
                        "true" => true,
                        "false" => false,
                        _ => bail!("无效的关闭连接选项"),
                    },
                    delay_timeout: args
                        .get(1)
                        .context("缺少测速超时")?
                        .trim_end_matches(" ms")
                        .parse()
                        .context("无效的测速超时")?,
                };
                next.proxy_behavior.validate()?;
                if let Some(api) = &self.api {
                    api.set_probe_timeout(next.proxy_behavior.delay_timeout)?;
                }
                if let Err(error) = self.store.save_settings(&next) {
                    if let Some(api) = &self.api {
                        api.set_probe_timeout(self.settings.proxy_behavior.delay_timeout)
                            .context("保存失败，恢复测速超时也失败")?;
                    }
                    return Err(error);
                }
                self.settings = next;
                return Ok(());
            }
            "history-filter" => {
                self.history_filter = a.into();
                return Ok(());
            }
            "profile-export" => {
                let id = args.first().context("缺少配置 ID")?;
                let path = args.get(1).context("请选择导出位置")?;
                crate::profile_ops::export(&self.store, id, std::path::Path::new(path))?;
                self.notices.success(EXPORTED);
            }
            "profile-order" => {
                let ids = args
                    .first()
                    .map(String::as_str)
                    .unwrap_or("")
                    .split(',')
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                self.store.reorder_profiles(&ids)?;
                self.profile_saved = self.profile_saved.wrapping_add(1);
            }
            "history-detail" => {
                self.history_detail = self.history.detail(a);
                return Ok(());
            }
            "event-engine" => {
                if self.child.is_some() || self.api.is_some() {
                    bail!("切换内核前请先停止内核并断开连接");
                }
                self.settings.event_core = a == "true";
                self.store.save_settings(&self.settings)?;
                self.settings_revision += 1;
                self.notices.info("已保存内核选择，下次启动生效");
            }
            "proxy-option" => {
                let value = args.get(1).context("缺少选项值")?;
                let mut next = self.settings.clone();
                match a {
                    "风格" if ["列表", "标签页", "折叠分组"].contains(&value.as_str()) => {
                        next.proxy_layout = value.clone()
                    }
                    "排序" if ["默认", "延迟", "名称"].contains(&value.as_str()) => {
                        next.proxy_sort = value.clone()
                    }
                    "布局" if ["宽松", "标准", "紧凑"].contains(&value.as_str()) => {
                        next.proxy_density = value.clone()
                    }
                    "尺寸" if ["宽松", "标准", "紧凑"].contains(&value.as_str()) => {
                        next.proxy_card = value.clone()
                    }
                    "图标样式" if ["色块", "纯图标", "隐藏"].contains(&value.as_str()) => {
                        next.proxy_icon = value.clone()
                    }
                    "隐藏超时代理" => next.hide_timeouts = value == "true",
                    _ => bail!("无效的代理显示选项"),
                }
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                return Ok(());
            }
            "proxy-toggle" => {
                let mut unfolded = self.unfolded.clone();
                if !unfolded.remove(a) {
                    unfolded.insert(a.into());
                }
                self.save_group_state(a.into(), unfolded)?;
                return Ok(());
            }
            "proxy-locate" => {
                let group = self.displayed_group();
                if group.is_empty() {
                    return Ok(());
                }
                let mut unfolded = self.unfolded.clone();
                unfolded.insert(group);
                self.save_group_state(self.group.clone(), unfolded)?;
                self.locate_nonce = self.locate_nonce.wrapping_add(1);
                return Ok(());
            }
            "node-test" => {
                let name = args.get(1).context("缺少节点名称")?;
                let target = self
                    .delays
                    .context
                    .resolve(&self.proxies["proxies"], name, a)
                    .0;
                let api = self.api()?.clone();
                self.delays.start_now(
                    &format!("node:{}\0{}", target.url, target.name),
                    target,
                    api,
                    self.settings.proxy_behavior.delay_timeout,
                );
                return Ok(());
            }
            "group-test" => {
                let old = std::mem::replace(&mut self.group, a.into());
                let result = self.action("test-group");
                self.group = old;
                return result;
            }
            "group-choose" => {
                let name = args.get(1).context("缺少节点名")?;
                self.queue_proxy(a, name)?;
                return Ok(());
            }
            "dashboard-preferences" => {
                let prefs: crate::dashboard_ui::Preferences = serde_json::from_str(a)?;
                prefs.validate()?;
                let mut next = self.settings.clone();
                // The services, the hidden address and the logs table's
                // widths are set on their own.
                let logs = next.dashboard_view.widths.remove("logs");
                next.dashboard_view.widths = prefs.widths;
                next.dashboard_view.widths.remove("logs");
                if let Some(logs) = logs {
                    next.dashboard_view.widths.insert("logs".into(), logs);
                }
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            // logs.dart TableColumnWidthsMixin.saveColumnWidths: the widths
            // the logs table's columns were dragged to, none once reset.
            "log-column-widths" => {
                let widths: std::collections::BTreeMap<String, f64> = serde_json::from_str(a)?;
                let mut next = self.settings.clone();
                next.dashboard_view.widths.remove("logs");
                if !widths.is_empty() {
                    next.dashboard_view.widths.insert("logs".into(), widths);
                }
                next.dashboard_view.validate()?;
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                return Ok(());
            }
            // DashboardEditor._save: the cards this platform shows, in order.
            "dashboard-cards" => {
                let mut next = self.settings.clone();
                next.dashboard_view.cards = self.settings.dashboard_view.cards.keeping_others(args);
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.usage_recent_dirty = true;
                return Ok(());
            }
            // slot_sheet.dart _replace: ARGS slot index and the card.
            "dashboard-slot" => {
                let slot = a.parse::<usize>().context("位置无效")?;
                let card = args.get(1).map(String::as_str).unwrap_or("");
                let Some(slots) = self.settings.dashboard_view.slots.replacing(slot, card) else { return Ok(()) };
                let mut next = self.settings.clone();
                next.dashboard_view.slots = slots;
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.usage_recent_dirty = true;
                return Ok(());
            }
            // StatusSettingsSheet: appSetting.statusCardStyle and statusCardExitAddress.
            "dashboard-status" => {
                let b = args.get(1).map(String::as_str).unwrap_or("");
                let mut next = self.settings.clone();
                match a {
                    "style" => next.dashboard_view.status_classic = b == "classic",
                    "exit" => next.dashboard_view.status_no_exit = b != "true",
                    _ => bail!("未知状态卡设置"),
                }
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.tick_probes();
                return Ok(());
            }
            // _MemorySettingsSheet: appSetting.memoryTrend.
            "dashboard-memory-trend" => {
                let mut next = self.settings.clone();
                next.dashboard_view.memory_trend = a == "true";
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                return Ok(());
            }
            // _syncShown / ServiceStatusSheet: what the window has on screen.
            "dashboard-probes" => {
                let b = args.get(1).map(String::as_str).unwrap_or("");
                self.shown_services = a.parse::<usize>().context("服务数量无效")?.min(4);
                self.services_open = b == "true";
                self.tick_probes();
                return Ok(());
            }
            // ServiceManageView and _HideIpItem.
            "dashboard-services" => {
                let b = args.get(1).map(String::as_str).unwrap_or("");
                let mut next = self.settings.clone();
                let view = &mut next.dashboard_view;
                match a {
                    "hide-ip" => view.hide_ip = b == "true",
                    "toggle" => {
                        anyhow::ensure!(crate::service_probe::TARGETS.iter().any(|t| t.id == b), "未知服务");
                        let enabled = crate::service_probe::enabled(&view.service_order, &view.disabled_services);
                        if view.disabled_services.iter().any(|d| d == b) {
                            view.disabled_services.retain(|d| d != b);
                        } else if enabled.len() > 1 {
                            view.disabled_services.push(b.into());
                        }
                    }
                    "move" => {
                        let mut order: Vec<String> = crate::service_probe::ordered(&view.service_order).iter().map(|t| t.id.to_string()).collect();
                        let from = order.iter().position(|id| id == b).context("未知服务")?;
                        let to: usize = args.get(2).and_then(|v| v.parse().ok()).context("目标位置无效")?;
                        let moved = order.remove(from);
                        order.insert(to.min(order.len()), moved);
                        view.service_order = order;
                    }
                    _ => bail!("未知服务操作"),
                }
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.tick_probes();
                return Ok(());
            }
            "release-memory" => {
                self.release_memory();
                return Ok(());
            }
            "dashboard-check" => {
                let b = args.get(1).map(String::as_str).unwrap_or("");
                match a {
                    "ip" => self.probes.refresh_ip(),
                    "quality" => self.probes.refresh_quality(b),
                    "service" => self.probes.check([b.to_string()]),
                    "shown" => self.probes.check(self.services_on_card().iter().map(|t| t.id.to_string())),
                    _ => self.probes.check(
                        crate::service_probe::enabled(&self.settings.dashboard_view.service_order, &self.settings.dashboard_view.disabled_services)
                            .iter()
                            .map(|t| t.id.to_string()),
                    ),
                }
                self.tick_probes();
                return Ok(());
            }
            "request-preferences" => {
                let prefs: crate::request_view::Preferences = serde_json::from_str(a)?;
                prefs.validate()?;
                let mut next = self.settings.clone();
                next.request_view = prefs;
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            // backup_and_restore.dart _backupOnLocal / _backupOnWebDAV.
            "backup" | "dav-backup" | "backup-upstream" | "dav-backup-upstream" => {
                let upstream = action.ends_with("-upstream");
                let dav = action.starts_with("dav-");
                let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
                // The save dialog already asked before replacing a file, so
                // the archive is written beside it and moved over it.
                let target = if dav {
                    self.store.dir.join(format!("upload-{stamp}.zip"))
                } else {
                    std::path::PathBuf::from(a.trim().trim_matches('"'))
                };
                let staging = target.with_file_name(format!(".flclash-backup-{stamp}.zip"));
                let result = (|| -> Result<Vec<String>> {
                    let notes = if upstream {
                        crate::tools::upstream_export::export(&self.store, &self.settings, &staging)?
                    } else {
                        crate::tools::create_backup(&self.store, &self.settings, &staging)?;
                        Vec::new()
                    };
                    if dav {
                        let account = self.settings.dav.clone().context("请绑定WebDAV")?;
                        account.client()?.upload(&staging)?;
                    } else {
                        std::fs::rename(&staging, &target)?;
                    }
                    Ok(notes)
                })();
                let _ = std::fs::remove_file(&staging);
                let notes = result?;
                let message = if notes.is_empty() { "备份成功".to_string() } else { format!("备份成功\n\n{}", notes.join("\n")) };
                self.backup_alert = (self.backup_alert.0 + 1, "备份".into(), message);
            }
            // _restoreOnLocal / _restoreOnWebDAV with the picked RestoreOption.
            "restore" | "dav-restore" => {
                self.mitm_modules.ensure_restore_idle()?;
                if self.api.is_some() || self.child.is_some() {
                    bail!("恢复前请停止本程序的内核并断开连接，恢复后再启动");
                }
                let (path, option) = if action == "dav-restore" { ("", a) } else { (a.trim().trim_matches('"'), args.get(1).map(String::as_str).unwrap_or("all")) };
                let mode = crate::tools::RestoreMode::new(option, &self.settings.restore_strategy);
                let temporary = self.store.dir.join(format!(
                    "download-{}.zip",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_nanos()
                ));
                let result = (|| -> Result<(usize, Vec<String>)> {
                    let source = if action == "dav-restore" {
                        let account = self.settings.dav.clone().context("请绑定WebDAV")?;
                        account.client()?.download(&temporary)?;
                        temporary.as_path()
                    } else {
                        std::path::Path::new(path)
                    };
                    crate::tools::restore_backup_with_notes(&self.store, &mut self.settings, source, mode)
                })();
                if temporary.exists() {
                    let _ = std::fs::remove_file(temporary);
                }
                let (count, notes) = result?;
                self.icon_sets = std::sync::Arc::new(crate::icon_sets::IconSets::load(&self.store.dir));
                self.icon_sets_revision = self.icon_sets_revision.wrapping_add(1);
                self.mitm_modules.command("module-list", &[])?;
                self.mitm_modules.request_scan();
                self.apply_module_changes()?;
                self.settings_revision += 1;
                let message = if notes.is_empty() { "恢复成功".to_string() } else { format!("恢复成功\n\n{}", notes.join("\n")) };
                self.backup_alert = (self.backup_alert.0 + 1, "恢复".into(), message);
            }
            // WebDAVForm._submit / _delete and the 文件 item.
            "dav-save" => {
                let (uri, user, password) = (a, args.get(1).map(String::as_str).unwrap_or(""), args.get(2).map(String::as_str).unwrap_or(""));
                if let Some((_, message)) = crate::webdav::Dav::issue(uri, user, password) {
                    bail!("{message}");
                }
                let file_name = self.settings.dav.as_ref().map(|d| d.file_name.clone()).filter(|f| !f.is_empty()).unwrap_or_else(|| crate::webdav::DEFAULT_FILE_NAME.into());
                let mut next = self.settings.clone();
                next.dav = Some(crate::webdav::Dav { uri: uri.into(), user: user.into(), password: password.into(), file_name });
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.ping_dav();
            }
            "dav-delete" => {
                let mut next = self.settings.clone();
                next.dav = None;
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                self.ping_dav();
            }
            "dav-file" => {
                if let Some(message) = crate::webdav::Dav::file_name_issue(a) {
                    bail!("{message}");
                }
                let mut next = self.settings.clone();
                let account = next.dav.as_mut().context("请绑定WebDAV")?;
                account.file_name = a.trim().into();
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            "dav-ping" => self.ping_dav(),
            // about.dart _checkUpdate ("user") and bootstrap.dart autoCheckUpdate ("auto").
            "update-check" => self.check_update(a == "user"),
            "update-auto" => {
                let mut next = self.settings.clone();
                next.auto_check_update = a == "true";
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            // developer.dart 日志测试: a thousand app logs at once.
            // developer.dart: a banner of each level.
            "message-test" => {
                for level in crate::banners::Level::ALL {
                    self.notices.say(level, format!("{}: 这是一条消息。", level.name()));
                }
            }
            "logs-test" => {
                for line in crate::developer::test_logs(1000) {
                    self.push_log(line);
                }
            }
            // developer.dart 修剪缓存 (shakingStore): files no profile or
            // shared rule set owns. An unreadable index prunes nothing.
            "prune-cache" => {
                let ids = self.store.profiles()?.into_iter().map(|p| p.id).collect();
                let sets = self
                    .settings
                    .config_resources
                    .rule_providers
                    .iter()
                    .map(|p| p.file_name())
                    .collect();
                crate::developer::prune(&self.store.dir, &ids, &sets);
            }
            // about.dart onEnterDeveloperMode and developer.dart's switch.
            "developer-mode" => {
                let mut next = self.settings.clone();
                next.developer_mode = a == "true";
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
                // The five taps on the logo end with developerModeEnableTip.
                if args.get(1).is_some_and(|from| from == "about") {
                    self.notices.success("开发者模式已启用。");
                }
            }
            "update-channel" => {
                if !["stable", "pre"].contains(&a) {
                    bail!("未知更新渠道");
                }
                let mut next = self.settings.clone();
                next.update_channel = a.into();
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            "locale" => {
                if !a.is_empty() && !crate::i18n::supported().contains(&a) {
                    bail!("未知语言");
                }
                let mut next = self.settings.clone();
                next.locale = (!a.is_empty()).then(|| a.to_string());
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            "tailscale" => self.tailscale_action(a, args.get(1).map(String::as_str).unwrap_or(""))?,
            "usage" => self.usage_action(a, args.get(1).map(String::as_str).unwrap_or(""))?,
            // general.dart _connectionItems 流量统计: the runtime config's
            // process lookup follows it (forTrafficStatistics).
            "traffic-statistics" => {
                let on = match a {
                    "true" => true,
                    "false" => false,
                    _ => bail!("无效的开关"),
                };
                let mut next = self.settings.clone();
                next.traffic_statistics = on;
                self.settings_revision += 1;
                self.save_runtime_settings(next, "流量统计")?;
                self.usage_dirty = true;
                self.usage_recent_dirty = true;
                // core_manager.dart: turned off, the core's last batches are
                // taken and it stops recording.
                if !on {
                    self.usage_end();
                }
            }
            "open-link" => crate::app_update::open(match a {
                "project" => "https://git.eula.uk/scalp/flclash-rs",
                "upstream" => "https://github.com/chen08209/FlClash",
                "core" => "https://github.com/concord-net/concord",
                _ => bail!("未知链接"),
            })?,
            "update-download" => self.download_update(a.into()),
            "update-cancel" => self.cancel_update(),
            "update-discard" => self.discard_update(),
            "update-install" => self.install_update(),
            "update-test" => self.test_update_download(),
            "update-open" => crate::app_update::open(&crate::app_update::release_page(crate::app_update::SITE, a))?,
            "restore-strategy" => {
                if !["compatible", "override"].contains(&a) {
                    bail!("未知恢复策略");
                }
                let mut next = self.settings.clone();
                next.restore_strategy = a.into();
                self.store.save_settings(&next)?;
                self.settings = next;
                self.settings_revision += 1;
            }
            "save-app-override" => {
                // A DNS / 虚拟网卡 / 内核 page (PatchOverrideTarget) written
                // into the app overrides.
                let spec = crate::override_form::app_spec(a).context("未知覆写页")?;
                let mut yaml = crate::tools::parse_overrides(&crate::tools::overrides(&self.store)?)?;
                crate::override_form::put_app_section(spec, &mut yaml, args.get(1).map(String::as_str).unwrap_or(""))?;
                self.save_overrides(&serde_yaml::to_string(&yaml)?)?;
            }
            "save-overrides" => {
                self.save_overrides(a)?;
            }
            "export-logs" => {
                crate::logs::export_file(
                    &self.logs.iter().cloned().collect::<Vec<_>>(),
                    std::path::Path::new(a),
                )?;
                self.notices.success(EXPORTED);
            }
            "save-general" => {
                let value: Value = serde_json::from_str(a)?;
                let mut yaml =
                    crate::tools::parse_overrides(&crate::tools::overrides(&self.store)?)?;
                let mut patch = serde_yaml::Mapping::new();
                for key in ["allow-lan", "log-level", "find-process-mode"] {
                    if let Some(value) = value.get(key) {
                        patch.insert(key.into(), serde_yaml::to_value(value)?);
                    }
                }
                crate::tools::merge(&mut yaml, serde_yaml::Value::Mapping(patch));
                self.save_overrides(&serde_yaml::to_string(&yaml)?)?;
            }
            // resources.dart _updateAutoUpdate / _updateInterval: [enabled, hours].
            "geo-update" => {
                let hours = args.get(1).map(|h| h.trim()).unwrap_or("");
                if let Some(issue) = crate::resources::interval_issue(hours) {
                    bail!(issue);
                }
                let hours: u64 = hours.parse()?;
                let mut yaml = crate::tools::parse_overrides(&crate::tools::overrides(&self.store)?)?;
                let mut patch = serde_yaml::Mapping::new();
                patch.insert("geo-auto-update".into(), (a == "true").into());
                patch.insert("geo-update-interval".into(), hours.into());
                crate::tools::merge(&mut yaml, serde_yaml::Value::Mapping(patch));
                self.save_overrides(&serde_yaml::to_string(&yaml)?)?;
                self.last_resource_scan = Instant::now() - crate::subscriptions::CHECK_INTERVAL;
            }
            // _GeoResourceItem._updateUrl: [name, url].
            "geo-url" => {
                let geo = crate::resources::geo(a).context("未知地理资源")?;
                let url = args.get(1).map(|u| u.trim()).unwrap_or("");
                if let Some(issue) = crate::resources::geo_url_issue(url) {
                    bail!(issue);
                }
                let mut yaml = crate::tools::parse_overrides(&crate::tools::overrides(&self.store)?)?;
                let urls = serde_yaml::Mapping::from_iter([(geo.key.into(), url.into())]);
                let patch = serde_yaml::Mapping::from_iter([("geox-url".into(), serde_yaml::Value::Mapping(urls))]);
                crate::tools::merge(&mut yaml, serde_yaml::Value::Mapping(patch));
                self.save_overrides(&serde_yaml::to_string(&yaml)?)?;
                self.load_resources()?;
            }
            "copy-link" => {
                self.clipboard_text = a.to_owned();
                self.clipboard_revision = self.clipboard_revision.wrapping_add(1);
                self.notices.info(COPIED);
            }
            "update-resources" => self.update_all_resources()?,
            "update-resource" => {
                self.counter.refresh();
                let (kind, name) = a.split_once(':').context("无效资源")?;
                if kind == "geo" {
                    let geo = crate::resources::geo(name).context("未知地理资源")?;
                    self.update_geo(geo, true)?;
                    self.load_resources()?;
                    return Ok(());
                }
                if kind == "module" {
                    self.mitm_modules.sync_resources(Some(name.parse()?))?;
                    self.load_resources()?;
                    return Ok(());
                }
                if kind == "script" {
                    let script = self.settings.config_resources.scripts.iter().find(|s| s.id == name).context("脚本已删除")?;
                    self.resource_downloads.enqueue(script.clone())?;
                    self.load_resources()?;
                    return Ok(());
                }
                if kind == "icon-set" {
                    let set = self.icon_sets.find(name)?.clone();
                    self.icon_set_jobs.enqueue(crate::icon_sets::Job::Sync(set.clone()));
                    self.load_resources()?;
                    return Ok(());
                }
                if kind == "app-rules" {
                    let set = self
                        .settings
                        .config_resources
                        .rule_providers
                        .iter()
                        .find(|p| p.id == name && p.is_remote())
                        .context("规则集合已删除")?;
                    self.rule_set_compiles.enqueue(&set.id, true);
                    self.load_resources()?;
                    return Ok(());
                }
                if !matches!(kind, "proxies" | "rules") {
                    bail!("该资源不能通过控制接口更新");
                }
                self.api()?
                    .request(Method::PUT, &["providers", kind, name], None)?;
                self.notices.info(format!("{name} 已更新"));
            }
            _ => bail!("未知工具操作"),
        }
        Ok(())
    }
    fn refresh_custom_view(&mut self) -> Result<()> {
        let profile = self
            .store
            .profiles()?
            .into_iter()
            .find(|p| p.id == self.configuration_profile_id);
        if self.shared_configuration() || profile.is_some_and(|p| p.custom) {
            let raw = self.custom_virtual_raw()?;
            self.configuration_custom_rows = if self.configuration_custom_section == "providers" {
                crate::custom_profiles::provider_rows(
                    &raw,
                    &self.store.profiles()?,
                    &self.settings.config_resources.rule_providers,
                    &self.store.dir,
                )?
            } else if self.configuration_custom_section == "dialers" {
                let profile = self.store.profiles()?.into_iter().find(|p| p.id == self.configuration_profile_id).context("配置不存在")?;
                crate::proxy_dialers::rows(&crate::store::validate_profile(&raw)?, &self.local_proxy_kinds(), &profile.proxy_dialers, &crate::custom_profiles::token(&raw))
            } else if self.configuration_custom_section == "more" {
                Vec::new()
            } else if crate::override_form::spec(&self.configuration_custom_section).is_some() {
                crate::custom_profiles::override_rows(&raw, &self.configuration_custom_section)?
            } else {
                crate::custom_profiles::view(&raw, &self.configuration_custom_section)?
            };
            self.configuration_custom_token = crate::custom_profiles::token(&raw);
            let mut taken: Vec<String> = self
                .settings
                .config_resources
                .local_proxies
                .iter()
                .filter_map(|p| p["name"].as_str().map(str::to_owned))
                .collect();
            for p in self.store.profiles()?.into_iter().filter(|p| p.custom) {
                let y = crate::store::validate_profile(&crate::profile_ops::raw(&self.store, &p.id)?)?;
                taken.extend(
                    y["proxy-groups"]
                        .as_sequence()
                        .into_iter()
                        .flatten()
                        .filter_map(|g| g["name"].as_str().map(str::to_owned)),
                );
            }
            self.configuration_taken_names = taken;
            // customProfileDataProvider for the group form.
            let y = crate::store::validate_profile(&raw)?;
            let context = crate::group_form::Context {
                nodes: self
                    .settings
                    .config_resources
                    .local_proxies
                    .iter()
                    .filter_map(|p| Some((p["name"].as_str()?.to_string(), p["type"].as_str().unwrap_or("").to_string())))
                    .collect(),
                groups: y["proxy-groups"]
                    .as_sequence()
                    .into_iter()
                    .flatten()
                    .filter_map(|g| {
                        let proxies = g["proxies"].as_sequence().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect();
                        Some((g["name"].as_str()?.to_string(), g["type"].as_str().unwrap_or("").to_string(), proxies))
                    })
                    .collect(),
                providers: self.store.profiles()?.into_iter().filter(|p| !p.custom).map(|p| p.name).collect(),
                rule_sets: self
                    .settings
                    .config_resources
                    .rule_providers
                    .iter()
                    .map(|p| p.label.clone())
                    .chain(y["rule-providers"].as_mapping().into_iter().flatten().filter_map(|(k, _)| k.as_str().map(str::to_owned)))
                    .collect(),
            };
            // customRuleIssues on the rule list.
            if self.configuration_custom_section == "rules" {
                for row in &mut self.configuration_custom_rows {
                    if let Some(issue) = crate::rule_form::issue(&row.yaml, &context) {
                        row.members = "invalid".into();
                        row.kind = issue.into();
                    }
                }
            }
            if !self.shared_configuration() {
                let profile = self.store.profiles()?.into_iter().find(|p| p.id == self.configuration_profile_id).context("配置不存在")?;
                let providers = crate::custom_profiles::provider_rows(
                    &raw,
                    &self.store.profiles()?,
                    &self.settings.config_resources.rule_providers,
                    &self.store.dir,
                )?;
                let dialers = crate::proxy_dialers::rows(&y, &self.local_proxy_kinds(), &profile.proxy_dialers, "");
                self.configuration_custom_overview = crate::custom_profiles::overview(&y, &context, &providers, &dialers);
            }
            self.configuration_group_context = serde_json::to_string(&context)?;
            self.configuration_targets = crate::configuration::targets(&raw);
        } else {
            self.configuration_custom_rows.clear();
            self.configuration_custom_token.clear();
        }
        self.configuration_view = self.configuration_view.wrapping_add(1);
        Ok(())
    }
    /// custom.dart _import: read the bytes, then replace a non-empty profile
    /// only after the user confirms.
    fn custom_import_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        let profile = self.configuration_profile_id.clone();
        match action {
            "custom-import-file" => {
                self.custom_import_token(&profile, arg(1))?;
                let path = std::path::Path::new(arg(0));
                if std::fs::metadata(path).context("无法读取所选文件")?.len() > 4 * 1024 * 1024 {
                    bail!("文件超过 4 MiB");
                }
                let bytes = std::fs::read(path).context("无法读取所选文件")?;
                self.custom_import_read(&profile, arg(1), &bytes)
            }
            "custom-import-url" => {
                if self.custom_import_download.is_some() {
                    bail!("正在导入，请稍候");
                }
                self.custom_import_token(&profile, arg(1))?;
                let url = arg(0).trim().to_string();
                let proxy = self.local_proxy();
                let (send, receive) = mpsc::channel();
                let thread = std::thread::Builder::new()
                    .name("custom-import".into())
                    .spawn(move || {
                        let _ = send.send(crate::subscriptions::download_import(
                            &url,
                            proxy.as_deref(),
                        ));
                    })?;
                self.custom_import_download = Some(CustomImportDownload {
                    profile,
                    token: arg(1).into(),
                    receive,
                    thread: Some(thread),
                });
                Ok(())
            }
            "custom-import-confirm" | "custom-import-cancel" => {
                let Some(pending) = self
                    .custom_import_pending
                    .take()
                    .filter(|p| p.nonce == arg(0) && p.profile == profile)
                else {
                    bail!("该导入已失效，请重新导入");
                };
                if action == "custom-import-cancel" {
                    return Ok(());
                }
                self.apply_custom_import(&pending.profile, &pending.token, pending.plan)
            }
            _ => bail!("未知导入操作"),
        }
    }
    fn custom_import_token(&self, profile: &str, token: &str) -> Result<()> {
        if profile != self.configuration_profile_id
            || token != crate::custom_profiles::token(&self.custom_virtual_raw()?)
        {
            bail!("配置已变化，请重新打开此配置后导入");
        }
        Ok(())
    }
    fn tick_custom_import(&mut self) -> bool {
        let Some(download) = self.custom_import_download.as_mut() else {
            return false;
        };
        let result = match download.receive.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("导入下载异常结束")),
        };
        let mut download = self.custom_import_download.take().unwrap();
        if let Some(thread) = download.thread.take() {
            let _ = thread.join();
        }
        let outcome = result.and_then(|bytes| {
            self.custom_import_token(&download.profile, &download.token)?;
            self.custom_import_read(&download.profile, &download.token, &bytes)
        });
        if let Err(error) = outcome {
            self.error_message = format!("导入：{error:#}");
        }
        true
    }
    /// ProfilesAction.readCustomImport: what the app already holds.
    fn custom_import_app(&self, profile: &str) -> Result<crate::custom_import::ImportApp> {
        let mut app = crate::custom_import::ImportApp::default();
        for p in self.store.profiles()? {
            app.profile_labels.insert(p.name.clone());
            if !p.custom {
                app.provider_names.insert(p.name.clone());
            }
            if !p.custom && p.remote() {
                app.profile_sources.push((
                    crate::custom_import::ProviderSource {
                        url: p.source.trim().into(),
                        age_secret_key: p.age_secret_key.clone(),
                    },
                    p.name.clone(),
                ));
            }
            if p.custom && p.id != profile {
                let y = crate::store::validate_profile(&crate::profile_ops::raw(
                    &self.store,
                    &p.id,
                )?)?;
                for g in y["proxy-groups"].as_sequence().into_iter().flatten() {
                    if let Some(name) = g["name"].as_str() {
                        app.group_names.insert(name.into());
                    }
                }
            }
        }
        // ProfilesAction.readCustomImport: the shared rule sets by label and url.
        for p in &self.settings.config_resources.rule_providers {
            app.rule_provider_labels.insert(p.label.clone());
            if p.is_remote() {
                app.rule_provider_sources.push((
                    crate::custom_import::ProviderSource { url: p.url.clone(), age_secret_key: String::new() },
                    p.label.clone(),
                ));
            }
        }
        app.proxies = self
            .settings
            .config_resources
            .local_proxies
            .iter()
            .map(|p| p.as_ref().clone())
            .collect();
        app.capabilities = crate::core_capabilities::current();
        Ok(app)
    }
    fn custom_import_read(&mut self, profile: &str, token: &str, bytes: &[u8]) -> Result<()> {
        let app = self.custom_import_app(profile)?;
        let plan = crate::custom_import::read(bytes, &app).map_err(anyhow::Error::new)?;
        let current = self
            .store
            .profiles()?
            .into_iter()
            .find(|p| p.id == profile)
            .context("配置不存在")?;
        let raw = crate::store::validate_profile(&crate::profile_ops::raw(&self.store, profile)?)?;
        if crate::custom_import::is_empty(&raw, current.proxy_dialers.len()) {
            return self.apply_custom_import(profile, token, plan);
        }
        let nonce = crate::configuration::fresh_id();
        self.custom_import_pending = Some(PendingCustomImport {
            profile: profile.into(),
            token: token.into(),
            nonce: nonce.clone(),
            plan,
        });
        self.custom_import_prompt = vec![
            "confirm".into(),
            "导入会替换此配置现有的策略组、规则和设置".into(),
            nonce,
        ];
        self.custom_import_revision = self.custom_import_revision.wrapping_add(1);
        Ok(())
    }
    /// ProfilesAction.importCustomProfile: providers are saved before the
    /// groups naming them and loaded afterwards. Adapter: the custom file,
    /// shared proxies and dialers commit in one validated transaction, and
    /// the profiles it added are removed again if that fails.
    fn apply_custom_import(
        &mut self,
        profile: &str,
        token: &str,
        plan: crate::custom_import::CustomProfileImport,
    ) -> Result<()> {
        self.custom_import_token(profile, token)?;
        let base = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let existing: std::collections::HashSet<String> =
            self.store.profiles()?.into_iter().map(|p| p.id).collect();
        let mut created: Vec<crate::store::Profile> = Vec::new();
        let rollback = |store: &Store, created: &[crate::store::Profile]| {
            for p in created.iter().rev() {
                let _ = store.remove_profile(&p.id, None, None);
            }
        };
        for (index, provider) in plan.proxy_providers.iter().enumerate() {
            let mut id = base + index as u128;
            while existing.contains(&id.to_string()) {
                id += plan.proxy_providers.len() as u128 + 1;
            }
            let remote = !provider.url.is_empty();
            let p = crate::store::Profile {
                id: id.to_string(),
                name: provider.label.clone(),
                source: provider.url.clone(),
                auto_update: remote,
                age_secret_key: provider.age_secret_key.clone(),
                last_update: (!remote).then(crate::subscriptions::unix_now),
                ..Default::default()
            };
            // A remote provider starts empty and is downloaded afterwards; a
            // local one keeps its inline proxies (a file one starts empty).
            let content = if !remote && !provider.content.is_empty() {
                provider.content.as_bytes().to_vec()
            } else {
                b"proxies: []\n".to_vec()
            };
            if let Err(error) = self.store.commit_profile(&p, &content, None) {
                rollback(&self.store, &created);
                return Err(error.context(format!("无法添加代理集合 {}", provider.label)));
            }
            created.push(p);
        }
        // importCustomProfile: rule providers become shared sets; a local one
        // is saved with its content, a remote one is downloaded afterwards.
        let home = self.store.dir.clone();
        let mut sets = Vec::new();
        for provider in &plan.rule_providers {
            let source = plan
                .rule_provider_definitions
                .iter()
                .find(|(label, _)| *label == provider.label)
                .map(|(_, m)| m.clone())
                .unwrap_or_default();
            let mut set = crate::rule_sets::RuleProvider {
                id: crate::rule_sets::fresh_id(),
                label: provider.label.clone(),
                url: provider.url.clone(),
                behavior: source.get("behavior").and_then(|v| v.as_str()).filter(|b| crate::rule_sets::BEHAVIORS.contains(b)).unwrap_or("classical").into(),
                format: source.get("format").and_then(|v| v.as_str()).filter(|f| crate::rule_sets::FORMATS.contains(f)).unwrap_or("yaml").into(),
                last_update: 0,
            };
            if !set.is_remote() {
                set.format = "yaml".into();
                let content = if provider.content.is_empty() { "payload: []\n".to_string() } else { provider.content.clone() };
                let path = set.path(&home);
                std::fs::create_dir_all(path.parent().unwrap())?;
                std::fs::write(&path, content)?;
                set.last_update = crate::subscriptions::unix_now();
            }
            sets.push(set);
        }
        let set_files: Vec<_> = sets.iter().filter(|s| !s.is_remote()).map(|s| s.path(&home)).collect();
        let result = (|| -> Result<()> {
            let mut settings = self.settings.clone();
            settings.config_resources.rule_providers.extend(sets.iter().cloned());
            settings
                .config_resources
                .local_proxies
                .extend(plan.proxies.iter().cloned().map(|m| Arc::new(serde_yaml::Value::Mapping(m))));
            let mut profiles = self.store.profiles()?;
            let target = profiles
                .iter_mut()
                .find(|p| p.id == profile)
                .context("配置不存在")?;
            // importCustomProfile: the dialers are cleared, as the file's are skipped.
            target.proxy_dialers.clear();
            let raw =
                crate::store::validate_profile(&crate::profile_ops::raw(&self.store, profile)?)?;
            let next = serde_yaml::to_string(&crate::custom_import::apply(&raw, &plan))?;
            self.commit_configuration_files(settings, profiles, vec![(profile.into(), next.into_bytes())])
        })();
        if let Err(error) = result {
            rollback(&self.store, &created);
            for file in &set_files {
                let _ = std::fs::remove_file(file);
            }
            return Err(error);
        }
        for set in &sets {
            self.rule_set_compiles.enqueue(&set.id, set.is_remote());
        }
        for p in created.into_iter().filter(|p| p.remote()) {
            self.queue_update(p, false)?;
        }
        self.refresh_custom_view()?;
        self.configuration_saved = self.configuration_saved.wrapping_add(1);
        // custom.dart _import: customImportSkipped(count).
        if plan.skipped > 0 {
            self.custom_import_prompt = vec![
                "notice".into(),
                format!("已跳过 {} 项界面不支持的设置", plan.skipped),
                String::new(),
            ];
            self.custom_import_revision = self.custom_import_revision.wrapping_add(1);
        }
        Ok(())
    }
    /// The shared local proxies as (name, type).
    fn local_proxy_kinds(&self) -> Vec<(String, String)> {
        self.settings
            .config_resources
            .local_proxies
            .iter()
            .filter_map(|p| Some((p["name"].as_str()?.to_string(), p["type"].as_str().unwrap_or("").to_string())))
            .collect()
    }
    /// The dialog opened for the app's own resources rather than a profile.
    fn shared_configuration(&self) -> bool {
        self.configuration_profile_id.is_empty()
    }
    fn custom_virtual_raw(&self) -> Result<Vec<u8>> {
        if self.shared_configuration() {
            let mut y: serde_yaml::Value = serde_yaml::from_str("{proxies: [], proxy-groups: [], rules: []}")?;
            crate::configuration::inject_local(&mut y, &Default::default(), &self.settings.config_resources);
            return Ok(serde_yaml::to_string(&y)?.into_bytes());
        }
        let raw = crate::profile_ops::raw(&self.store, &self.configuration_profile_id)?;
        let profile = self
            .store
            .profiles()?
            .into_iter()
            .find(|p| p.id == self.configuration_profile_id)
            .context("配置不存在")?;
        let mut y = crate::store::validate_profile(&raw)?;
        crate::configuration::inject_local(&mut y, &profile, &self.settings.config_resources);
        Ok(serde_yaml::to_string(&y)?.into_bytes())
    }
    fn custom_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        if action == "new-custom" {
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .to_string();
            let profile = crate::store::Profile {
                id: id.clone(),
                name: if arg(0).trim().is_empty() {
                    "未命名".into()
                } else {
                    arg(0).trim().into()
                },
                custom: true,
                auto_update: false,
                last_update: Some(crate::subscriptions::unix_now()),
                ..Default::default()
            };
            self.store.commit_profile(
                &profile,
                b"proxies: []\nproxy-groups: []\nrules: []\n",
                None,
            )?;
            self.configuration_profile_id = id;
            self.configuration_left_section = None;
            self.configuration_custom_section = "proxy-groups".into();
            self.refresh_custom_view()?;
            self.configuration_open = self.configuration_open.wrapping_add(1);
            return Ok(());
        }
        // advanced.dart opens CustomProxiesView with no profile behind it.
        let shared = self.shared_configuration()
            && matches!(action, "custom-delete" | "custom-delete-preview" | "custom-move" | "custom-save" | "custom-proxies-quick");
        if !shared
            && !self
                .store
                .profiles()?
                .iter()
                .any(|p| p.id == self.configuration_profile_id && p.custom)
        {
            bail!("请先打开自定义配置");
        }
        if action.starts_with("custom-import") {
            return self.custom_import_command(action, args);
        }
        if action == "custom-section" {
            if !crate::custom_profiles::SECTIONS.contains(&arg(0)) {
                bail!("未知分类");
            }
            self.configuration_custom_section = arg(0).into();
            self.refresh_custom_view()?;
            return Ok(());
        }
        let raw = self.custom_virtual_raw()?;
        let supplied = if matches!(action, "custom-delete" | "custom-delete-preview" | "custom-duplicate" | "custom-rule-presets" | "custom-rules-quick" | "custom-proxies-quick") {
            arg(1)
        } else {
            arg(2)
        };
        if supplied != crate::custom_profiles::token(&raw) {
            bail!("配置已变化，请关闭编辑器并重新打开此项目");
        }
        // dialers.dart _handleSelect: [proxy, target ("" for none), token].
        if action == "custom-dialer" {
            let y = crate::store::validate_profile(&raw)?;
            let mut profiles = self.store.profiles()?;
            let profile = profiles.iter_mut().find(|p| p.id == self.configuration_profile_id).context("配置不存在")?;
            let local = self.local_proxy_kinds();
            if !crate::proxy_dialers::rows(&y, &local, &profile.proxy_dialers, "").iter().any(|r| r.key == arg(0)) {
                bail!("该节点未被策略组引用");
            }
            if arg(1).is_empty() {
                profile.proxy_dialers.remove(arg(0));
            } else {
                if !crate::proxy_dialers::options(&y, &local, &profile.proxy_dialers, arg(0)).iter().any(|r| r.providers != "header" && r.key == arg(1)) {
                    bail!("{} 会回到 {}，不能作为它的拨号代理", arg(1), arg(0));
                }
                profile.proxy_dialers.insert(arg(0).into(), arg(1).into());
            }
            self.commit_configuration_files(self.settings.clone(), profiles, Vec::new())?;
            self.refresh_custom_view()?;
            self.configuration_saved = self.configuration_saved.wrapping_add(1);
            return Ok(());
        }
        let section = &self.configuration_custom_section;
        // groups.dart / custom_proxies.dart select several to delete at once.
        let keys: Vec<&str> = if matches!(section.as_str(), "proxies" | "proxy-groups" | "rules") {
            arg(0).split(',').filter(|k| !k.is_empty()).collect()
        } else {
            vec![arg(0)]
        };
        if action == "custom-delete-preview" {
            let message = crate::config_dependencies::delete_message(&self.store, &self.configuration_profile_id, section, &keys, &raw)?;
            self.configuration_delete = vec![self.configuration_profile_id.clone(), section.clone(), arg(0).into(), arg(1).into(), arg(2).into(), message];
            self.configuration_delete_revision = self.configuration_delete_revision.wrapping_add(1);
            return Ok(());
        }
        // custom_proxies.dart _handleQuickEdit on the list: [links, token,
        // "confirmed" once the proxies it removes were shown].
        let quick = if action == "custom-proxies-quick" && self.configuration_custom_section == "proxies" {
            match self.quick_proxies(&raw, arg(0), arg(2) == "confirmed")? {
                Some(next) => next,
                None => return Ok(()),
            }
        } else {
            Vec::new()
        };
        if action == "custom-save" && self.configuration_custom_section == "proxy-groups" {
            self.check_group_filters(arg(1))?;
        }
        let section = &self.configuration_custom_section;
        let next = match action {
            "custom-proxies-quick" if section == "proxies" => quick,
            "custom-delete" if keys.len() > 1 => crate::custom_profiles::delete_all(&raw, section, &keys)?,
            "custom-delete" => crate::custom_profiles::edit(&raw, section, arg(0), None)?,
            "custom-duplicate" if section == "rules" => crate::custom_profiles::duplicate_rule(&raw, arg(0).parse()?)?,
            "custom-duplicate" if section == "proxy-groups" => crate::custom_profiles::duplicate_group(&raw, arg(0).parse()?)?,
            // RulePresetSheet: [comma-separated preset keys, token].
            "custom-rule-presets" if section == "rules" => {
                let keys: Vec<&str> = arg(0).split(',').filter(|k| !k.is_empty()).collect();
                crate::custom_profiles::put_rules(&raw, crate::rule_form::preset_rules(&keys), false)?
            }
            // _handleQuickEdit: [the list's text, token].
            "custom-rules-quick" if section == "rules" => {
                crate::custom_profiles::put_rules(&raw, crate::rule_form::decode_list(arg(0))?, true)?
            }
            "custom-move" => {
                crate::custom_profiles::move_item(&raw, section, arg(0).parse()?, arg(1).parse()?)?
            }
            "custom-save" => {
                if section == "providers" {
                    crate::custom_profiles::save_provider_options(&raw, arg(0), arg(1))?
                } else if crate::override_form::spec(section).is_some() {
                    crate::custom_profiles::save_section(&raw, section, arg(1))?
                } else {
                    crate::custom_profiles::edit(&raw, section, arg(0), Some(arg(1)))?
                }
            }
            _ => bail!("未知自定义配置操作"),
        };
        if section == "proxies" {
            let y: serde_yaml::Value = serde_yaml::from_slice(&next)?;
            let mut settings = self.settings.clone();
            let mut nodes = y["proxies"].as_sequence().cloned().unwrap_or_default();
            let mut profiles = self.store.profiles()?;
            let mut files = Vec::new();
            let old_name = arg(0).parse::<usize>().ok().and_then(|i| {
                serde_yaml::from_slice::<serde_yaml::Value>(&raw)
                    .ok()
                    .and_then(|v| v["proxies"][i]["name"].as_str().map(str::to_owned))
            });
            let new_name = if action == "custom-save" {
                serde_yaml::from_str::<serde_yaml::Value>(arg(1))
                    .ok()
                    .and_then(|v| v["name"].as_str().map(str::to_owned))
            } else {
                None
            };
            for profile in profiles.iter_mut().filter(|p| p.custom) {
                let source = crate::profile_ops::raw(&self.store, &profile.id)?;
                let mut value = crate::store::validate_profile(&source)?;
                if profile.id == self.configuration_profile_id {
                    for node in &nodes {
                        if let Some(name) = node["name"].as_str() {
                            profile.proxy_dialers.remove(name);
                        }
                        if let (Some(name), Some(dialer)) =
                            (node["name"].as_str(), node["dialer-proxy"].as_str())
                        {
                            profile.proxy_dialers.insert(name.into(), dialer.into());
                        }
                    }
                    value["proxies"] = serde_yaml::Value::Sequence(Vec::new());
                }
                if let (Some(old), Some(new)) = (&old_name, &new_name) {
                    if old != new {
                        let follows = crate::config_proxy_references::can_rename_node(&value, old, new);
                        if follows {
                            crate::config_proxy_references::rename_picks(profile, &value, &std::collections::HashMap::from([(old.clone(), new.clone())]), false);
                            crate::custom_profiles::rename_target(&mut value, old, new)?;
                        }
                        if let Some(d) = profile.proxy_dialers.remove(old) {
                            if profile.id != self.configuration_profile_id {
                                profile.proxy_dialers.insert(new.clone(), d);
                            }
                        }
                        for d in profile.proxy_dialers.values_mut() {
                            if follows && d == old {
                                *d = new.clone();
                            }
                        }
                    }
                }
                let bytes = serde_yaml::to_string(&value)?.into_bytes();
                if bytes != source {
                    files.push((profile.id.clone(), bytes));
                }
            }
            for node in &mut nodes {
                if let Some(map) = node.as_mapping_mut() {
                    map.shift_remove(serde_yaml::Value::String("dialer-proxy".into()));
                }
            }
            settings.config_resources.local_proxies =
                nodes.into_iter().map(std::sync::Arc::new).collect();
            for profile in profiles.iter_mut().filter(|p| p.custom) {
                profile.proxy_dialers.retain(|name, _| {
                    settings
                        .config_resources
                        .local_proxies
                        .iter()
                        .any(|node| node["name"].as_str() == Some(name.as_str()))
                });
            }
            self.commit_configuration_files(settings, profiles, files)?;
            self.refresh_custom_view()?;
            self.configuration_saved = self.configuration_saved.wrapping_add(1);
            return Ok(());
        }
        // The virtual node pool is not copied into a profile file.
        let mut next_y: serde_yaml::Value = serde_yaml::from_slice(&next)?;
        let original = crate::profile_ops::raw(&self.store, &self.configuration_profile_id)?;
        let original_y: serde_yaml::Value = serde_yaml::from_slice(&original)?;
        next_y["proxies"] = original_y["proxies"].clone();
        let next = serde_yaml::to_string(&next_y)?.into_bytes();
        if section == "proxy-groups" && action == "custom-save" {
            let icon = serde_yaml::from_str::<serde_yaml::Value>(arg(1)).ok().and_then(|v| v["icon"].as_str().map(str::to_owned));
            if let Some(icon) = icon.filter(|i| !i.trim().is_empty()) {
                let mut sets = self.icon_sets.as_ref().clone();
                sets.record(&icon, crate::subscriptions::unix_now());
                self.put_icon_sets(sets)?;
            }
            if let Some((old, new)) = arg(0).parse::<usize>().ok().and_then(|i| {
                Some((original_y["proxy-groups"][i]["name"].as_str()?, next_y["proxy-groups"][i]["name"].as_str()?))
            }).filter(|(old, new)| old != new) {
                let mut profiles = self.store.profiles()?;
                let profile = profiles.iter_mut().find(|p| p.id == self.configuration_profile_id).context("配置不存在")?;
                crate::config_proxy_references::rename_picks(profile, &original_y, &std::collections::HashMap::from([(old.into(), new.into())]), true);
                for dialer in profile.proxy_dialers.values_mut() {
                    if dialer == old { *dialer = new.into(); }
                }
                self.commit_configuration_files(self.settings.clone(), profiles, vec![(self.configuration_profile_id.clone(), next)])?;
                self.refresh_custom_view()?;
                self.configuration_saved = self.configuration_saved.wrapping_add(1);
                return Ok(());
            }
        }
        let (edit, _) =
            crate::profile_ops::FileEdit::open(&self.store, &self.configuration_profile_id)?;
        self.file_edit = Some(edit);
        self.save_profile_file(
            &self.configuration_profile_id.clone(),
            std::str::from_utf8(&next)?,
        )?;
        self.refresh_custom_view()?;
        self.configuration_saved = self.configuration_saved.wrapping_add(1);
        Ok(())
    }
    /// IconSetsAction.importUrl / sync finishing in the background.
    fn tick_icon_sets(&mut self) -> Result<bool> {
        let before = self.icon_set_jobs.ids();
        let Some((job, result)) = self.icon_set_jobs.tick(self.local_proxy()) else {
            return Ok(before != self.icon_set_jobs.ids());
        };
        let id = job.id().to_string();
        let name = self.icon_sets.sets.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
        let text = match result {
            Ok(text) => text,
            Err(error) => return self.resource_failed(&format!("icon-set:{id}"), &name, error),
        };
        let mut next = self.icon_sets.as_ref().clone();
        let name = crate::icon_sets::apply(&mut next, job, &text, crate::subscriptions::unix_now())?;
        self.put_icon_sets(next)?;
        Ok(true)
    }
    fn put_icon_sets(&mut self, next: crate::icon_sets::IconSets) -> Result<()> {
        next.save(&self.store.dir)?;
        self.icon_sets = std::sync::Arc::new(next);
        self.icon_sets_revision = self.icon_sets_revision.wrapping_add(1);
        Ok(())
    }
    /// icon_sets.dart IconSetsView and the picker's records:
    /// icon-set-import-url [url, name], icon-set-import-file [path],
    /// icon-set-options [id, name, url], icon-set-sync [id],
    /// icon-set-delete [id], icon-set-move [from, to], icon-record-delete [url].
    fn icon_set_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        use crate::icon_sets::Job;
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("").trim();
        let mut next = self.icon_sets.as_ref().clone();
        match action {
            "icon-set-import-url" => {
                if let Some(issue) = crate::rule_sets::url_issue(arg(0)) {
                    bail!(issue);
                }
                if !arg(1).is_empty() {
                    if let Some(issue) = crate::icon_sets::name_issue(arg(1)) {
                        bail!(issue);
                    }
                }
                self.icon_set_jobs.enqueue(Job::Import { url: arg(0).into(), name: arg(1).into() });
                return Ok(());
            }
            "icon-set-import-file" => {
                let path = std::path::Path::new(arg(0));
                let meta = std::fs::metadata(path).context("无法读取文件")?;
                if meta.len() as usize > crate::icon_sets::MAX_DOCUMENT {
                    bail!("图标集超过 8 MiB");
                }
                let bytes = std::fs::read(path).context("无法读取文件")?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let name = crate::icon_sets::import_content(&mut next, &name, &String::from_utf8_lossy(&bytes), crate::subscriptions::unix_now())?;
            }
            // _handleEditOptions: a local set renames; a remote one with a
            // new url syncs from it.
            "icon-set-options" => {
                let held = next.find(arg(0))?.clone();
                let mut edited = held.clone();
                if held.is_remote() {
                    if let Some(issue) = crate::rule_sets::url_issue(arg(2)) {
                        bail!(issue);
                    }
                    if !arg(1).is_empty() {
                        if let Some(issue) = crate::icon_sets::name_issue(arg(1)) {
                            bail!(issue);
                        }
                        edited.name = arg(1).into();
                    }
                    edited.url = arg(2).into();
                    if edited.url != held.url {
                        self.icon_set_jobs.enqueue(Job::Sync(edited));
                        return Ok(());
                    }
                } else {
                    if let Some(issue) = crate::icon_sets::name_issue(arg(1)) {
                        bail!(issue);
                    }
                    edited.name = arg(1).into();
                }
                if edited == held {
                    return Ok(());
                }
                next.put(edited);
            }
            "icon-set-sync" => {
                let held = next.find(arg(0))?;
                if held.is_remote() {
                    self.icon_set_jobs.enqueue(Job::Sync(held.clone()));
                }
                return Ok(());
            }
            "icon-set-delete" => {
                let name = next.find(arg(0))?.name.clone();
                next.sets.retain(|s| s.id != arg(0));
            }
            "icon-set-move" => {
                let (from, to): (usize, usize) = (arg(0).parse()?, arg(1).parse()?);
                if from >= next.sets.len() || to >= next.sets.len() || from == to {
                    return Ok(());
                }
                let item = next.sets.remove(from);
                next.sets.insert(to, item);
            }
            "icon-record-delete" => {
                next.records.retain(|r| r.url != arg(0));
            }
            _ => bail!("未知图标集操作"),
        }
        self.put_icon_sets(next)
    }
    // ResourcesAction._due: read each resource only when the previous job has
    // settled. Manual jobs take priority and retain their own progress reporting.
    fn schedule_resource_refresh(&mut self) -> Result<bool> {
        use crate::resource_downloads::Refresh;
        if self.core_starting || self.resource_downloads.active() || self.icon_set_jobs.active()
            || self.rule_set_compiles.active() || self.resource_batch.is_some()
        {
            return Ok(false);
        }
        if !self.auto_resources.active() {
            if self.last_resource_scan.elapsed() < crate::subscriptions::CHECK_INTERVAL {
                return Ok(false);
            }
            self.last_resource_scan = Instant::now();
            self.auto_resources.scan(&self.icon_sets, &self.settings.config_resources);
        }
        if !self.auto_resources.active() {
            return Ok(false);
        }
        let config = match crate::tools::overrides(&self.store).and_then(|text| crate::tools::parse_overrides(&text)) {
            Ok(config) => config,
            Err(error) => {
                // Do not re-read a malformed file on every worker tick.
                self.auto_resources = Default::default();
                return Err(error);
            }
        };
        match self.auto_resources.next(
            &self.icon_sets, &self.settings.config_resources, &self.store.dir,
            self.connected, &config, crate::subscriptions::unix_now(),
        ) {
            Some(Refresh::Icons(set)) => self.icon_set_jobs.enqueue(crate::icon_sets::Job::Sync(set)),
            Some(Refresh::Script(script)) => self.resource_downloads.enqueue(script)?,
            Some(Refresh::Rules(id)) => self.rule_set_compiles.enqueue(&id, true),
            None => return Ok(false),
        }
        Ok(true)
    }

    fn tick_resource_downloads(&mut self) -> Result<bool> {
        let before = self.resource_downloads.ids();
        let scheduled = self.schedule_resource_refresh()?;
        if !self.resource_downloads.active() {
            return Ok(scheduled);
        }
        let proxy = self.local_proxy();
        if let Some(done) = self.resource_downloads.tick(proxy) {
            let text = match done.result {
                Ok(text) => text,
                Err(error) => {
                    return self.resource_failed(&format!("script:{}", done.original.id), &done.original.name, error)
                }
            };
            let mut next = self.settings.clone();
            if done.importing {
                // Resolve duplicate names at commit time: edits may have occurred
                // while the file or URL was being read. Never select an import.
                let mut script = done.original;
                script.name = crate::custom_import::unique_label(&script.name, "脚本", |name| {
                    next.config_resources.scripts.iter().any(|s| s.name == name)
                });
                script.content = std::sync::Arc::new(text);
                script.last_update = crate::subscriptions::unix_now();
                next.config_resources.scripts.push(script);
                self.commit_configuration(next, self.store.profiles()?)?;
                return Ok(true);
            }
            if let Some(script) = next.config_resources.scripts.iter_mut().find(|s| {
                s.id == done.original.id
                    && s.url == done.original.url
                    && s.content == done.original.content
            }) {
                script.content = std::sync::Arc::new(text);
                script.last_update = crate::subscriptions::unix_now();
                self.commit_configuration(next, self.store.profiles()?)?;
            }
            return Ok(true);
        }
        Ok(scheduled || before != self.resource_downloads.ids())
    }
    /// What the proxy takes from the enabled modules and the MITM options:
    /// skipServerCertVerify covers every host, and TLS passes through unless
    /// the CA is trusted here or decryptUntrusted is on (Mitm.decryptTls).
    fn mitm_module_settings(&self) -> Result<crate::mitm::proxy::ModuleSettings> {
        let (_, mut settings) = crate::mitm::runtime::network(&self.store.dir, self.settings.mitm.enable)?;
        if self.settings.mitm.skip_server_cert_verify {
            settings.skip_verify = vec!["*".into()];
        }
        settings.pass_tls = !self.settings.mitm.decrypt_untrusted && !self.mitm_trusted;
        Ok(settings)
    }
    /// Saves the MITM settings and applies them: the proxy restarts when it
    /// is turned on or off or its hosts or limits change, and otherwise
    /// takes the capture switch and options in place.
    /// tailnet.dart: the core's status once a second while the tailnet is
    /// on and this app's Concord core runs; a sign-in opens the link it gives.
    fn tick_tailnet(&mut self) -> bool {
        let core = self
            .native
            .as_ref()
            .filter(|core| self.settings.tailscale.enable && self.child.is_some() && core.is_concord());
        let Some(core) = core else {
            let changed = self.tailnet.is_some() || self.tailnet_sign_in.is_some() || self.tailnet_exit.is_some();
            self.tailnet = None;
            self.tailnet_sign_in = None;
            self.tailnet_exit = None;
            self.tailnet_ping_rx = None;
            return changed;
        };
        let mut answered = false;
        if let Some(rx) = &self.tailnet_ping_rx {
            if let Ok((address, label)) = rx.try_recv() {
                self.tailnet_ping_rx = None;
                if self.tailnet_ping.as_ref().is_some_and(|(a, _)| *a == address) {
                    self.tailnet_ping = Some((address, Some(label)));
                }
                answered = true;
            }
        }
        if let Some((_, address, rx)) = &self.tailnet_exit {
            if let Ok(result) = rx.try_recv() {
                let address = address.clone();
                self.tailnet_exit = None;
                answered = true;
                self.tailnet_polled = None;
                match result {
                    // selectTailnetExit: the pick is saved once the core took it.
                    Ok(()) => {
                        let mut settings = self.settings.clone();
                        settings.tailscale.exit_node = address;
                        self.settings_revision += 1;
                        match self.store.save_settings(&settings) {
                            Ok(()) => self.settings = settings,
                            Err(error) => self.notices.error(format!("{error:#}")),
                        }
                    }
                    Err(error) => self.notices.error(error),
                }
            }
        }
        if answered && self.tailnet_polled.is_some() {
            return true;
        }
        if self.tailnet_polled.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return false;
        }
        self.tailnet_polled = Some(Instant::now());
        let next = Some(
            core.call_checked("mesh.status", json!({}))
                .map(|status| crate::tailscale::Status::from_json(&status))
                .map_err(|error| error.message),
        );
        let mut changed = next != self.tailnet;
        self.tailnet = next;
        if let Some((since, before)) = self.tailnet_sign_in.clone() {
            let status = self.tailnet.as_ref().and_then(|s| s.as_ref().ok());
            match status {
                Some(s) if s.state == "needsLogin" && since.elapsed() < Duration::from_secs(30) => {
                    if !s.login_url.is_empty() && s.login_url != before {
                        self.tailnet_sign_in = None;
                        changed = true;
                        let url = s.login_url.clone();
                        // TailnetSignIn.signIn: a link that is not a web page is
                        // only shown, as upstream asks before opening one.
                        if url.starts_with("http://") || url.starts_with("https://") {
                            if let Err(error) = crate::app_update::open(&url) {
                                self.notices.error(format!("{error:#}"));
                            }
                        } else {
                            self.notices.info(format!("外部链接：{url}"));
                        }
                    }
                }
                _ => {
                    self.tailnet_sign_in = None;
                    changed = true;
                }
            }
        }
        changed
    }
    /// database/usage.dart: `usage.sqlite` in the data directory.
    fn usage_db(&mut self) -> Option<std::sync::Arc<std::sync::Mutex<crate::usage::Db>>> {
        if self.usage_db.is_none() {
            match crate::usage::Db::open(&self.store.dir.join("usage.sqlite")) {
                Ok(db) => self.usage_db = Some(std::sync::Arc::new(std::sync::Mutex::new(db))),
                Err(error) => self.push_log(format!("[客户端] {error:#}")),
            }
        }
        self.usage_db.clone()
    }

    /// The core of ours that records usage: only Concord does.
    fn usage_core(&self) -> Option<crate::event_core::Client> {
        self.native.as_ref().filter(|core| self.child.is_some() && self.connected && core.is_concord()).cloned()
    }

    /// UsageAction._collect: take a batch, store it, then acknowledge it;
    /// two for the last of a run (the first may only answer one left over),
    /// and [stop] tells the core to stop recording after.
    fn usage_take(&mut self, takes: usize, stop: bool) -> Option<mpsc::Receiver<std::result::Result<bool, String>>> {
        let core = self.usage_core()?;
        let db = self.usage_db()?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> std::result::Result<bool, String> {
                let mut stored = false;
                for _ in 0..takes {
                    let reply = core.call_checked("usage.take", json!({})).map_err(|e| e.message)?;
                    let (id, samples) = crate::usage::batch_of(&reply);
                    if id != 0 {
                        db.lock()
                            .map_err(|_| "流量统计数据库不可用".to_string())?
                            .ingest_all(&[(id, samples)])
                            .map_err(|e| format!("{e:#}"))?;
                        core.call_checked("usage.ack", json!({"id": id})).map_err(|e| e.message)?;
                        stored = true;
                    }
                }
                if stop {
                    core.call_checked("usage.stop", json!({})).map_err(|e| e.message)?;
                }
                Ok(stored)
            })();
            let _ = tx.send(result);
        });
        Some(rx)
    }

    /// UsageAction.collectLast: before the core goes, its last batches, for
    /// a second at most.
    fn usage_collect_last(&mut self) {
        if !self.settings.traffic_statistics {
            return;
        }
        if let Some(rx) = self.usage_take(2, false) {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    }

    /// UsageAction.end: turned off with the core there, its last batches,
    /// then usage.stop; with none, the stop waits for the next core.
    fn usage_end(&mut self) {
        match self.usage_take(2, true) {
            Some(rx) => self.usage_rx = Some(rx),
            None => self.usage_stop_owed = true,
        }
    }

    /// core_manager.dart _syncUsage: a take every minute while a core of ours
    /// records; the page is read again as batches land.
    fn tick_usage(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.usage_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.usage_rx = None;
                    match result {
                        Ok(stored) => {
                            self.usage_dirty |= stored;
                            self.usage_recent_dirty |= stored;
                        }
                        Err(error) => self.push_log(format!("[客户端] 流量统计收集失败：{error}")),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.usage_rx = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let present = self.usage_core().is_some();
        if present && !self.usage_present && !self.settings.traffic_statistics {
            self.usage_stop_owed = true;
        }
        self.usage_present = present;
        if present && self.usage_rx.is_none() {
            if self.usage_stop_owed && !self.settings.traffic_statistics {
                self.usage_stop_owed = false;
                // UsageAction.stop: only the stop.
                self.usage_rx = self.usage_take(0, true);
            } else if self.settings.traffic_statistics
                && self.usage_taken.is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
            {
                self.usage_taken = Some(Instant::now());
                self.usage_rx = self.usage_take(1, false);
            }
        }
        if !present {
            self.usage_taken = None;
        }
        if matches!(self.page, 31 | 32) {
            let today = chrono::Local::now().date_naive();
            if self.usage_ui.today != Some(today) {
                self.usage_ui.today = Some(today);
                self.usage_ui.selected = None;
                self.usage_dirty = true;
            }
            let recording = self.settings.traffic_statistics;
            if self.usage_view.as_ref().is_none_or(|v| v.recording != recording) {
                self.usage_dirty = true;
            }
            if self.usage_dirty {
                self.usage_dirty = false;
                if let Some(db) = self.usage_db() {
                    let period = crate::usage::Period::parse(&self.settings.usage_period);
                    let view = match db.lock() {
                        Ok(db) => crate::usage_ui::read(&db, &self.usage_ui, period, recording, today),
                        Err(_) => crate::usage_ui::View { error: "流量统计数据库不可用".into(), ..Default::default() },
                    };
                    if self.usage_view.as_ref() != Some(&view) {
                        self.usage_view = Some(view);
                        changed = true;
                    }
                }
            }
        } else if self.usage_view.is_some() {
            self.usage_view = None;
            self.usage_ui.detail = None;
            self.usage_ui.all = None;
            self.usage_dirty = true;
            changed = true;
        }
        // usage_today.dart: read while the dashboard shows the card.
        let view = &self.settings.dashboard_view;
        let shown = [view.cards.names(), view.slots.names()].iter().any(|n| n.iter().any(|c| c == "usageToday"));
        if self.page == 0 && shown && self.settings.traffic_statistics {
            let today = chrono::Local::now().date_naive();
            if self.usage_recent_dirty || self.usage_recent.as_ref().is_none_or(|r| r.today != today) {
                self.usage_recent_dirty = false;
                let recent = match self.usage_db().map(|db| db.lock().map_err(|_| ()).and_then(|db| crate::usage::recent(&db, today).map_err(|_| ()))) {
                    Some(Ok(days)) => crate::usage_ui::Recent { today, days, error: false },
                    _ => crate::usage_ui::Recent { today, days: Vec::new(), error: true },
                };
                if self.usage_recent.as_ref() != Some(&recent) {
                    self.usage_recent = Some(recent);
                    changed = true;
                }
            }
        }
        changed
    }

    /// usage.dart: what the page picks.
    fn usage_action(&mut self, key: &str, value: &str) -> Result<()> {
        let dimension = |id: &str| crate::usage::Dimension::parse(id).context("未知的统计维度");
        match key {
            // _UsageViewState.didStartPolling: showing the page takes at once.
            "open" => {
                self.usage_taken = None;
                self.usage_ui.offset = 0;
                self.usage_ui.selected = None;
                self.usage_ui.detail = None;
                self.usage_ui.all = None;
            }
            "period" => {
                let period = crate::usage::Period::parse(value);
                self.usage_ui.offset = 0;
                self.usage_ui.selected = None;
                if self.settings.usage_period != period.id() {
                    let mut next = self.settings.clone();
                    next.usage_period = period.id().into();
                    self.store.save_settings(&next)?;
                    self.settings = next;
                    self.settings_revision += 1;
                }
            }
            "older" => {
                self.usage_ui.offset += 1;
                self.usage_ui.selected = None;
            }
            "newer" => {
                self.usage_ui.offset = (self.usage_ui.offset - 1).max(0);
                self.usage_ui.selected = None;
            }
            "select" => self.usage_ui.selected = value.parse().ok().filter(|i| self.usage_ui.selected != Some(*i)),
            "detail" => {
                let (id, name) = value.split_once('|').context("无效的统计项")?;
                self.usage_ui.detail = Some((dimension(id)?, name.to_string()));
            }
            "detail-close" => self.usage_ui.detail = None,
            "all" => self.usage_ui.all = Some((dimension(value)?, String::new())),
            "all-query" => {
                if let Some((_, query)) = self.usage_ui.all.as_mut() {
                    *query = value.to_string();
                }
            }
            "all-close" => self.usage_ui.all = None,
            _ => bail!("未知的流量统计操作"),
        }
        self.usage_dirty = true;
        Ok(())
    }

    fn tailnet_view(&self) -> Tailnet {
        let started = self.child.is_some() && self.native.is_some();
        let status = self.tailnet.as_ref();
        Tailnet {
            phase: crate::tailscale::phase(self.settings.tailscale.enable, started, self.on_demand.suspended, status),
            status: status.and_then(|s| s.as_ref().ok()).cloned(),
            error: status.and_then(|s| s.as_ref().err()).cloned().unwrap_or_default(),
            concord: self.native.as_ref().map_or_else(|| crate::concord_host::executable().is_some(), |c| c.is_concord()),
            signing_in: self.tailnet_sign_in.is_some(),
            targets: self.tailnet_targets.clone(),
            profile: self.tailnet_profile.clone(),
            peer: self.tailnet_peer.clone(),
            ping: self.tailnet_ping.clone(),
            exit_pending: self.tailnet_exit.as_ref().map(|(name, _, _)| name.clone()),
        }
    }
    /// tailscale.dart: each row applies as it changes; the running core
    /// takes the new config at once.
    fn tailscale_action(&mut self, key: &str, value: &str) -> Result<()> {
        let flag = || match value {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(anyhow!("无效的开关")),
        };
        let mut next = self.settings.tailscale.clone();
        match key {
            "enable" => next.enable = flag()?,
            "ephemeral" => next.ephemeral = flag()?,
            "accept-routes" => next.accept_routes = flag()?,
            "exit-node-lan" => next.exit_node_allow_lan_access = flag()?,
            "exit-node-clear" => next.exit_node.clear(),
            "hostname" => {
                let text = value.trim();
                if !text.is_empty() && !crate::tailscale::valid_host(text) {
                    bail!("请输入域名或 IP 地址");
                }
                next.hostname = text.into();
            }
            "control-url" => {
                let text = value.trim();
                if !text.is_empty() && !crate::tailscale::valid_control_url(text) {
                    bail!("控制服务器必须为URL");
                }
                next.control_url = text.into();
            }
            "auth-key" => next.auth_key = value.trim().into(),
            // _InboundPortsRow: the node stays up, so nothing asks first.
            "inbound-tcp" | "inbound-udp" => {
                let udp = key == "inbound-udp";
                if let Some(issue) = crate::tailscale::inbound_issue(udp, value) {
                    bail!(issue);
                }
                let ports = crate::tailscale::parse_ports(value).unwrap_or_default();
                if udp {
                    next.inbound.udp = ports;
                } else {
                    next.inbound.tcp = ports;
                }
            }
            // _TailnetProxy: the pick belongs to the current profile.
            "proxy" => {
                let id = self.settings.active_profile.clone();
                if id.is_empty() {
                    bail!("选择一个配置后可设置");
                }
                let name = (!value.is_empty()).then(|| value.to_owned());
                if name.as_ref().is_some_and(|n| !self.tailnet_targets.iter().any(|(_, t, _)| t == n)) {
                    bail!("当前配置没有这个代理");
                }
                self.store.update_proxy_state(&id, |p| p.tailscale_dialer_proxy = name.clone())?;
                if let Some(profile) = &mut self.tailnet_profile {
                    profile.1 = name;
                }
                if self.settings.tailscale.enable {
                    self.apply_tailnet()?;
                }
                return Ok(());
            }
            "targets" => {
                let id = &self.settings.active_profile;
                self.tailnet_profile = self
                    .store
                    .profiles()?
                    .into_iter()
                    .find(|p| p.id == *id)
                    .map(|p| (p.name, p.tailscale_dialer_proxy));
                self.tailnet_targets = self.tailnet_targets_of_profile().unwrap_or_default();
                return Ok(());
            }
            "sign-in" => {
                let core = self.native.as_ref().filter(|c| c.is_concord()).context("Tailscale 需要 Concord 内核")?;
                let before = match &self.tailnet {
                    Some(Ok(s)) if s.state == "needsLogin" => s.login_url.clone(),
                    _ => return Ok(()),
                };
                if self.tailnet_sign_in.is_some() {
                    return Ok(());
                }
                core.call("mesh.login", json!({}))?;
                self.tailnet_sign_in = Some((Instant::now(), before));
                self.tailnet_polled = None;
                return Ok(());
            }
            "sign-out" => {
                let core = self.native.as_ref().filter(|c| c.is_concord()).context("Tailscale 需要 Concord 内核")?;
                core.call("mesh.logout", json!({}))?;
                self.tailnet_polled = None;
                return Ok(());
            }
            // _ConnectionPrompt's 重试: read the status again, nothing more.
            "retry" => {
                self.tailnet_polled = None;
                return Ok(());
            }
            // _PeerItem.onTap / the sheet closing.
            "peer" => {
                self.tailnet_peer = (!value.is_empty()).then(|| value.to_owned());
                self.tailnet_ping = None;
                self.tailnet_ping_rx = None;
                return Ok(());
            }
            // _PingItemState._ping: five seconds at most, off the worker.
            "ping" => {
                if self.tailnet_ping_rx.is_some() {
                    return Ok(());
                }
                let core = self.native.clone().filter(|c| c.is_concord()).context("Tailscale 需要 Concord 内核")?;
                let (tx, rx) = mpsc::sync_channel(1);
                let address = value.to_owned();
                self.tailnet_ping = Some((address.clone(), None));
                self.tailnet_ping_rx = Some(rx);
                std::thread::spawn(move || {
                    let label = core
                        .call_checked("mesh.ping", json!({"addr": address, "timeoutMs": 5000}))
                        .map(|r| crate::tailscale::ping_label(&r))
                        .unwrap_or_else(|e| e.message);
                    let _ = tx.send((address, label));
                });
                return Ok(());
            }
            // TailnetExit.select / selectTailnetExit: only a device still
            // offering itself, while the tailnet runs.
            "exit" => {
                if self.tailnet_exit.is_some() {
                    return Ok(());
                }
                let core = self.native.clone().filter(|c| c.is_concord()).context("Tailscale 需要 Concord 内核")?;
                let Some(Ok(status)) = &self.tailnet else { bail!("请核实当前出口节点后重试。") };
                if status.state != "running" {
                    bail!("请核实当前出口节点后重试。");
                }
                let (name, address) = if value.is_empty() {
                    (String::new(), String::new())
                } else {
                    let address = status.exit_address(value).context("请核实当前出口节点后重试。")?;
                    let name = status.peer_list.iter().find(|p| p.id == value).map(|p| status.name_of(p).to_owned()).unwrap_or_default();
                    (name, address)
                };
                let (tx, rx) = mpsc::sync_channel(1);
                let sent = address.clone();
                self.tailnet_exit = Some((name, address, rx));
                std::thread::spawn(move || {
                    let _ = tx.send(core.call_checked("mesh.setExitNode", json!({"exitNode": sent})).map(|_| ()).map_err(|e| e.message));
                });
                return Ok(());
            }
            _ => bail!("未知的 Tailscale 设置"),
        }
        if next == self.settings.tailscale {
            return Ok(());
        }
        self.settings_revision += 1;
        let mut settings = self.settings.clone();
        settings.tailscale = next;
        self.store.save_settings(&settings)?;
        self.settings = settings;
        self.tailnet_polled = None;
        self.apply_tailnet()
    }
    /// tailnetTargetsProvider: the current profile as it would run.
    fn tailnet_targets_of_profile(&self) -> Result<Vec<(String, String, String)>> {
        let raw = crate::profile_ops::raw(&self.store, &self.settings.active_profile)?;
        let content = self.store.runtime_content(&self.settings, &raw)?;
        let config: serde_yaml::Value = serde_yaml::from_slice(&content)?;
        let (groups, nodes) = crate::tailscale::proxies(&config);
        Ok(groups
            .into_iter()
            .map(|(n, t)| ("group".to_owned(), n, t))
            .chain(nodes.into_iter().map(|(n, t)| ("node".to_owned(), n, t)))
            .collect())
    }
    /// The running core takes the profile again with the new `mesh`.
    fn apply_tailnet(&mut self) -> Result<()> {
        if let Some(core) = &self.native {
            core.set_tailscale_inbound(self.settings.tailscale.open_inbound());
        }
        if self.child.is_none() || self.api.is_none() || self.settings.active_profile.is_empty() {
            return Ok(());
        }
        let raw = crate::profile_ops::raw(&self.store, &self.settings.active_profile)?;
        let candidate = self.store.runtime_content(&self.settings, &raw)?;
        self.reload_profile(&String::from_utf8_lossy(&candidate), &self.settings.active_profile)
            .and_then(|_| self.store.write("runtime.yaml", &candidate))
            .context("Tailscale 设置已保存，但应用到内核失败")
    }
    fn apply_mitm(&mut self, mut next: crate::mitm::Mitm) -> Result<()> {
        self.refresh_mitm_trust();
        next.trusted_fingerprint = self.settings.mitm.trusted_fingerprint.clone();
        self.settings_revision += 1;
        let restart = self.settings.mitm.enable != next.enable
            || self.settings.mitm.hostname != next.hostname
            || self.settings.mitm.capture_entries != next.capture_entries;
        let capture = next.capture;
        let mut settings = self.settings.clone();
        settings.mitm = next;
        self.store.save_settings(&settings)?;
        let previous = std::mem::replace(&mut self.settings, settings);
        // The core has the CA before the section that names it, and gives it
        // up only after the one that turns decryption off.
        let on = self.settings.mitm.enable;
        let applied = (if on { self.share_mitm_ca() } else { Ok(()) })
            .and_then(|_| self.apply_module_rules())
            .and_then(|_| match self.native.as_ref().filter(|_| self.core_decrypts()) {
                Some(core) if previous.mitm.capture != capture => core.set_mitm_capture(capture),
                _ => Ok(()),
            });
        if let Err(error) = applied {
            self.settings = previous;
            self.store.save_settings(&self.settings)?;
            return Err(error);
        }
        if !on {
            self.share_mitm_ca()?;
        }
        if self.core_decrypts() {
            self.mitm_modules.request_scan();
            self.refresh_mitm();
            self.refresh_mitm_rows();
            return if self.proxy_enabled { self.repoint_proxy() } else { Ok(()) };
        }
        if !restart {
            if let Some(proxy) = &self.mitm {
                proxy.set_capture(capture);
                proxy.set_module(self.mitm_module_settings()?)?;
                self.refresh_mitm_rows();
                return Ok(());
            }
        }
        self.mitm_modules.request_scan();
        self.stop_mitm();
        self.refresh_mitm();
        if self.proxy_enabled {
            self.repoint_proxy()?;
        }
        Ok(())
    }
    fn module_hosts(&self) -> Result<Vec<String>> {
        if self.store.dir.join("mitm/modules.json").is_file() {
            Ok(crate::mitm::modules::Repository::new(&self.store.dir)?
                .compiled(&self.settings.mitm.hostname)?
                .0
                .hostname)
        } else {
            Ok(self.settings.mitm.hostname.clone())
        }
    }
    /// request.dart checkForUpdate on a short-lived thread. An automatic check
    /// is silent unless it finds a release; a failed one is only logged.
    fn check_update(&mut self, user: bool) {
        if !user && !self.settings.auto_check_update {
            return;
        }
        {
            let Ok(mut state) = self.update.lock() else { return };
            if state.checking {
                return;
            }
            state.checking = true;
        }
        let shared = self.update.clone();
        let channel = self.settings.update_channel.clone();
        let spawned = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            let result = crate::app_update::check(crate::app_update::SITE, &channel, &crate::app_update::installed());
            let Ok(mut state) = shared.lock() else { return };
            state.checking = false;
            state.moves += 1;
            let (kind, tag, text) = match result {
                Ok(Some(release)) => ("new", release.tag.clone(), crate::app_update::release_text(&release)),
                Ok(None) if user => ("current", String::new(), "当前应用已经是最新版了".into()),
                Err(error) if user => ("error", String::new(), format!("检查更新失败：{error:#}")),
                Err(error) => {
                    eprintln!("checkForUpdate failed: {error:#}");
                    return;
                }
                Ok(None) => return,
            };
            state.revision += 1;
            state.kind = kind.into();
            state.user = user;
            state.tag = tag;
            state.text = text;
        });
        if spawned.is_err() {
            if let Ok(mut state) = self.update.lock() {
                state.checking = false;
            }
        }
    }

    fn update_active(&self) -> bool {
        self.update.lock().is_ok_and(|s| s.checking || s.installing || s.moves != self.update_moves || s.download.as_ref().is_some_and(|d| d.ready.is_none()))
    }
    /// What the update's threads did since the last turn.
    fn tick_update(&mut self) -> bool {
        let (moves, told) = match self.update.lock() {
            Ok(mut state) => (state.moves, std::mem::take(&mut state.told)),
            Err(_) => return false,
        };
        for news in told {
            match news {
                UpdateNews::Ready => self.notices.offer(crate::banners::Level::Success, "更新已下载，点击安装", "update-install"),
                UpdateNews::Missing(tag) => {
                    if let Err(error) = crate::app_update::open(&crate::app_update::release_page(crate::app_update::SITE, &tag)) {
                        eprintln!("Opening the release page failed: {error:#}");
                    }
                    self.notices.info("未找到更新文件，请在发布页手动下载。");
                }
                UpdateNews::Test(tag) => self.download_update(tag),
            }
        }
        std::mem::replace(&mut self.update_moves, moves) != moves
    }
    /// app_update.dart clearUpdateDownloads: the installer that reopened this
    /// program may still hold its file.
    fn update_dir(&self) -> std::path::PathBuf {
        self.store.dir.join("update")
    }
    fn clear_updates(&self) {
        match std::fs::remove_dir_all(self.update_dir()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => eprintln!("Clearing update downloads failed: {error}"),
            _ => {}
        }
    }
    /// common.dart _downloadUpdate.
    fn download_update(&mut self, tag: String) {
        {
            let Ok(mut state) = self.update.lock() else { return };
            if state.download.is_some() {
                return;
            }
            state.download = Some(UpdateDownload { tag: tag.clone(), received: 0, total: 0, ready: None });
        }
        self.clear_updates();
        self.notices.info("已开始下载更新，可在首页查看进度");
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        self.update_cancel = cancel.clone();
        // A cancelled download may still be letting go of its file.
        self.update_attempt += 1;
        let directory = self.update_dir().join(self.update_attempt.to_string());
        let shared = self.update.clone();
        let spawned = std::thread::Builder::new().name("update-download".into()).spawn(move || {
            let mut shown = 0;
            let result = crate::app_update::download(crate::app_update::SITE, &tag, &directory, &cancel, |received, total| {
                // Every chunk would otherwise redraw the status.
                let step = if total > 0 { total / 100 } else { 1 << 20 };
                if received - shown < step && received != total {
                    return;
                }
                shown = received;
                let Ok(mut state) = shared.lock() else { return };
                if !cancel.load(Ordering::Relaxed) {
                    state.moves += 1;
                    if let Some(download) = &mut state.download {
                        (download.received, download.total) = (received, total);
                    }
                }
            });
            let Ok(mut state) = shared.lock() else { return };
            state.moves += 1;
            // Cancelled meanwhile: what `state` holds is no longer this one's.
            let cancelled = cancel.load(Ordering::Relaxed);
            if let (Ok(ready), false) = (&result, cancelled) {
                if let Some(download) = &mut state.download {
                    download.ready = Some(ready.clone());
                    state.told.push(UpdateNews::Ready);
                    return;
                }
            }
            let _ = std::fs::remove_dir_all(&directory);
            if cancelled {
                return;
            }
            state.download = None;
            match result {
                Err(crate::app_update::Stopped::Missing) => state.told.push(UpdateNews::Missing(tag)),
                Err(crate::app_update::Stopped::Failed(error)) => {
                    eprintln!("Update download failed: {error:#}");
                    state.failed(tag, error.to_string());
                }
                _ => {}
            }
        });
        if let (Err(error), Ok(mut state)) = (spawned, self.update.lock()) {
            state.download = None;
            state.moves += 1;
            eprintln!("Update download failed: {error}");
        }
    }
    fn cancel_update(&mut self) {
        let Ok(mut state) = self.update.lock() else { return };
        if state.download.as_ref().is_some_and(|d| d.ready.is_none()) {
            self.update_cancel.store(true, Ordering::Relaxed);
            state.download = None;
        }
    }
    fn discard_update(&mut self) {
        {
            let Ok(mut state) = self.update.lock() else { return };
            if state.installing || state.download.as_ref().is_none_or(|d| d.ready.is_none()) {
                return;
            }
            state.download = None;
        }
        self.clear_updates();
    }
    /// common.dart installUpdate. The UAC prompt holds its thread until it is
    /// answered; a declined one leaves the update ready.
    fn install_update(&mut self) {
        let Ok(mut state) = self.update.lock() else { return };
        let Some(download) = state.download.clone().filter(|_| !state.installing) else { return };
        let Some(ready) = download.ready else { return };
        state.installing = true;
        drop(state);
        let shared = self.update.clone();
        let spawned = std::thread::Builder::new().name("update-install".into()).spawn(move || {
            let started = crate::app_update::install(&ready);
            let Ok(mut state) = shared.lock() else { return };
            state.installing = false;
            state.moves += 1;
            match started {
                Ok(started) => state.quit = started,
                Err(error) => {
                    eprintln!("Update install failed: {error:#}");
                    state.failed(download.tag, "无法安装更新，可以前往发布页手动下载。".into());
                }
            }
        });
        if let (Err(_), Ok(mut state)) = (spawned, self.update.lock()) {
            state.installing = false;
        }
    }
    /// common.dart testUpdateDownload: the newest release, newer or not.
    fn test_update_download(&mut self) {
        let Ok(mut state) = self.update.lock() else { return };
        if !crate::app_update::replaceable() || state.checking || state.download.is_some() {
            return;
        }
        state.checking = true;
        drop(state);
        let shared = self.update.clone();
        let channel = self.settings.update_channel.clone();
        let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            let result = crate::app_update::newest(crate::app_update::SITE, &channel);
            let Ok(mut state) = shared.lock() else { return };
            state.checking = false;
            state.moves += 1;
            match result {
                Ok(release) => state.told.push(UpdateNews::Test(release.tag)),
                Err(error) => {
                    state.revision += 1;
                    state.kind = "error".into();
                    state.user = true;
                    state.text = format!("检查更新失败：{error:#}");
                }
            }
        });
    }

    /// DAVConnectionController: checks the bound account on a short-lived
    /// thread; a newer request supersedes the older result.
    fn ping_dav(&mut self) {
        self.dav_request += 1;
        let request = self.dav_request;
        if let Ok(mut state) = self.dav_ping.lock() {
            *state = (request, None);
        }
        let Some(account) = self.settings.dav.clone() else {
            if let Ok(mut state) = self.dav_ping.lock() {
                *state = (request, Some(false));
            }
            return;
        };
        let shared = self.dav_ping.clone();
        let _ = std::thread::Builder::new().name("dav-ping".into()).spawn(move || {
            let ok = account.client().map(|mut c| c.ping()).unwrap_or(false);
            if let Ok(mut state) = shared.lock() {
                if state.0 == request {
                    state.1 = Some(ok);
                }
            }
        });
    }

    fn apply_module_changes(&mut self) -> Result<()> {
        self.apply_module_rules()?;
        let settings = self.mitm_module_settings()?;
        if let Some(proxy) = &self.mitm {
            proxy.set_decrypt(self.module_hosts()?)?;
            proxy.set_module(settings)?;
        }
        // proxies.dart: the modules' skip-proxy edits the system proxy's
        // bypass list.
        if self.proxy_enabled {
            if let Some(port) = self.proxy_port() {
                self.start_system_proxy(port)?;
            }
        }
        Ok(())
    }
    fn apply_module_rules(&mut self) -> Result<()> {
        // An attached external controller never receives local module changes.
        if self.child.is_none() || self.api.is_none() || self.settings.active_profile.is_empty() {
            return Ok(());
        }
        let rules = self.mitm_live_key()?;
        if self.module_rules_live.as_ref() == Some(&rules) {
            return Ok(());
        }
        let raw = crate::profile_ops::raw(&self.store, &self.settings.active_profile)?;
        let candidate = self.store.runtime_content(&self.settings, &raw)?;
        crate::profile_ops::validate_runtime(&self.store, &candidate)
            .context("模块已保存，但规则校验失败；旧内核配置保留")?;
        let previous = std::fs::read(self.store.dir.join("runtime.yaml"))?;
        let result = self
            .reload_profile(
                &String::from_utf8_lossy(&candidate),
                &self.settings.active_profile,
            )
            .and_then(|_| self.store.write("runtime.yaml", &candidate));
        if let Err(error) = result {
            self.reload_profile(
                &String::from_utf8_lossy(&previous),
                &self.settings.active_profile,
            )
            .context("模块规则应用失败，恢复旧内核配置也失败")?;
            return Err(error.context("模块已保存，但规则应用失败；旧内核配置已恢复"));
        }
        self.module_rules_live = Some(rules);
        self.module_status_due = true;
        Ok(())
    }
    fn tick_mitm_modules(&mut self) -> Result<bool> {
        self.sync_module_reader();
        if self.module_reader.retry_due() {
            self.mitm_modules.reread()?;
            self.apply_module_changes()?;
        }
        if std::mem::take(&mut self.module_status_due) {
            // mitmModuleStatusProvider: what the core says of the modules of
            // the profile in force.
            let answer = self.native.as_ref().filter(|_| self.core_mitm.is_some()).and_then(|core| core.call("mitm.moduleStatus", json!({})).ok());
            let before = self.mitm_modules.view().revision;
            self.mitm_modules.set_statuses(answer.as_ref().map(crate::mitm::reader::statuses).unwrap_or_default());
            self.emit_due |= before != self.mitm_modules.view().revision;
        }
        let config = if self.settings.mitm.enable && self.mitm_modules.needs_config() {
            crate::tools::parse_overrides(&crate::tools::overrides(&self.store)?)?
        } else {
            serde_yaml::Value::Null
        };
        let proxy = self.settings.managed_port.filter(|_| self.child.is_some()).map(|port| self.own_proxy(port));
        let before = self.mitm_modules.view();
        self.mitm_modules.set_tasks_available(self.settings.mitm.enable && self.mitm_running());
        let result = self.mitm_modules.tick(
            proxy,
            self.settings.mitm.enable,
            &config,
            crate::subscriptions::unix_now(),
        );
        let after = self.mitm_modules.view();
        let changed = match result {
            Ok(updated) => updated || before.revision != after.revision,
            Err(error) => {
                if let Some(id) = before.updating.iter().find(|id| !after.updating.contains(id)) {
                    let key = format!("module:{id}");
                    if self.in_resource_batch(&key) {
                        let name = before.modules.iter().find(|m| m.id == *id).map_or("模块", |m| m.name.as_str());
                        return self.resource_failed(&key, name, error);
                    }
                }
                return Err(error);
            }
        };
        if changed {
            if before.modules != self.mitm_modules.view().modules {
                self.apply_module_changes()?;
                if self.settings.mitm.enable && !self.mitm_running() {
                    self.refresh_mitm();
                }
            }
        }
        Ok(changed)
    }
    fn refresh_referenced_profile(&mut self, id: &str) {
        if self.child.is_none() || self.api.is_none() || id == self.settings.active_profile {
            return;
        }
        let expected = std::path::absolute(self.store.dir.join(format!("profiles/{id}.yaml")))
            .unwrap_or_else(|_| self.store.dir.join(format!("profiles/{id}.yaml")))
            .to_string_lossy()
            .replace('\\', "/");
        let runtime = std::fs::read(self.store.dir.join("runtime.yaml"))
            .ok()
            .and_then(|raw| serde_yaml::from_slice::<serde_yaml::Value>(&raw).ok());
        let names: Vec<String> = runtime
            .as_ref()
            .and_then(|y| y["proxy-providers"].as_mapping())
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                v["path"]
                    .as_str()
                    .filter(|s| s.replace('\\', "/").eq_ignore_ascii_case(&expected))
                    .and_then(|_| k.as_str().map(str::to_owned))
            })
            .collect();
        for name in names {
            if let Err(error) = self
                .api()
                .and_then(|api| api.request(Method::PUT, &["providers", "proxies", &name], None))
            {
                self.error_message = format!("配置已保存，关联代理集合刷新失败：{error}");
                self.push_log(format!("[客户端] {}", self.error_message));
            }
        }
    }
    /// One pure call (proxy.validate, shareLink.*) on the owned event core
    /// when it runs, otherwise on a helper core of our own in a scratch home,
    /// as upstream's always-running core answers them.
    /// groups.dart _handleSaveProxyGroup: the filters the core's regexp2
    /// rejects; a core that cannot be asked does not block the save.
    fn check_group_filters(&mut self, yaml: &str) -> Result<()> {
        let group: serde_yaml::Value = serde_yaml::from_str(yaml)?;
        let issues = self.group_filter_issues(["filter", "exclude-filter"].map(|k| group[k].as_str().unwrap_or("").to_string()));
        if !issues.is_empty() {
            bail!(issues.join("\n"));
        }
        Ok(())
    }
    fn group_filter_issues(&mut self, filters: [String; 2]) -> Vec<String> {
        if filters.iter().all(String::is_empty) {
            return Vec::new();
        }
        let Ok(reply) = self.helper_call("filter.validate", json!({"filters": filters})) else {
            return Vec::new();
        };
        let issue = |i| crate::proxy_link::issue_at(&reply, i).filter(|m| !m.is_empty());
        [
            issue(0).map(|message| format!("筛选不是有效的正则：{message}")),
            issue(1).map(|message| format!("排除筛选不是有效的正则：{message}")),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
    fn helper_call(&mut self, method: &str, arguments: Value) -> Result<Value> {
        if let Some(native) = &self.native {
            return native.call_checked(method, arguments).map_err(|e| anyhow::anyhow!(e.message));
        }
        if !self.core_helper.as_mut().is_some_and(|(helper, _)| helper.alive()) {
            let core = crate::event_core::bundled().context("缺少原版事件内核")?;
            let home = self.store.dir.join("updates/helper-core");
            std::fs::create_dir_all(&home)?;
            let helper = crate::event_core::Helper::start(&core, &home)
                .map_err(|e| anyhow::anyhow!(e.message))?;
            self.core_helper = Some((helper, Instant::now()));
        }
        let (helper, used) = self.core_helper.as_mut().unwrap();
        *used = Instant::now();
        let result = helper.call(method, arguments);
        if result.as_ref().is_err_and(|e| e.code == crate::event_core::CallError::IPC_ERROR) {
            self.core_helper = None;
        }
        result.map_err(|e| anyhow::anyhow!(e.message))
    }
    /// The links of a list's proxies, "" where one has none.
    fn proxy_links(&mut self, proxies: &[serde_yaml::Mapping]) -> Result<Vec<String>> {
        if proxies.is_empty() {
            return Ok(Vec::new());
        }
        let json = proxies.iter().map(serde_json::to_value).collect::<std::result::Result<Vec<_>, _>>()?;
        let reply = self.helper_call("shareLink.encode", json!({"proxies": json}))?;
        Ok((0..proxies.len()).map(|i| reply[i].as_str().unwrap_or_default().to_string()).collect())
    }
    /// The raw config with its proxies read back from `text`, or None after
    /// asking about the ones it drops.
    /// database.dart customGroupNames: every custom profile's groups.
    fn custom_group_names(&self) -> Result<std::collections::HashSet<String>> {
        let mut groups = std::collections::HashSet::new();
        for p in self.store.profiles()?.iter().filter(|p| p.custom) {
            let y = crate::store::validate_profile(&crate::profile_ops::raw(&self.store, &p.id)?)?;
            groups.extend(y["proxy-groups"].as_sequence().into_iter().flatten().filter_map(|g| g["name"].as_str().map(str::to_owned)));
        }
        Ok(groups)
    }
    fn quick_proxies(&mut self, raw: &[u8], text: &str, confirmed: bool) -> Result<Option<Vec<u8>>> {
        use crate::proxy_link::{issue_at, mappings, proxies_in, ListEdit};
        use std::collections::HashMap;
        let mut config = crate::store::validate_profile(raw)?;
        let previous = proxies_in(&config);
        let links = self.proxy_links(&previous)?;
        let edit = ListEdit::read(text, &previous, &links);
        let pending = edit.pending();
        let mut decoded = HashMap::new();
        if !pending.is_empty() {
            let lines: Vec<&str> = pending.iter().map(|(_, link)| *link).collect();
            let reply = self.helper_call("shareLink.decode", json!({"lines": lines}))?;
            let mut entries = Vec::new();
            for (index, (line, _)) in pending.iter().enumerate() {
                let found = mappings(&reply[index]);
                if found.is_empty() {
                    bail!("第 {line} 行：无法从链接中读取代理");
                }
                for proxy in &found {
                    entries.push((*line, serde_json::to_value(proxy)?));
                }
                decoded.insert(*line, found);
            }
            let json: Vec<&Value> = entries.iter().map(|(_, proxy)| proxy).collect();
            let reply = self.helper_call("proxy.validate", json!({"proxies": json}))?;
            for (index, (line, _)) in entries.iter().enumerate() {
                if let Some(message) = issue_at(&reply, index as u64) {
                    bail!("第 {line} 行：{message}");
                }
            }
        }
        let dropped = edit.dropped();
        let mut linked = HashMap::new();
        if !dropped.is_empty() && !decoded.is_empty() {
            let lines: Vec<&str> = dropped.iter().map(|i| links[*i].as_str()).collect();
            let reply = self.helper_call("shareLink.decode", json!({"lines": lines}))?;
            for (at, index) in dropped.iter().enumerate() {
                if let [only] = mappings(&reply[at]).as_slice() {
                    linked.insert(*index, only.clone());
                }
            }
        }
        let groups = self.custom_group_names()?.into_iter().collect();
        let (next, removed, added) = edit.apply(&decoded, &linked, groups);
        if !removed.is_empty() && !confirmed {
            let (removed, added) = (removed.join(", "), added.join(", "));
            let message = if added.is_empty() {
                format!("以下代理将被删除：{removed}。改了名字的行按新代理处理，自定义配置中对被删除代理的引用会标为缺失。确定应用吗？")
            } else {
                format!("以下代理将被删除：{removed}。以下代理将新增：{added}。改了名字的行按新代理处理，自定义配置中对被删除代理的引用会标为缺失。确定应用吗？")
            };
            self.proxy_core_reply = vec!["list".into(), "replaced".into(), message, String::new()];
            self.proxy_core_revision = self.proxy_core_revision.wrapping_add(1);
            return Ok(None);
        }
        config["proxies"] = serde_yaml::Value::Sequence(next.into_iter().map(serde_yaml::Value::Mapping).collect());
        Ok(Some(serde_yaml::to_string(&config)?.into_bytes()))
    }
    /// custom_proxies.dart _validate / _handleQuickEdit for the node form.
    fn proxy_core_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        let definition: serde_yaml::Mapping =
            serde_yaml::from_str(if action == "share-link-decode" { arg(2) } else { arg(1) })
                .context("节点代码不是 YAML 对象")?;
        let json = serde_json::to_value(&definition)?;
        let (kind, outcome) = match action {
            "proxy-validate" => (
                "validate",
                self.helper_call("proxy.validate", json!({"proxies": [json]}))
                    .map(|reply| crate::proxy_link::issue_at(&reply, 0).unwrap_or_default()),
            ),
            "share-link-encode" => (
                "encode",
                // A proxy the core cannot link opens the dialog empty.
                Ok(self
                    .helper_call("shareLink.encode", json!({"proxies": [json]}))
                    .ok()
                    .and_then(|reply| reply.get(0)?.as_str().map(str::to_owned))
                    .unwrap_or_default()),
            ),
            "share-link-decode" => {
                let own = self
                    .helper_call("shareLink.encode", json!({"proxies": [json]}))
                    .ok()
                    .and_then(|reply| reply.get(0)?.as_str().map(str::to_owned))
                    .filter(|link| !link.is_empty());
                let mut lines = vec![arg(1).trim().to_string()];
                lines.extend(own);
                // Other nodes' and groups' names, less this node's own.
                let mut taken = self.configuration_taken_names.clone();
                if let Some(i) = taken.iter().position(|n| n == arg(3)) {
                    taken.remove(i);
                }
                let taken = taken.into_iter().collect();
                (
                    "decode",
                    self.helper_call("shareLink.decode", json!({"lines": lines})).and_then(|reply| {
                        let next = crate::proxy_link::decoded(&reply, &definition, &taken)?;
                        Ok(serde_yaml::to_string(&serde_yaml::Value::Mapping(next))?)
                    }),
                )
            }
            _ => bail!("未知节点操作"),
        };
        let (value, error) = match outcome {
            Ok(value) => (value, String::new()),
            Err(error) => (String::new(), format!("{error:#}")),
        };
        self.proxy_core_reply = vec![arg(0).into(), kind.into(), value, error];
        self.proxy_core_revision = self.proxy_core_revision.wrapping_add(1);
        Ok(())
    }
    fn configuration_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        // ShareLinkEdit.textOf: the links of the list's proxies, a line each.
        if action == "custom-proxies-links" {
            let raw = self.custom_virtual_raw()?;
            let proxies = crate::proxy_link::proxies_in(&crate::store::validate_profile(&raw)?);
            let (text, error) = match self.proxy_links(&proxies) {
                Ok(links) => (links.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"), String::new()),
                Err(error) => (String::new(), format!("{error:#}")),
            };
            self.proxy_core_reply = vec!["list".into(), "links".into(), text, error];
            self.proxy_core_revision = self.proxy_core_revision.wrapping_add(1);
            return Ok(());
        }
        // groups.dart _scheduleFilterCheck: [ticket, filter, exclude-filter].
        if action == "group-filters-validate" {
            let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
            let issues = self.group_filter_issues([arg(1), arg(2)]).join("；");
            self.proxy_core_reply = vec![arg(0), "filters".into(), issues, String::new()];
            self.proxy_core_revision = self.proxy_core_revision.wrapping_add(1);
            return Ok(());
        }
        if matches!(action, "proxy-validate" | "share-link-encode" | "share-link-decode") {
            return self.proxy_core_command(action, args);
        }
        if action == "script-save"
            && args.first().is_some_and(|id| !id.is_empty())
            && args.len() > 4
        {
            let current = self
                .settings
                .config_resources
                .scripts
                .iter()
                .find(|s| Some(&s.id) == args.first())
                .context("脚本已删除")?;
            if crate::configuration::script_token(current) != args[4] {
                bail!("脚本已被同步或其它操作修改，请保留草稿并重新打开脚本");
            }
        }
        if action == "node-import" {
            let name = args.first().context("缺少节点名称")?;
            let definition = serde_yaml::to_value(self.api()?.proxy_definition(name)?)?;
            let groups = self.custom_group_names()?;
            let mut next = self.settings.clone();
            let (imported, added) = crate::configuration::import_local(
                &mut next.config_resources,
                definition,
                &groups,
            )?;
            if added {
                self.commit_configuration(next, self.store.profiles()?)?;
                self.refresh_custom_view()?;
            }
            self.notices.info(if added {
                format!("已将 {imported} 添加到本地代理")
            } else {
                format!("本地代理中已有 {imported}")
            });
            return Ok(());
        }
        if action == "new-custom" || action.starts_with("custom-") {
            return self.custom_command(action, args);
        }
        if action.starts_with("rule-set-") {
            return self.rule_set_command(action, args);
        }
        if action.starts_with("filter-") {
            return self.filter_command(action, args);
        }
        if action.starts_with("icon-set-") || action == "icon-record-delete" {
            self.icon_set_command(action, args)?;
            // The 图标集 dialogs close; the editor stays open for a record.
            if !matches!(action, "icon-set-move" | "icon-set-sync" | "icon-record-delete") {
                self.configuration_saved = self.configuration_saved.wrapping_add(1);
            }
            return Ok(());
        }
        if matches!(action, "script-import-url" | "script-import-file") {
            let location = args.first().context("读取脚本失败")?;
            self.resource_downloads.import(location, action == "script-import-url")?;
            return Ok(());
        }
        if action == "script-update" || action == "script-update-all" {
            for script in self.settings.config_resources.scripts.iter().filter(|s| {
                if action == "script-update-all" {
                    !s.url.is_empty()
                } else {
                    args.first() == Some(&s.id)
                }
            }) {
                self.resource_downloads.enqueue(script.clone())?;
            }
            return Ok(());
        }
        if action == "open" {
            let id = args.first().cloned().unwrap_or_default();
            self.configuration_targets = if !id.is_empty() {
                crate::configuration::targets(&crate::profile_ops::raw(&self.store, &id)?)
            } else {
                crate::configuration::targets(b"proxies: []")
            };
            // The shared dialog only ever lists the proxies; a profile
            // opens where it was left.
            if id.is_empty() {
                let left = std::mem::replace(&mut self.configuration_custom_section, "proxies".into());
                self.configuration_left_section.get_or_insert(left);
            } else if let Some(left) = self.configuration_left_section.take() {
                self.configuration_custom_section = left;
            }
            self.configuration_profile_id = id;
            self.refresh_custom_view()?;
            self.refresh_exits()?;
            self.configuration_open = self.configuration_open.wrapping_add(1);
            return Ok(());
        }
        self.flush_selections(true)?;
        let mut profiles = self.store.profiles()?;
        let mut next = self.settings.clone();
        crate::configuration::mutate(
            action,
            args,
            &self.configuration_profile_id,
            &mut profiles,
            &mut next.config_resources,
        )?;
        self.commit_configuration(next, profiles)?;
        self.refresh_exits()?;
        self.configuration_saved = self.configuration_saved.wrapping_add(1);
        Ok(())
    }
    /// added_rules.dart ExitsSection: the profile's outbounds after its
    /// script and the last MATCH target.
    fn refresh_exits(&mut self) -> Result<()> {
        let profile = self.store.profiles()?.into_iter().find(|p| p.id == self.configuration_profile_id);
        self.configuration_exits = match profile {
            Some(p) => crate::configuration::ExitContext::read(
                &crate::profile_ops::raw(&self.store, &p.id)?,
                &p.extension,
                &self.settings.config_resources,
            ),
            None => Default::default(),
        };
        self.configuration_exits.mesh = crate::configuration::mesh_outbounds(self.settings.tailscale.enable);
        if self.store.profiles()?.iter().any(|p| p.id == self.configuration_profile_id) {
            self.configuration_exits.module_exits = crate::mitm::runtime::routing(&self.store.dir, self.settings.mitm.enable)?.exits;
        }
        Ok(())
    }
    /// ClashProvidersView rows: label with the behavior chip, remote / local,
    /// and the cache file's update time.
    fn rule_set_rows(&self) -> Vec<crate::ConfigurationRuleSetRow> {
        let home = &self.store.dir;
        let updating = self.rule_set_compiles.ids();
        self.settings
            .config_resources
            .rule_providers
            .iter()
            .map(|p| crate::ConfigurationRuleSetRow {
                id: p.id.as_str().into(),
                label: p.label.as_str().into(),
                behavior: p.behavior.as_str().into(),
                url: p.url.as_str().into(),
                remote: p.is_remote(),
                editable: !p.is_remote() && p.is_text_content(),
                text: p.is_text_content(),
                updated: crate::rule_sets::updated(p, home).map(crate::rule_sets::ago).unwrap_or_default().into(),
                token: crate::rule_sets::token(p).into(),
                updating: updating.contains(&p.id),
            })
            .collect()
    }
    fn set_rule_set_reply(&mut self, reply: Vec<String>) {
        self.rule_set_reply = reply;
        self.rule_set_reply_revision = self.rule_set_reply_revision.wrapping_add(1);
    }
    /// `ruleSet.compile` for a name in the data home: the owned core when it
    /// runs, otherwise a short-lived one (the helper's home is elsewhere).
    fn compile_in_home(&self, name: &str) -> Result<Value> {
        let reply = match &self.native {
            Some(client) => client.call_checked("ruleSet.compile", json!({"name": name, "url": ""})),
            None => {
                let core = crate::event_core::bundled().context("缺少原版事件内核")?;
                crate::event_core::compile_rule_set(&core, &self.store.dir, name, "")
            }
        };
        reply.map_err(|e| anyhow::anyhow!("规则集合无效：{}", e.message))
    }
    /// Commits the shared sets; on success the rule-set view closes its
    /// dialog. A failed commit puts back the files a content save replaced.
    fn commit_rule_sets(
        &mut self,
        next: Settings,
        files: Vec<(String, Vec<u8>)>,
        previous: Option<crate::rule_sets::PreviousFiles>,
    ) -> Result<()> {
        let profiles = self.store.profiles()?;
        match self.commit_configuration_files(next, profiles, files) {
            Ok(()) => {
                self.configuration_saved = self.configuration_saved.wrapping_add(1);
                Ok(())
            }
            Err(error) => {
                if let Some(previous) = previous {
                    previous.restore();
                }
                Err(error)
            }
        }
    }
    /// providers.dart ClashProvidersView with clash_providers.dart
    /// putProvider / delProvider / profilesUsing and ClashProviders.order.
    fn rule_set_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        let home = self.store.dir.clone();
        let providers = self.settings.config_resources.rule_providers.clone();
        let find = |id: &str| providers.iter().find(|p| p.id == id).cloned().context("规则集合已删除");
        // A set a sync or another edit changed since its dialog opened.
        let current = |id: &str, token: &str| -> Result<crate::rule_sets::RuleProvider> {
            let provider = find(id)?;
            if crate::rule_sets::token(&provider) != token {
                bail!("规则集合已被同步或其它操作修改，请重新打开");
            }
            Ok(provider)
        };
        match action {
            // _handleToEditor / _handlePreview: [ticket, id].
            "rule-set-open" => {
                let provider = find(arg(1))?;
                let path = provider.path(&home);
                let text = if provider.is_text_content() {
                    match std::fs::read(&path) {
                        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                        Err(_) if provider.is_remote() => bail!("规则集合尚未下载，请先同步"),
                        Err(error) => return Err(error).context("无法读取规则集合"),
                    }
                } else {
                    // An mrs set is shown as its rules (core.dumpRuleSet).
                    match self.helper_call("ruleSet.dump", json!({"path": path}))? {
                        Value::String(text) => text,
                        other => bail!("内核返回了非文本规则集合：{other}"),
                    }
                };
                let editable = !provider.is_remote() && provider.is_text_content();
                self.set_rule_set_reply(vec![
                    arg(0).into(),
                    "open".into(),
                    provider.id.clone(),
                    provider.label.clone(),
                    text,
                    if editable { "true" } else { "false" }.into(),
                    crate::rule_sets::token(&provider),
                ]);
            }
            // _handleEditorSave: [id ("" for a new set), label, content, token].
            "rule-set-save" => {
                let (id, label, content) = (arg(0), arg(1).trim(), arg(2));
                if let Some(issue) = crate::rule_sets::label_issue(label, &providers, id) {
                    bail!(issue);
                }
                let previous = if id.is_empty() { None } else { Some(current(id, arg(3))?) };
                let mut provider = previous.clone().unwrap_or_else(|| crate::rule_sets::RuleProvider {
                    id: crate::rule_sets::fresh_id(),
                    ..Default::default()
                });
                provider.label = label.into();
                let (mut next, restore) = crate::rule_sets::compile_content(&provider, &home, content.as_bytes(), |name| {
                    self.compile_in_home(name)
                })?;
                next.last_update = crate::subscriptions::unix_now();
                self.put_rule_set(next, previous, Some(restore))?;
            }
            // _handleImportFromFile: [path].
            "rule-set-import-file" => {
                let path = std::path::Path::new(arg(0));
                let bytes = std::fs::read(path).context("无法读取文件")?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let taken = providers.iter().map(|p| p.label.clone()).collect();
                let label = crate::rule_sets::new_label(crate::rule_sets::file_stem(&name), &taken);
                let provider =
                    crate::rule_sets::RuleProvider { id: crate::rule_sets::fresh_id(), label: label.clone(), ..Default::default() };
                let (mut next, restore) =
                    crate::rule_sets::compile_content(&provider, &home, &bytes, |name| self.compile_in_home(name))?;
                next.last_update = crate::subscriptions::unix_now();
                self.put_rule_set(next, None, Some(restore))?;
            }
            // _handleImportFromUrl: [label, url] or ["", "", batch text].
            "rule-set-import-url" => {
                let mut taken: std::collections::HashSet<String> = providers.iter().map(|p| p.label.clone()).collect();
                let mut added = Vec::new();
                let mut skipped = 0;
                if arg(2).trim().is_empty() {
                    let url = arg(1).trim();
                    if !arg(0).trim().is_empty() {
                        if let Some(issue) = crate::rule_sets::label_issue(arg(0), &providers, "") {
                            bail!(issue);
                        }
                    }
                    if let Some(issue) = crate::rule_sets::url_issue(url) {
                        bail!(issue);
                    }
                    let label = if arg(0).trim().is_empty() {
                        crate::rule_sets::new_label(&crate::rule_sets::url_stem(url), &taken)
                    } else {
                        arg(0).trim().to_string()
                    };
                    added.push(crate::rule_sets::RuleProvider {
                        id: crate::rule_sets::fresh_id(),
                        label,
                        url: url.into(),
                        ..Default::default()
                    });
                } else {
                    let existing = providers.iter().filter(|p| p.is_remote()).map(|p| p.url.clone()).collect();
                    let parsed = crate::rule_sets::parse_urls(arg(2), &existing);
                    if let Some((line, url)) = parsed.issues.first() {
                        bail!("第 {line} 行：{}（{url}）", crate::rule_sets::url_issue(url).unwrap_or_default());
                    }
                    skipped = parsed.skipped_existing;
                    if parsed.entries.is_empty() {
                        bail!(if skipped > 0 { "这些 URL 均已存在" } else { "URL不能为空" });
                    }
                    for url in parsed.entries {
                        let label = crate::rule_sets::new_label(&crate::rule_sets::url_stem(&url), &taken);
                        taken.insert(label.clone());
                        added.push(crate::rule_sets::RuleProvider {
                            id: crate::rule_sets::fresh_id(),
                            label,
                            url,
                            ..Default::default()
                        });
                    }
                }
                let mut next = self.settings.clone();
                next.config_resources.rule_providers.extend(added.iter().cloned());
                self.commit_rule_sets(next, Vec::new(), None)?;
                for provider in &added {
                    self.rule_set_compiles.enqueue(&provider.id, true);
                }
                if skipped > 0 {
                    self.notices.info(format!("正在下载 {} 个规则集合，已跳过 {skipped} 个已存在的 URL", added.len()));
                }
            }
            // _showClashProviderOptions: [id, label, url, token].
            "rule-set-options" => {
                let previous = current(arg(0), arg(3))?;
                if let Some(issue) = crate::rule_sets::label_issue(arg(1), &providers, arg(0)) {
                    bail!(issue);
                }
                let mut provider = previous.clone();
                provider.label = arg(1).trim().into();
                if previous.is_remote() {
                    if let Some(issue) = crate::rule_sets::url_issue(arg(2)) {
                        bail!(issue);
                    }
                    provider.url = arg(2).trim().into();
                }
                if provider == previous {
                    self.configuration_saved = self.configuration_saved.wrapping_add(1);
                    return Ok(());
                }
                let download = provider.file_name() != previous.file_name();
                let id = provider.id.clone();
                self.put_rule_set(provider, Some(previous), None)?;
                if download {
                    self.rule_set_compiles.enqueue(&id, true);
                }
            }
            // The row's sync: [id].
            "rule-set-sync" => {
                let provider = find(arg(0))?;
                if provider.is_remote() {
                    self.rule_set_compiles.enqueue(&provider.id, true);
                }
            }
            // _handleDelete's prompt: [ticket, id].
            "rule-set-delete-preview" => {
                let provider = find(arg(1))?;
                let users = crate::rule_sets::users(&self.store, &provider.label)?;
                let message = if users.is_empty() {
                    format!("确定删除当前{}吗？", provider.label)
                } else {
                    format!("{} 仍被 {} 使用，删除后这些配置会异常。确定删除吗？", provider.label, users.join(", "))
                };
                self.set_rule_set_reply(vec![arg(0).into(), "delete".into(), provider.id, message]);
            }
            // delProvider: [id].
            "rule-set-delete" => {
                let provider = find(arg(0))?;
                let mut next = self.settings.clone();
                next.config_resources.rule_providers.retain(|p| p.id != provider.id);
                self.commit_rule_sets(next, Vec::new(), None)?;
                crate::rule_sets::clear_cache(&provider, &home);
            }
            // ClashProviders.order: [from, to].
            "rule-set-move" => {
                let (from, to): (usize, usize) = (arg(0).parse()?, arg(1).parse()?);
                if from >= providers.len() || to >= providers.len() || from == to {
                    return Ok(());
                }
                let mut next = self.settings.clone();
                let item = next.config_resources.rule_providers.remove(from);
                next.config_resources.rule_providers.insert(to, item);
                let profiles = self.store.profiles()?;
                self.commit_configuration(next, profiles)?;
            }
            _ => bail!("未知规则集合操作"),
        }
        Ok(())
    }
    /// filters.dart FiltersView: [except label ("" new), label, regex] saves
    /// after the core accepts the regex (checkFilters; a core that cannot be
    /// asked does not block the save), [label] deletes, [from, to] reorders.
    fn filter_command(&mut self, action: &str, args: &[String]) -> Result<()> {
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
        let mut next = self.settings.clone();
        let filters = &mut next.config_resources.filters;
        match action {
            "filter-save" => {
                if let Some(issue) = crate::filters::issue(arg(1), arg(2), filters, arg(0)) {
                    bail!(issue);
                }
                let filter = crate::filters::Filter { label: arg(1).trim().into(), regex: arg(2).trim().into() };
                if let Ok(reply) = self.helper_call("filter.validate", json!({"filters": [filter.regex]})) {
                    if let Some(message) = crate::proxy_link::issue_at(&reply, 0).filter(|m| !m.is_empty()) {
                        bail!("正则无效：{message}");
                    }
                }
                let filters = &mut next.config_resources.filters;
                crate::filters::put(filters, arg(0), filter);
            }
            // filters.dart _handleDelete: one label, or the selected labels one per line.
            "filter-delete" => {
                let labels: Vec<&str> = arg(0).split('\n').collect();
                filters.retain(|f| !labels.contains(&f.label.as_str()))
            }
            "filter-move" => {
                let (from, to): (usize, usize) = (arg(0).parse()?, arg(1).parse()?);
                if from >= filters.len() || to >= filters.len() || from == to {
                    return Ok(());
                }
                let item = filters.remove(from);
                filters.insert(to, item);
            }
            _ => bail!("未知筛选操作"),
        }
        let profiles = self.store.profiles()?;
        self.commit_configuration(next, profiles)?;
        if action != "filter-move" {
            self.configuration_saved = self.configuration_saved.wrapping_add(1);
        }
        Ok(())
    }
    /// clash_providers.dart _reloadIfReferenced: new content under the same
    /// definition reloads just that provider when the running profile is
    /// injected with it; a failed reload falls back to reloading the profile.
    fn reload_rule_set(&mut self, label: &str, whole: bool) {
        if self.child.is_none() || self.api.is_none() {
            return;
        }
        let Ok(profiles) = self.store.profiles() else { return };
        let Some(active) = profiles.iter().find(|p| p.id == self.settings.active_profile && p.custom).cloned() else {
            return;
        };
        let Ok(raw) = crate::profile_ops::raw(&self.store, &active.id) else { return };
        if !crate::rule_sets::injected(&raw, &self.settings.config_resources.rule_providers)
            .iter()
            .any(|p| p.label == label)
        {
            return;
        }
        let reloaded = if whole {
            Err(anyhow::anyhow!("集合定义已变化"))
        } else {
            self.api().and_then(|api| api.request(Method::PUT, &["providers", "rules", label], None).map(|_| ()))
        };
        if let Err(error) = reloaded {
            if !whole {
                self.push_log(format!("[客户端] 重新加载规则集合 {label} 失败：{error:#}"));
            }
            let fallback = self
                .store
                .runtime_with_profiles(&self.settings, &raw, &active, &profiles)
                .and_then(|yaml| self.reload_profile(&String::from_utf8_lossy(&yaml), &active.id));
            if let Err(error) = fallback {
                self.push_log(format!("[客户端] 重新应用配置失败：{error:#}"));
            }
        }
    }
    /// clash_providers.dart putProvider with database.dart ClashProviders.put:
    /// a rename rewrites every custom profile's references with it, and the
    /// old cache goes once the file name changed.
    fn put_rule_set(
        &mut self,
        provider: crate::rule_sets::RuleProvider,
        previous: Option<crate::rule_sets::RuleProvider>,
        restore: Option<crate::rule_sets::PreviousFiles>,
    ) -> Result<()> {
        let files = match &previous {
            Some(old) if old.label != provider.label => {
                match crate::rule_sets::renamed_references(&self.store, &old.label, &provider.label) {
                    Ok(files) => files,
                    Err(error) => {
                        if let Some(restore) = restore {
                            restore.restore();
                        }
                        return Err(error);
                    }
                }
            }
            _ => Vec::new(),
        };
        let mut next = self.settings.clone();
        let list = &mut next.config_resources.rule_providers;
        match list.iter_mut().find(|p| p.id == provider.id) {
            Some(slot) => *slot = provider.clone(),
            None => list.push(provider.clone()),
        }
        let content = restore.is_some();
        let before = self.settings.config_resources.rule_providers.clone();
        self.commit_rule_sets(next, files, restore)?;
        if content && crate::rule_sets::same_definitions(&before, &self.settings.config_resources.rule_providers) {
            self.reload_rule_set(&provider.label, false);
        }
        if let Some(old) = previous.filter(|old| old.file_name() != provider.file_name()) {
            crate::rule_sets::clear_cache(&old, &self.store.dir);
        }
        Ok(())
    }
    /// clash_providers.dart _compile results: the detected behavior / format
    /// lands on the set as it is by then, and a referencing profile reloads.
    fn tick_rule_sets(&mut self) -> bool {
        if !self.rule_sets_checked {
            self.rule_sets_checked = true;
            let home = self.store.dir.clone();
            for p in &self.settings.config_resources.rule_providers {
                let missing = !p.core_path(&home).is_file()
                    || (p.is_compiled() && !p.compiled_path(&home).is_file());
                if missing && (p.is_remote() || p.path(&home).is_file()) {
                    self.rule_set_compiles.enqueue(&p.id, p.is_remote() && !p.path(&home).is_file());
                }
            }
        }
        let providers = self.settings.config_resources.rule_providers.clone();
        let Some(done) = self
            .rule_set_compiles
            .tick(&providers, &self.store.dir, self.native.clone())
        else {
            return false;
        };
        let failed = done.id.clone();
        let outcome = done.result.and_then(|info| {
            let mut next = self.settings.clone();
            let Some(provider) = next
                .config_resources
                .rule_providers
                .iter_mut()
                .find(|p| p.id == done.id && p.file_name() == done.file_name)
            else {
                return Ok(());
            };
            provider.with_info(&info);
            provider.last_update = crate::subscriptions::unix_now();
            let label = provider.label.clone();
            // A new behavior / format is a change the commit reloads; the
            // same shape reloads the provider, or the profile when the
            // injected definition moved (first download or first mrs).
            let moved = provider.definition(&self.store.dir) != done.definition;
            let reshaped = !crate::rule_sets::same_definitions(
                &self.settings.config_resources.rule_providers,
                &next.config_resources.rule_providers,
            );
            self.commit_configuration(next, self.store.profiles()?)?;
            if !reshaped {
                self.reload_rule_set(&label, moved);
            }
            Ok(())
        });
        if let Err(error) = outcome {
            self.push_log(format!("[客户端] {error:#}"));
            let label = self.settings.config_resources.rule_providers.iter().find(|p| p.id == failed).map(|p| p.label.clone()).unwrap_or_default();
            let _ = self.resource_failed(&format!("app-rules:{failed}"), &label, error);
        }
        true
    }
    fn commit_configuration(
        &mut self,
        next: Settings,
        profiles: Vec<crate::store::Profile>,
    ) -> Result<()> {
        self.commit_configuration_files(next, profiles, Vec::new())
    }
    fn commit_configuration_files(
        &mut self,
        next: Settings,
        profiles: Vec<crate::store::Profile>,
        files: Vec<(String, Vec<u8>)>,
    ) -> Result<()> {
        let previous = self.store.profiles()?;
        if let Some(p) = profiles.iter().find(|p| {
            p.id == self.configuration_profile_id
                && p.id != self.settings.active_profile
                && previous
                    .iter()
                    .find(|old| old.id == p.id)
                    .is_some_and(|old| {
                        files.iter().any(|(id, _)| id == &p.id)
                            || crate::configuration::affects_runtime(
                                old,
                                p,
                                &self.settings.config_resources,
                                &next.config_resources,
                            )
                    })
        }) {
            let raw = if let Some((_, raw)) = files.iter().find(|(id, _)| id == &p.id) {
                raw.clone()
            } else {
                crate::profile_ops::raw(&self.store, &p.id)?
            };
            let yaml = self
                .store
                .runtime_with_profiles(&next, &raw, p, &profiles)?;
            crate::profile_ops::validate_runtime(&self.store, &yaml)?;
        }
        let runtime = if let Some(p) = profiles.iter().find(|p| {
            p.id == self.settings.active_profile
                && previous
                    .iter()
                    .find(|old| old.id == p.id)
                    .is_some_and(|old| {
                        files.iter().any(|(id, _)| id == &p.id)
                            || crate::configuration::affects_runtime(
                                old,
                                p,
                                &self.settings.config_resources,
                                &next.config_resources,
                            )
                    })
        }) {
            let raw = if let Some((_, raw)) = files.iter().find(|(id, _)| id == &p.id) {
                raw.clone()
            } else {
                crate::profile_ops::raw(&self.store, &p.id)?
            };
            let yaml = self
                .store
                .runtime_with_profiles(&next, &raw, p, &profiles)?;
            self.ignored_pending.set(Some(crate::source_restrict::last().1));
            crate::profile_ops::validate_runtime(&self.store, &yaml)?;
            Some(yaml)
        } else {
            None
        };
        let apply = self.child.is_some() && self.api.is_some() && runtime.is_some();
        let old = if apply {
            Some(std::fs::read_to_string(
                self.store.dir.join("runtime.yaml"),
            )?)
        } else {
            None
        };
        if apply {
            let selected = profiles.iter().find(|p| p.id == self.settings.active_profile).map(|p| p.selected_map.clone()).unwrap_or_default();
            if let Err(error) = self.api()?.reload_profile(
                &String::from_utf8_lossy(runtime.as_ref().unwrap()),
                &selected,
                &self.selected_for(&self.settings.active_profile)?,
            ) {
                self.reload_profile(old.as_deref().unwrap(), &self.settings.active_profile)
                    .context("应用失败且恢复旧配置失败")?;
                return Err(error);
            }
        }
        if let Err(error) = self.store.commit_configuration_files(
            &next,
            &profiles,
            if apply { runtime.as_deref() } else { None },
            &files,
        ) {
            if let Some(old) = old {
                self.reload_profile(&old, &self.settings.active_profile)
                    .context("保存失败且恢复旧内核失败")?;
            }
            return Err(error);
        }
        self.settings = next;
        self.settings_revision += 1;
        if let Some(p) = profiles.iter().find(|p| p.id == self.settings.active_profile) {
            if previous.iter().find(|old| old.id == p.id).is_some_and(|old| old.selected_map != p.selected_map || old.current_group_name != p.current_group_name || old.unfold_set != p.unfold_set) {
                self.group = p.current_group_name.clone();
                self.unfolded = p.unfold_set.clone();
                self.forced_picks = p.selected_map.clone();
                self.state_profile = Some(p.id.clone());
            }
        }
        if apply {
            self.last_poll = Instant::now() - Duration::from_secs(3);
        }
        if apply {
            self.notices.success("已应用");
        }
        Ok(())
    }
    /// validateConfigWithData: the text as a runtime the core accepts.
    /// A download under way does not hold it back: saving ends it
    /// (v0.9.6 saveContent, Jobs::supersede).
    fn check_profile_file(&self, id: &str, text: &str) -> Result<Vec<u8>> {
        let edit = self
            .file_edit
            .as_ref()
            .filter(|e| e.id == id)
            .context("编辑会话已失效，请重新打开配置文件")?;
        let runtime = edit.candidate(&self.store, &self.settings, text)?;
        crate::profile_ops::validate_runtime(&self.store, &runtime)?;
        Ok(runtime)
    }
    fn save_profile_file(&mut self, id: &str, text: &str) -> Result<()> {
        let runtime = self.check_profile_file(id, text)?;
        // Fetch current metadata: a name/URL/selection edit must not be overwritten.
        let profile = self
            .store
            .profiles()?
            .into_iter()
            .find(|p| p.id == id)
            .context("配置不存在")?;
        let apply =
            self.settings.active_profile == id && self.child.is_some() && self.api.is_some();
        let old_runtime = if apply {
            Some(std::fs::read_to_string(
                self.store.dir.join("runtime.yaml"),
            )?)
        } else {
            None
        };
        self.delays.cancel();
        if apply {
            if let Err(error) = self.reload_profile(&String::from_utf8_lossy(&runtime), id) {
                self.reload_profile(old_runtime.as_deref().unwrap(), id)
                    .context("保存未生效，恢复旧内核配置也失败")?;
                return Err(error.context("内核拒绝配置，已保留旧文件"));
            }
        }
        if let Err(error) = self.store.commit_profile(
            &profile,
            text.as_bytes(),
            apply.then_some(runtime.as_slice()),
        ) {
            if let Some(old) = &old_runtime {
                self.reload_profile(old, id)
                    .context("文件保存失败，恢复旧内核配置也失败")?;
            }
            return Err(error);
        }
        // profiles.dart saveContent: a download under way no longer lands.
        self.updates.supersede(id);
        if self.update_batch.0.remove(id) && self.update_batch.0.is_empty() && !self.update_batch.1.is_empty() {
            let failures = std::mem::take(&mut self.update_batch.1);
            self.notices.failures(failures);
        }
        self.file_edit = None;
        self.refresh_referenced_profile(id);
        self.file_saved = self.file_saved.wrapping_add(1);
        if !apply && self.settings.active_profile == id && self.api.is_some() {
            self.notices.info("配置文件已保存；外部内核需手动应用");
        }
        if apply {
            if let Err(error) = self.poll() {
                self.error_message = error.to_string();
            }
        }
        Ok(())
    }
    /// network.dart's rows: saved with the settings; a change that reaches
    /// the runtime is checked by the core and reloaded like the overrides,
    /// and the system proxy takes a new bypass list at once.
    fn external_controller(&mut self, key: &str, value: &str) -> Result<()> {
        if self.connected && self.child.is_none() {
            bail!("已连接外部内核，外部控制器由该内核自身配置决定");
        }
        let mut next = self.settings.clone();
        if key == "cors" {
            if !next.external_controller || !next.event_core || crate::concord_host::executable().is_none() {
                bail!("请先启用 Concord 外部控制器");
            }
            let enabled = value.parse::<bool>().context("无效的跨域设置")?;
            if next.external_controller_cors == enabled {
                return Ok(());
            }
            next.external_controller_cors = enabled;
            if self.child.is_some() {
                let core = self.native.as_ref().context("跨域设置需要 Concord 内核")?;
                core.set_controller_cors(enabled)?;
                if let Err(error) = self.store.save_settings(&next) {
                    core.set_controller_cors(!enabled).context("跨域设置保存失败，无法恢复原设置")?;
                    return Err(error);
                }
            } else {
                self.store.save_settings(&next)?;
            }
            self.settings = next;
            self.settings_revision = self.settings_revision.wrapping_add(1);
            return Ok(());
        }
        let open = match key {
            "enable" => match value {
                "true" => true,
                "false" => false,
                _ => bail!("无效的外部控制器设置"),
            },
            "secret" => {
                let secret = value.trim();
                if secret.chars().count() > crate::network::PASSWORD_MAX {
                    bail!("外部控制器密钥最多 {} 个字符", crate::network::PASSWORD_MAX);
                }
                if !secret.is_empty() {
                    next.secret = secret.into();
                }
                !secret.is_empty() && next.external_controller
            }
            _ => bail!("未知外部控制器设置"),
        };
        if open && !self.settings.external_controller {
            // ensureControllerSecret: a fresh 32-character secret.
            next.secret = crate::credentials::random_text(32)?;
            next.endpoint = format!("http://127.0.0.1:{}", crate::network::EXTERNAL_CONTROLLER_PORT);
            if !crate::bootstrap::controller_port_free(&next.endpoint) {
                bail!("{} 端口已被占用，无法开启外部控制器", crate::network::EXTERNAL_CONTROLLER_PORT);
            }
        } else if !open && self.settings.external_controller {
            next.secret = crate::credentials::random_secret()?;
            next.endpoint = format!("http://127.0.0.1:{}", crate::bootstrap::free_port(19090)?);
        }
        next.external_controller = open;
        if next.endpoint == self.settings.endpoint && next.secret == self.settings.secret {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.settings, next);
        self.store.save_settings(&self.settings)?;
        self.settings_revision = self.settings_revision.wrapping_add(1);
        if self.child.is_none() {
            return Ok(());
        }
        // The core serves one controller, so it restarts on the new address.
        let system_proxy = self.proxy_enabled;
        let restarted = self.action("restart-core");
        if let Err(error) = restarted {
            self.settings = old;
            self.store.save_settings(&self.settings)?;
            self.settings_revision = self.settings_revision.wrapping_add(1);
            if self.child.is_none() {
                let _ = self.action("start");
            }
            if system_proxy && !self.proxy_enabled {
                let _ = self.apply_system_proxy();
            }
            return Err(error.context("外部控制器设置未生效，已恢复"));
        }
        if system_proxy && !self.proxy_enabled {
            self.apply_system_proxy()?;
        }
        Ok(())
    }
    fn save_network(&mut self, next: crate::network::Network) -> Result<()> {
        if next == self.settings.network {
            return Ok(());
        }
        self.delays.cancel();
        let old = self.settings.clone();
        let reaches_runtime = {
            let mut same = old.network.clone();
            same.bypass_domain = next.bypass_domain.clone();
            same.pac_mode = next.pac_mode;
            same.pac_script = next.pac_script.clone();
            same != next
        };
        let local = url::Url::parse(&self.settings.endpoint)
            .is_ok_and(|u| matches!(u.host_str(), Some("127.0.0.1" | "localhost")));
        if reaches_runtime && local {
            if let Some(api) = &self.api {
                api.get(&["version"])?;
            }
        }
        let mut settings = self.settings.clone();
        settings.network = next;
        self.store.save_settings(&settings)?;
        self.settings = settings;
        let old_runtime = std::fs::read(self.store.dir.join("runtime.yaml")).ok();
        let mut attempted_reload = false;
        let result = (|| -> Result<()> {
            if !reaches_runtime || self.settings.active_profile.is_empty() {
                return Ok(());
            }
            let runtime = self.runtime_for(&self.settings)?;
            crate::bootstrap::validate(std::path::Path::new(&self.settings.core_path), &self.store.dir, &runtime)?;
            if self.api.is_some() && local {
                let payload = std::fs::read_to_string(runtime)?;
                attempted_reload = true;
                self.reload_profile(&payload, &self.settings.active_profile)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.store.save_settings(&old)?;
            self.settings = old;
            let _ = self.runtime_for(&self.settings);
            if attempted_reload {
                if let Some(old_runtime) = old_runtime {
                    self.reload_profile(&String::from_utf8_lossy(&old_runtime), &self.settings.active_profile)
                        .context("保存网络设置失败，恢复旧内核也失败")?;
                }
            }
            return Err(error);
        }
        let (a, b) = (&old.network, &self.settings.network);
        if self.proxy_enabled && (a.bypass_domain != b.bypass_domain || a.pac_mode != b.pac_mode || (b.pac_mode && a.pac_script != b.pac_script)) {
            let port = self.proxy_port().context("内核没有启用 HTTP 或 mixed 代理端口")?;
            self.start_system_proxy(port)?;
        }
        if reaches_runtime && self.api.is_some() {
            self.poll()?;
        }
        Ok(())
    }
    /// Settings that reach the runtime config (hosts, appendSystemDns):
    /// saved, checked by the real core and reloaded into a local one; a
    /// failure restores the old settings and runtime.
    fn save_runtime_settings(&mut self, next: Settings, label: &str) -> Result<()> {
        self.delays.cancel();
        let old = self.settings.clone();
        let local = url::Url::parse(&self.settings.endpoint)
            .is_ok_and(|u| matches!(u.host_str(), Some("127.0.0.1" | "localhost")));
        self.store.save_settings(&next)?;
        self.settings = next;
        let old_runtime = std::fs::read(self.store.dir.join("runtime.yaml")).ok();
        let mut attempted_reload = false;
        let result = (|| -> Result<()> {
            if self.settings.active_profile.is_empty() {
                return Ok(());
            }
            let runtime = self.runtime_for(&self.settings)?;
            crate::bootstrap::validate(std::path::Path::new(&self.settings.core_path), &self.store.dir, &runtime)?;
            if self.api.is_some() && local {
                let payload = std::fs::read_to_string(runtime)?;
                attempted_reload = true;
                self.reload_profile(&payload, &self.settings.active_profile)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.store.save_settings(&old)?;
            self.settings = old;
            let _ = self.runtime_for(&self.settings);
            if attempted_reload {
                if let Some(old_runtime) = old_runtime {
                    self.reload_profile(&String::from_utf8_lossy(&old_runtime), &self.settings.active_profile)
                        .with_context(|| format!("保存{label}失败，恢复旧内核也失败"))?;
                }
            }
            return Err(error);
        }
        if self.api.is_some() && local {
            self.poll()?;
        }
        Ok(())
    }
    fn save_overrides(&mut self, text: &str) -> Result<()> {
        self.delays.cancel();
        crate::tools::parse_overrides(text)?;
        if let Some(api) = &self.api {
            let endpoint = url::Url::parse(&self.settings.endpoint)?;
            if !matches!(endpoint.host_str(), Some("127.0.0.1" | "localhost")) {
                bail!("覆写配置仅能应用到本地内核");
            }
            // Force a live authentication check before modifying any files.
            api.get(&["version"])?;
        }
        if self.settings.active_profile.is_empty() {
            bail!("请先导入并选择配置，再保存内核设置");
        }
        let old = crate::tools::overrides(&self.store)?;
        let old_runtime = std::fs::read(self.store.dir.join("runtime.yaml")).ok();
        crate::tools::save_overrides(&self.store, text)?;
        let mut attempted_reload = false;
        let result = (|| -> Result<()> {
            let runtime = self.runtime_for(&self.settings)?;
            crate::bootstrap::validate(
                std::path::Path::new(&self.settings.core_path),
                &self.store.dir,
                &runtime,
            )?;
            if self.api.is_some() {
                let payload = std::fs::read_to_string(runtime)?;
                attempted_reload = true;
                self.reload_profile(&payload, &self.settings.active_profile)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            crate::tools::save_overrides(&self.store, &old)?;
            let _ = self.runtime_for(&self.settings);
            if attempted_reload {
                if let Some(old_runtime) = old_runtime {
                    self.reload_profile(
                        &String::from_utf8_lossy(&old_runtime),
                        &self.settings.active_profile,
                    )
                    .context("保存覆写失败，恢复旧内核也失败")?;
                }
            }
            return Err(error);
        }
        self.settings_revision += 1;
        if self.api.is_some() {
            self.poll()?;
        }
        Ok(())
    }
    /// The page's rows are read as they are sent; this reports what cannot be.
    fn load_resources(&mut self) -> Result<()> {
        self.resource_rows().map(|_| self.emit_due = true)
    }
    fn resource_rows(&self) -> Result<Vec<crate::ResourceRow>> {
        let overrides = crate::tools::parse_overrides(&crate::tools::overrides(&self.store)?)?;
        Ok(crate::resources::rows(
            &self.store.dir,
            &overrides,
            &self.settings.config_resources,
            &self.icon_sets.sets,
            &self.mitm_modules.view(),
            crate::resources::Updating {
                geo: &self.geo_updates,
                icon_sets: self.icon_set_jobs.ids(),
                rule_sets: self.rule_set_compiles.ids(),
                scripts: self.resource_downloads.ids(),
            },
        ))
    }
    /// GeoResourceAction.updateGeoResource: accepted here, its end is an event.
    fn update_geo(&mut self, geo: &'static crate::resources::Geo, announce: bool) -> Result<()> {
        if self.geo_updates.updating(geo.name) {
            return Ok(());
        }
        self.api()?;
        let core = self.native.as_ref().context("外部内核的地理数据库由该内核自行更新")?;
        self.geo_updates.begin(geo, announce);
        if let Err(error) = core.call("geo.update", json!({"type": geo.name})) {
            self.geo_updates.refused(geo);
            return Err(error);
        }
        Ok(())
    }
    /// ResourcesAction.updateAll.
    fn update_all_resources(&mut self) -> Result<()> {
        let mut failures = Vec::new();
        for geo in crate::resources::files() {
            if let Err(error) = self.update_geo(geo, false) {
                failures.push(Failure { label: geo.name.into(), message: error.to_string() });
            }
        }
        let mut ids = std::collections::HashSet::new();
        for set in self.icon_sets.sets.iter().filter(|s| s.is_remote()) {
            ids.insert(format!("icon-set:{}", set.id));
            self.icon_set_jobs.enqueue(crate::icon_sets::Job::Sync(set.clone()));
        }
        for set in self.settings.config_resources.rule_providers.iter().filter(|p| p.is_remote()) {
            ids.insert(format!("app-rules:{}", set.id));
            self.rule_set_compiles.enqueue(&set.id, true);
        }
        for script in self.settings.config_resources.scripts.iter().filter(|s| !s.url.is_empty()) {
            match self.resource_downloads.enqueue(script.clone()) {
                Ok(()) => { ids.insert(format!("script:{}", script.id)); }
                Err(error) => failures.push(Failure { label: script.name.clone(), message: error.to_string() }),
            }
        }
        if self.store.dir.join("mitm/modules.json").is_file() {
            match self.mitm_modules.sync_resources(None) {
                Ok(modules) => ids.extend(modules.into_iter().map(|id| format!("module:{id}"))),
                Err(error) => failures.push(Failure { label: "模块".into(), message: error.to_string() }),
            }
        }
        self.resource_batch = Some((ids, failures));
        self.emit_due = true;
        Ok(())
    }
    fn in_resource_batch(&self, id: &str) -> bool {
        self.resource_batch.as_ref().is_some_and(|(ids, _)| ids.contains(id))
    }
    fn resource_failed(&mut self, id: &str, name: &str, error: anyhow::Error) -> Result<bool> {
        let failure = Failure { label: name.into(), message: error.to_string() };
        if self.in_resource_batch(id) {
            self.resource_batch.as_mut().unwrap().1.push(failure);
        } else {
            self.notices.failures(vec![failure]);
        }
        Ok(true)
    }
    /// dialogs.showFailures, once nothing of the batch is left running.
    fn tick_resource_batch(&mut self) {
        let busy = self.icon_set_jobs.active()
            || self.rule_set_compiles.active()
            || self.resource_downloads.active()
            || crate::resources::files().any(|g| self.geo_updates.updating(g.name));
        if self.resource_batch.is_none() || busy
            || self.mitm_modules.view().updating.iter().any(|id| self.in_resource_batch(&format!("module:{id}")))
        {
            return;
        }
        let (_, failures) = self.resource_batch.take().unwrap_or_default();
        self.emit_due = true;
        self.notices.failures(failures);
    }
    fn tick_theme(&mut self) -> bool {
        if self.settings.theme_mode.as_deref() != Some("system")
            || self.last_theme.elapsed() < Duration::from_secs(2)
        {
            return false;
        }
        self.last_theme = Instant::now();
        let dark = platform::system_dark();
        if dark == self.settings.dark {
            return false;
        }
        self.settings.dark = dark;
        self.settings_revision += 1;
        true
    }
    /// The services the dashboard card shows, first in the saved order.
    fn services_on_card(&self) -> Vec<&'static crate::service_probe::Target> {
        let view = &self.settings.dashboard_view;
        let mut targets = crate::service_probe::enabled(&view.service_order, &view.disabled_services);
        targets.truncate(self.shown_services);
        targets
    }
    fn tick_probes(&mut self) -> bool {
        if !self.connected {
            self.probes_http = None;
            self.probes.set_http(None);
            self.probes.disconnect();
            return false;
        }
        let port = self.configs["mixed-port"].as_u64().filter(|p| *p > 0).or_else(|| self.configs["port"].as_u64().filter(|p| *p > 0));
        let key = (self.memory_epoch, port.and_then(|p| u16::try_from(p).ok()).unwrap_or(0), self.proxy_credentials());
        if self.probes_http.as_ref() != Some(&key) {
            let client = self.proxy_client().ok();
            self.probes.set_http(client.clone());
            if self.probes_http.as_ref().map(|k| k.0) != Some(self.memory_epoch) {
                match (&self.native, client) {
                    (Some(core), _) => self.probes.connect(crate::probes::Core::Native(core.clone())),
                    (None, Some(client)) => self.probes.connect(crate::probes::Core::Http(client)),
                    (None, None) => {}
                }
            }
            self.probes_http = Some(key);
        }
        let shown = self.services_on_card();
        let listed = if self.services_open {
            crate::service_probe::enabled(&self.settings.dashboard_view.service_order, &self.settings.dashboard_view.disabled_services)
        } else {
            Vec::new()
        };
        // Worker tests drive a whole worker; they must not reach the internet.
        let exit = !self.settings.dashboard_view.status_no_exit;
        self.probes.watch(self.visible && self.page == 0 && !cfg!(test), exit, &shown, &listed);
        self.probes.tick()
    }
    fn tick_counts(&mut self) -> bool {
        if !self.visible || self.page != 0 {
            return false;
        }
        let external = self.connected && self.child.is_none() && self.native.is_none();
        let config = (!external && !self.settings.active_profile.is_empty())
            .then(|| self.store.dir.join("runtime.yaml"))
            .filter(|p| p.is_file());
        let written = config.as_ref().and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
        let key = crate::dashboard_cards::CountKey { config, written, session: self.memory_epoch, connected: self.connected };
        self.counter.tick(key, self.api.clone().filter(|_| self.connected))
    }
    /// MemoryDetailSheet._release: a forced collection, then a new reading.
    fn release_memory(&mut self) {
        let freed = (|| -> Result<i64> {
            let core = self.native.clone().context("释放内存需要内置内核")?;
            let before = platform::memory() + self.core_memory.map(|m| m.rss).unwrap_or(0);
            core.call("core.gc", Value::Null)?;
            let stats = self.api()?.memory_stats()?;
            self.core_memory = Some(stats);
            Ok(before.saturating_sub(platform::memory() + stats.rss) as i64)
        })();
        self.memory_release = (self.memory_release.0.wrapping_add(1), freed.unwrap_or(-1));
    }
    /// Whether the dashboard's memory card is drawing the trend now.
    fn memory_trending(&self) -> bool {
        self.settings.dashboard_view.memory_trend && self.page == 0 && self.visible
    }
    fn tick_memory(&mut self) -> bool {
        let ready = self.memory_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        let mut changed = false;
        // _MemoryHistory._resetSession: each core session draws its own line.
        if self.memory_history_epoch != self.memory_epoch || !self.settings.dashboard_view.memory_trend {
            self.memory_history_epoch = self.memory_epoch;
            self.memory_history.clear();
            self.memory_read = None;
        }
        if let Some((epoch, value)) = ready {
            self.memory_rx = None;
            if epoch == self.memory_epoch && self.connected {
                self.core_memory = value;
                changed = true;
                if let Some(read) = self.memory_read.take() {
                    self.memory_history.record(read, value.map(|m| platform::memory() + m.rss));
                }
            }
            self.memory_read = None;
        }
        let now = Instant::now();
        let trending = self.memory_trending() && self.memory_history.due(now);
        // Without a core the line follows the app alone.
        if trending && !self.connected {
            self.memory_history.record(now, Some(platform::memory()));
            changed = true;
        }
        if self.page == 0
            && self.visible
            && self.connected
            && self.memory_rx.is_none()
            && (trending || (!self.memory_trending() && self.last_memory.elapsed() >= Duration::from_secs(2)))
        {
            if let Some(api) = self.api.clone() {
                let (tx, rx) = mpsc::sync_channel(1);
                let epoch = self.memory_epoch;
                self.memory_rx = Some(rx);
                self.last_memory = Instant::now();
                self.memory_read = trending.then_some(self.last_memory);
                std::thread::spawn(move || {
                    let value = api.memory_stats().ok();
                    let _ = tx.send((epoch, value));
                });
            }
        }
        changed
    }
    fn poll(&mut self) -> Result<()> {
        self.sync_profile_state()?;
        self.last_poll = Instant::now();
        let api = self.api()?;
        let version = api.get(&["version"])?;
        let configs = api.get(&["configs"])?;
        let requested_at = chrono::Utc::now();
        let connections = if self.visible && matches!(self.page, 0 | 3) {
            api.get(&["connections"])?
        } else {
            Value::Null
        };

        if self.visible && (matches!(self.page, 0 | 1) || self.proxies.is_null()) {
            self.proxies = api.get(&["proxies"])?;
            *self.proxy_search.get_mut() = Default::default();
        }
        // _standingRuleIndex reads the rules in force on the requests page too.
        if self.visible && (self.page == 4 || (matches!(self.page, 3 | 15) && (self.rules.is_null() || self.rules_stale.get()))) {
            self.rules = api.get(&["rules"])?;
            self.rules_stale.set(false);
            self.connection_context_sent.set(None);
        }
        let yaml = if self.child.is_some() {
            std::fs::read(self.store.dir.join("runtime.yaml"))
                .ok()
                .and_then(|b| serde_yaml::from_slice::<serde_yaml::Value>(&b).ok())
        } else {
            None
        };
        self.delays.context = crate::delay::Context::from_config(&configs, yaml.as_ref());
        if self.native.is_none() {
            self.delays.import_http(&self.proxies["proxies"]);
        }
        let native_traffic = match api.traffic(self.settings.only_statistics_proxy) {
            Ok(v) => v,
            Err(error) => {
                self.push_log(format!("[客户端] 流量统计不可用：{error}"));
                None
            }
        };
        self.traffic_total = native_traffic.map(|[_, _, up, down]| [up, down]);
        let filtered_unavailable = self.settings.only_statistics_proxy && native_traffic.is_none();
        let up = connections["uploadTotal"].as_u64().unwrap_or(0);
        let down = connections["downloadTotal"].as_u64().unwrap_or(0);
        let now = Instant::now();
        self.rates.update(&connections, now);
        if connections.is_object() {
            // ConnectionPoller: the open ones with their sampled speeds.
            let mut open = crate::connection_log::ConnectionLog::trackers_of(&connections);
            for tracker in &mut open {
                if let Some((up, down)) = self.rates.speed(&tracker.id) {
                    tracker.upload_speed = Some(up);
                    tracker.download_speed = Some(down);
                }
                if self.mitm_link(&tracker.metadata, tracker.start).is_some() {
                    tracker.metadata["mitm"] = true.into();
                }
            }
            self.connection_log.sync(open, requested_at);
        }
        if let Some((time, prev_up, prev_down)) = self.previous {
            let secs = now.duration_since(time).as_secs_f64().max(0.1);
            let u = native_traffic.map(|v| v[0]).unwrap_or_else(|| {
                if filtered_unavailable || self.native.is_some() {
                    0
                } else {
                    (up.saturating_sub(prev_up) as f64 / secs) as u64
                }
            });
            let d = native_traffic.map(|v| v[1]).unwrap_or_else(|| {
                if filtered_unavailable || self.native.is_some() {
                    0
                } else {
                    (down.saturating_sub(prev_down) as f64 / secs) as u64
                }
            });
            self.up = format!("{}/s", bytes(u));
            self.down = format!("{}/s", bytes(d));
            if now.duration_since(time) >= Duration::from_millis(500) {
                self.bars.pop_front();
                self.bars.push_back(u.saturating_add(d));
                self.upload_bars.pop_front();
                self.upload_bars.push_back(u);
                self.download_bars.pop_front();
                self.download_bars.push_back(d);
            }
        }
        if let Some([u, d, ..]) = native_traffic {
            self.up = format!("{}/s", bytes(u));
            self.down = format!("{}/s", bytes(d));
        } else if filtered_unavailable || self.native.is_some() {
            self.up = "—".into();
            self.down = "—".into();
        }
        self.previous = Some((now, up, down));
        self.connections = connections;
        self.configs = configs;
        self.version = version["version"].as_str().unwrap_or("unknown").into();
        let was_connected = self.connected;
        self.connected = true;
        if !was_connected {
            self.connected_since = Some(Instant::now());
        }
        self.sync_logs();
        let groups = self.groups();
        if !groups.contains(&self.group) {
            self.group = groups.first().cloned().unwrap_or_default();
        }
        Ok(())
    }
    fn proxy_client(&self) -> Result<reqwest::blocking::Client> {
        if !self.connected {
            bail!("请先连接内核");
        }
        let url = url::Url::parse(&self.settings.endpoint)?;
        if !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
            bail!("当前检测仅支持本地内核");
        }
        let port = self.configs["mixed-port"]
            .as_u64()
            .filter(|p| *p > 0)
            .or_else(|| self.configs["port"].as_u64().filter(|p| *p > 0))
            .context("内核未启用 HTTP 代理端口")?;
        let port = u16::try_from(port)?;
        let mut proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))?;
        if let Some((user, pass)) = self.proxy_credentials().as_deref().and_then(|a| a.split_once(':')) {
            proxy = proxy.basic_auth(user, pass);
        }
        Ok(reqwest::blocking::Client::builder()
            .proxy(proxy)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(6))
            .build()?)
    }
    /// TrackerInfo.metadata.mitm: a connection mihomo lists from loopback is
    /// a decrypted one when the MITM proxy dialled it (`proxy::Link`).
    fn mitm_link(&self, metadata: &Value, start: chrono::DateTime<chrono::Utc>) -> Option<crate::mitm::proxy::Link> {
        let proxy = self.mitm.as_ref()?;
        let source: std::net::IpAddr = metadata["sourceIP"].as_str()?.parse().ok()?;
        if !source.is_loopback() {
            return None;
        }
        let port = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok()).and_then(|p| u16::try_from(p).ok());
        let host = match metadata["host"].as_str() {
            Some(host) if !host.is_empty() => host,
            _ => metadata["destinationIP"].as_str()?,
        };
        proxy.link(port(&metadata["sourcePort"])?, host, port(&metadata["destinationPort"])?, start)
    }
    /// mitmExchanges(connectionId) for each decrypted connection the log holds.
    fn connection_exchanges(&self) -> std::collections::HashMap<String, crate::mitm::MitmExchangeList> {
        let mut lists = std::collections::HashMap::new();
        self.connection_mitm_unsettled.set(false);
        let Some(feed) = self.mitm_feed() else { return lists };
        let decrypted: Vec<_> = self.connection_log.iter().filter(|t| t.metadata["mitm"].as_bool() == Some(true)).collect();
        if decrypted.is_empty() {
            return lists;
        }
        let (summaries, capturing, since) = feed.list();
        let mut unsettled = false;
        for tracker in decrypted {
            let exchanges: Vec<_> = if self.core_mitm.is_some() {
                let id = tracker.id.parse::<u64>().ok();
                summaries.iter().filter(|e| id.is_some() && e.connection_id == id).cloned().collect()
            } else {
                self.mitm_link(&tracker.metadata, tracker.start)
                    .and_then(|l| l.exchange)
                    .and_then(|id| summaries.iter().find(|e| e.id == id).cloned())
                    .into_iter()
                    .collect()
            };
            let closed = !tracker.is_active();
            unsettled |= !closed || exchanges.iter().any(|e| e.pending);
            lists.insert(
                tracker.id.clone(),
                crate::mitm::MitmExchangeList { capturing, since: since.clone(), exchanges, closed },
            );
        }
        self.connection_mitm_unsettled.set(unsettled);
        lists
    }
    /// CaptureOverview's inputs, gathered on the requests page when the
    /// connections, the DNS queries or the captured HTTP have moved.
    fn capture_overview(&self, connected: bool) -> Option<std::sync::Arc<crate::capture_overview::Overview>> {
        if !matches!(self.page, 3 | 15 | 16) {
            return None;
        }
        let enabled = self.settings.mitm.enable && self.settings.mitm.capture;
        let key = (self.connection_log.revision(), self.history.dns_revision, self.mitm_revision, self.history.request_total, connected, enabled);
        if self.capture_overview_sent.get() == Some(key) {
            return None;
        }
        self.capture_overview_sent.set(Some(key));
        // httpCapturing with a feed that reads: the proxy is up to read from.
        let captured = enabled.then(|| self.mitm_feed().map(|feed| feed.summaries())).flatten();
        Some(std::sync::Arc::new(crate::capture_overview::Overview {
            connected,
            count: self.history.request_total,
            logged: self.connection_log.len(),
            active: self.connection_log.active_count(),
            failures: self.connection_log.failed_count(),
            enabled,
            http: captured.as_deref().map(crate::capture_overview::http_quality),
            rewritten: captured.as_deref().map_or(0, |c| c.iter().filter(|e| e.rewritten).count()),
            dns: self.history.dns_quality(),
            recent: crate::capture_overview::Recent::of(self.connection_log.iter().rev()),
        }))
    }

    /// tracker_timeline.dart / TrackerPathSection: the DNS queries the
    /// connections' addresses came from and each chain hop's type and delay.
    fn connection_context(&self) -> crate::connection_log::Context {
        let mut ids: Vec<u64> = Vec::new();
        let mut names: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
        for tracker in self.connection_log.iter() {
            ids.extend(tracker.dns_queries.iter().copied());
            for (i, name) in tracker.chains.iter().enumerate() {
                names.entry(name.clone()).or_insert_with(|| tracker.chains.get(i + 1).cloned());
            }
        }
        ids.sort_unstable();
        ids.dedup();
        let all = &self.proxies["proxies"];
        let hops = names
            .into_iter()
            .map(|(name, picker)| {
                let proxy = &all[name.as_str()];
                let group = proxy["all"].is_array();
                let delay = if group {
                    None
                } else {
                    picker.and_then(|g| self.delays.delay(all, &name, &g, false).0).filter(|d| *d > 0)
                };
                let hop = crate::connection_log::Hop { group, kind: proxy["type"].as_str().unwrap_or("").to_string(), delay };
                (name, hop)
            })
            .collect();
        // OwnPackageIcon: the app's icon by its executable, cached under the
        // data directory as upstream's app_icon_file does.
        let mut icons = std::collections::HashMap::new();
        for tracker in self.connection_log.iter() {
            let path = tracker.metadata["processPath"].as_str().unwrap_or("");
            if let Some(file) = self.app_icon(path) {
                icons.insert(path.to_string(), file);
            }
        }
        // _standingRuleIndex: the index only while the rule there is the one
        // that routed the connection.
        let rules = self.rules["rules"].as_array();
        let standing = self
            .connection_log
            .iter()
            .filter(|t| {
                t.rule_index.and_then(|i| rules?.get(usize::try_from(i).ok()?)).is_some_and(|r| {
                    r["type"].as_str() == Some(t.rule.as_str()) && r["payload"].as_str().unwrap_or("") == t.rule_payload
                })
            })
            .map(|t| t.id.clone())
            .collect();
        crate::connection_log::Context {
            dns: self.history.dns_links(&ids).into_iter().map(|d| (d.id, d)).collect(),
            hops,
            icons,
            standing,
            mitm: self.connection_exchanges(),
            hostname: self.settings.mitm.enable.then(|| self.settings.mitm.hostname.clone()),
        }
    }
    fn groups(&self) -> Vec<String> {
        crate::proxies::groups(
            &self.proxies["proxies"],
            self.configs["mode"].as_str().unwrap_or("rule"),
            &self.group_order,
        )
    }
    fn push_log(&mut self, line: String) {
        if self.logs.len() >= crate::logs::LIMIT {
            self.logs.pop_front();
        }
        self.log_sequence = self.log_sequence.wrapping_add(1);
        self.logs
            .push_back(crate::logs::Entry::new(self.log_sequence, &line));
    }
    fn drain_logs(&mut self) -> bool {
        let mut lines: Vec<_> = self
            .log_rx
            .as_ref()
            .map(|rx| rx.try_iter().take(256).collect())
            .unwrap_or_default();
        if !self.settings.open_logs {
            if let Some(core) = &self.native {
                core.take_logs();
            }
            return false;
        }
        if let Some(core) = &self.native {
            let core_lines = core.take_logs();
            if let Some(error) = core_lines.iter().find_map(|l| l.strip_prefix("[error] ")) {
                self.core_banner(error.to_owned());
            }
            lines.extend(core_lines);
        }
        let changed = !lines.is_empty();
        for line in lines {
            self.push_log(line);
        }
        changed
    }
    fn drain_events(&mut self) -> bool {
        let mut changed = false;
        let mut loops = Vec::new();
        let mut notices = Vec::new();
        if self.native.is_none() && self.geo_updates.clear() {
            self.emit_due = true;
        }
        // core_manager.dart: leaving the connected state closes every open one.
        if self.api.is_none() && self.connection_log.active_count() > 0 {
            changed |= self.connection_log.close_all(chrono::Utc::now());
        }
        if let Some(core) = &self.native {
            if let Some(route) = core.take_route() {
                self.probes.route_changed(&route);
            }
            for data in core.take_delays() {
                changed |= self.delays.remote(&data);
            }
        }
        if let Some(rx) = &self.event_rx {
            for mut event in rx.try_iter().take(2048) {
                if event.kind == "geoUpdate" {
                    self.emit_due = true;
                    match self.geo_updates.handle(&event.data) {
                        crate::resources::Outcome::Silent => {}
                        crate::resources::Outcome::Done(text) => self.notices.info(text),
                        crate::resources::Outcome::Failed(failure) => {
                            if let Some(batch) = &mut self.resource_batch {
                                batch.1.push(failure);
                            } else {
                                self.notices.failures(vec![failure]);
                            }
                        }
                    }
                    continue;
                }
                if event.kind == "mitmModule" {
                    self.module_status_due = true;
                    continue;
                }
                if event.kind == "scriptNotification" {
                    notices.push(std::mem::take(&mut event.data));
                    continue;
                }
                if event.kind == "dialerLoop" {
                    loops.extend(event.data.as_str().map(str::to_owned));
                    continue;
                }
                if event.kind == "request" {
                    let start = event.data["start"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
                    if start.is_some_and(|s| self.mitm_link(&event.data["metadata"], s.with_timezone(&chrono::Utc)).is_some()) {
                        event.data["metadata"]["mitm"] = true.into();
                    }
                }
                changed |= if event.kind == "delay" {
                    self.delays.remote(&event.data)
                } else {
                    let logged = self.connection_log.event(&event.kind, &event.data, chrono::Utc::now());
                    self.history.event(&event.kind, &event.data) | logged
                };
            }
        }
        for notice in notices {
            self.script_banner(&notice, crate::platform::window_in_front());
        }
        for name in loops {
            self.core_banner(format!("经 {name} 拨号会绕回使用它的代理，连接已中止"));
        }
        changed
    }
    /// core_manager.dart _onScriptNotification: a script's `$notification`,
    /// told only while the window is in front, at most one a second.
    fn script_banner(&mut self, notice: &Value, in_front: bool) {
        let text = ["title", "subtitle", "body"].iter().filter_map(|k| notice[*k].as_str().filter(|s| !s.is_empty())).collect::<Vec<_>>().join("\n");
        if text.is_empty() || !in_front || self.script_notice.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let text = format!("脚本 {}\n{text}", notice["script"].as_str().unwrap_or_default());
        match notice["url"].as_str().filter(|u| url::Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))) {
            Some(link) => self.notices.offer(crate::banners::Level::Info, text, format!("{}{link}", crate::banners::LINK)),
            None => self.notices.info(text),
        }
        self.script_notice = Some(Instant::now());
        self.emit_due = true;
    }
    /// core_manager.dart onLog / onDialerLoop: an error of the core's shows
    /// at most every three seconds.
    fn core_banner(&mut self, text: String) {
        if self.core_notice.is_some_and(|at| at.elapsed() < Duration::from_secs(3)) {
            return;
        }
        self.notices.error(text);
        self.core_notice = Some(Instant::now());
        self.emit_due = true;
    }
    fn stop_logs(&mut self) {
        self.log_stop.store(true, Ordering::Relaxed);
        self.log_rx = None;
        if self.native_log_running {
            if let Some(core) = &self.native {
                let _ = core.call("log.stop", Value::Null);
                core.take_logs();
            }
            self.native_log_running = false;
        }
    }
    fn sync_logs(&mut self) {
        if !self.settings.open_logs || self.api.is_none() {
            self.stop_logs();
            return;
        }
        if let Some(core) = &self.native {
            if !self.native_log_running {
                match core.call("log.start", Value::Null) {
                    Ok(_) => self.native_log_running = true,
                    Err(error) => self.push_log(format!("[客户端] 启动日志订阅失败：{error}")),
                }
            }
            return;
        }
        if self.log_rx.is_some() {
            return;
        }
        let api = self.api.clone().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        self.log_stop = stop.clone();
        let (tx, rx) = mpsc::sync_channel(256);
        self.log_rx = Some(rx);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match api.logs() {
                    Ok(response) => {
                        let mut reader = BufReader::new(response);
                        while !stop.load(Ordering::Relaxed) {
                            // Cap individual frames even if the core sends a malformed/unbounded line.
                            let mut buffer = Vec::new();
                            use std::io::Read;
                            match reader
                                .by_ref()
                                .take(16 * 1024 + 1)
                                .read_until(b'\n', &mut buffer)
                            {
                                Ok(0) | Err(_) => break,
                                Ok(n) if n > 16 * 1024 => break,
                                Ok(_) => {
                                    if let Ok(value) = serde_json::from_slice::<Value>(&buffer) {
                                        let line = format!(
                                            "[{}] {}",
                                            value["type"].as_str().unwrap_or("info"),
                                            value["payload"].as_str().unwrap_or("")
                                        );
                                        let _ = tx.try_send(line.chars().take(2048).collect());
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => {}
                }
                // Also back off after EOF: a finite/failed HTTP stream must not spin.
                for _ in 0..10 {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
    }
    fn displayed_group(&self) -> String {
        if !(self.page == 1 || self.proxy_picker) || self.search.trim().is_empty() {
            return self.group.clone();
        }
        let groups = self.groups();
        let mut cache = self.proxy_search.borrow_mut();
        let hits = cache.filter(&self.proxies["proxies"], &groups, &self.search);
        crate::proxies::displayed_group(&self.group, &groups, hits).to_owned()
    }

    fn emit(&self, tx: &SyncSender<Snapshot>, busy: bool) {
        let profiles = self.store.profiles().unwrap_or_default();
        let custom = profiles
            .iter()
            .any(|p| p.id == self.settings.active_profile && p.custom);
        let all = &self.proxies["proxies"];
        let group_names = self.groups();
        self.icons.want(
            &self.store.dir,
            group_names.iter().filter_map(|name| all[name]["icon"].as_str()),
            self.local_proxy(),
        );
        let group_summary = crate::dashboard::group_summary(group_names.clone(), all, &self.delays);
        let group_timeouts = group_summary.iter().filter(|group| group.timed_out).count();
        // Search is local to the page/picker. Keep the unfiltered names for
        // navigation and dashboard, and never persist the temporary fallback.
        let browsing = self.page == 1 || self.proxy_picker;
        let mut cache = self.proxy_search.borrow_mut();
        let hits = cache.filter(all, &group_names, if browsing { &self.search } else { "" });
        let visible = |name: &str| hits.is_none_or(|groups| groups.contains_key(name));
        let positions = |name: &str| hits.and_then(|groups| groups.get(name)).map(Vec::as_slice);
        let selected = crate::proxies::displayed_group(&self.group, &group_names, hits);
        let nodes = if browsing && !selected.is_empty() {
            crate::proxies::nodes_with_context(
                all,
                selected,
                &self.settings,
                positions(selected),
                &self.delays,
                self.selections.value(selected),
                self.forced_picks.get(selected).map(String::as_str),
                custom,
            )
        } else {
            Vec::new()
        };
        let active = profiles.iter().find(|p| p.id == self.settings.active_profile).map(|p| crate::dashboard_cards::ActiveProfile {
            id: p.id.clone(),
            name: p.name.clone(),
            remote: p.remote(),
            custom: p.custom,
            updated: p.last_update,
            subscription: p.subscription.clone(),
            script: self
                .settings
                .config_resources
                .scripts
                .iter()
                .find(|s| s.id == p.extension.script_id)
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            updating: !self.updates.state(&p.id).is_empty(),
            switchable: profiles.len() > 1,
        });
        let active_profile = profiles
            .iter()
            .find(|p| p.id == self.settings.active_profile)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "未选择配置".into());
        let profiles = profiles
            .into_iter()
            .map(|p| {
                let remote = p.remote();
                let detail = if remote {
                    url::Url::parse(&p.source)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_else(|| "订阅配置".into())
                } else {
                    "本地配置".into()
                };
                let last = p
                    .last_update
                    .map(|time| {
                        let age = crate::subscriptions::unix_now().saturating_sub(time);
                        if age < 60 {
                            "刚刚".into()
                        } else if age < 3600 {
                            format!("{} 分钟前", age / 60)
                        } else if age < 86400 {
                            format!("{} 小时前", age / 3600)
                        } else {
                            format!("{} 天前", age / 86400)
                        }
                    })
                    .unwrap_or_else(|| "—".into());
                let state = self.updates.state(&p.id);
                let error = self.update_errors.get(&p.id).cloned().unwrap_or_default();
                let quota = p
                    .subscription
                    .as_ref()
                    .map(|s| {
                        let traffic = if s.total > 0 {
                            format!(
                                "{} / {}",
                                bytes(s.upload.saturating_add(s.download)),
                                bytes(s.total)
                            )
                        } else {
                            "".into()
                        };
                        let expiry = if s.expire == 0 {
                            "".into()
                        } else if s.expire <= crate::subscriptions::unix_now() {
                            "已到期".into()
                        } else {
                            format!(
                                "剩余 {} 天",
                                (s.expire - crate::subscriptions::unix_now()).div_ceil(86400)
                            )
                        };
                        [traffic, expiry]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    })
                    .unwrap_or_default();
                crate::ProfileRow {
                    trust: p.trust_inbounds,
                    age_key: p.age_secret_key.clone().into(),
                    custom: p.custom,
                    id: p.id.clone().into(),
                    subtitle: p
                        .subscription
                        .as_ref()
                        .filter(|i| remote && i.total > 0)
                        .map(|i| {
                            format!(
                                "{} / {}",
                                bytes(i.upload.saturating_add(i.download)),
                                bytes(i.total)
                            )
                        })
                        .unwrap_or_else(|| {
                            if remote {
                                "远程".into()
                            } else {
                                "本地".into()
                            }
                        })
                        .into(),
                    expiry: p
                        .subscription
                        .as_ref()
                        .filter(|i| remote && i.expire > 0)
                        .map(|i| crate::dashboard::date(i.expire))
                        .unwrap_or_default()
                        .into(),
                    expired: p.subscription.as_ref().is_some_and(|i| {
                        remote && i.expire > 0 && i.expire <= crate::subscriptions::unix_now()
                    }),
                    name: p.name.into(),
                    source: p.source.into(),
                    detail: detail.into(),
                    last: last.into(),
                    quota: quota.into(),
                    active: p.id == self.settings.active_profile,
                    remote,
                    auto_update: p.auto_update,
                    interval: p.update_minutes.to_string().into(),
                    updating: !state.is_empty(),
                    state: if !state.is_empty() {
                        state.into()
                    } else {
                        error.into()
                    },
                }
            })
            .collect();
        let records = if self.page == 3 || self.page == 0 {
            self.connections["connections"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    let m = &c["metadata"];
                    let host = m["host"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| m["destinationIP"].as_str().unwrap_or("unknown"));
                    let title = format!(
                        "{}:{}",
                        host,
                        m["destinationPort"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| m["destinationPort"].to_string())
                    );
                    let chains = c["chains"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" → ")
                        })
                        .unwrap_or_default();
                    let detail = format!(
                        "{} · {} · {} · {}",
                        m["network"].as_str().unwrap_or(""),
                        m["process"].as_str().unwrap_or(""),
                        c["rule"].as_str().unwrap_or(""),
                        chains
                    );
                    if !format!("{title} {detail}")
                        .to_lowercase()
                        .contains(&self.search)
                    {
                        return None;
                    }
                    Some(ItemRow {
                        id: c["id"].as_str().unwrap_or("").into(),
                        title: title.into(),
                        detail: detail.into(),
                        tail: format!(
                            "↓ {}  ↑ {}",
                            bytes(c["download"].as_u64().unwrap_or(0)),
                            bytes(c["upload"].as_u64().unwrap_or(0))
                        )
                        .into(),
                    })
                })
                .take(if self.page == 0 { 10 } else { 300 })
                .collect()
        } else if self.page == 4 {
            self.rules["rules"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r.to_string().to_lowercase().contains(&self.search))
                .take(1000)
                .map(|r| ItemRow {
                    id: "".into(),
                    title: r["payload"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("MATCH")
                        .into(),
                    detail: r["type"].as_str().unwrap_or("").into(),
                    tail: r["proxy"].as_str().unwrap_or("").into(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let max = self.bars.iter().copied().max().unwrap_or(1).max(1024) as f32;
        let connected = self.connected;
        let total = if connected && (self.native.is_some() || self.settings.only_statistics_proxy) {
            self.traffic_total
                .map(|[up, down]| bytes(up.saturating_add(down)))
                .unwrap_or_else(|| "统计不可用".into())
        } else if connected {
            bytes(
                self.connections["uploadTotal"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_add(self.connections["downloadTotal"].as_u64().unwrap_or(0)),
            )
        } else {
            "—".into()
        };
        let count = if connected {
            self.connections["connections"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0)
                .to_string()
        } else {
            "—".into()
        };
        let snapshot = Snapshot {
            tailnet: self.tailnet_view(),
            usage: self.usage_view.clone(),
            usage_recent: self.usage_recent.clone(),
            on_demand: self.on_demand.clone(),
            mitm_modules: self.mitm_modules.view(),
            configuration_view: self.configuration_view,
            configuration_custom_section: self.configuration_custom_section.clone(),
            configuration_custom_rows: self.configuration_custom_rows.clone(),
            configuration_custom_token: self.configuration_custom_token.clone(),
            configuration_custom_overview: self.configuration_custom_overview.clone(),
            configuration_delete_revision: self.configuration_delete_revision,
            configuration_delete: self.configuration_delete.clone(),
            custom_import_revision: self.custom_import_revision,
            custom_import_prompt: self.custom_import_prompt.clone(),
            custom_import_busy: self.custom_import_download.is_some(),
            configuration_taken_names: self.configuration_taken_names.clone(),
            configuration_group_context: self.configuration_group_context.clone(),
            proxy_core_revision: self.proxy_core_revision,
            proxy_core_reply: self.proxy_core_reply.clone(),
            script_updating: self.resource_downloads.ids(),
            rule_set_rows: self.rule_set_rows(),
            rule_set_updating: self.rule_set_compiles.ids(),
            rule_set_reply_revision: self.rule_set_reply_revision,
            rule_set_reply: self.rule_set_reply.clone(),
            configuration_profile: self.store.profiles().ok().and_then(|list| {
                list.into_iter()
                    .find(|p| p.id == self.configuration_profile_id)
            }),
            configuration_targets: self.configuration_targets.clone(),
            configuration_exits: self.configuration_exits.clone(),
            configuration_open: self.configuration_open,
            configuration_saved: self.configuration_saved,
            document_file_load: self.document_file_load,
            document_edit_id: self.document_edit_id.clone(),
            file_saved: self.file_saved,
            file_staged: self.file_staged,
            clipboard_revision: self.clipboard_revision,
            clipboard_text: self.clipboard_text.clone(),
            importing: self.updates.importing(),
            profile_saved: self.profile_saved,
            age_request_revision: self.age_request_revision,
            age_request_id: self.age_request.as_ref().map(|p| p.id.clone()).unwrap_or_default(),
            age_request_name: self
                .age_request
                .as_ref()
                .map(|p| {
                    if !p.name.trim().is_empty() {
                        p.name.clone()
                    } else {
                        // Never show a full subscription URL, which may carry a token.
                        url::Url::parse(&p.source)
                            .ok()
                            .and_then(|u| u.host_str().map(str::to_owned))
                            .unwrap_or_else(|| "新配置".into())
                    }
                })
                .unwrap_or_default(),
            document_revision: self.document_revision,
            document_title: self.document_title.clone(),
            document: self.document.clone(),
            locate_nonce: self.locate_nonce,
            dashboard_live: if self.page == 0 {
                crate::dashboard::live(&self.connections)
            } else {
                Vec::new()
            },
            dashboard_recent: if self.page == 0 {
                self.history.dashboard_rows(false, 1000, "", "全部")
            } else {
                Vec::new()
            },
            dashboard_dns: if matches!(self.page, 0 | 16) {
                self.history.dashboard_rows(
                    true,
                    1000,
                    if self.page == 16 { &self.search } else { "" },
                    if self.page == 16 {
                        &self.history_filter
                    } else {
                        "全部"
                    },
                )
            } else {
                Vec::new()
            },
            request_page: self.page,
            dns_queries: if self.page == 16 && self.dns_sent.get() != Some(self.history.dns_revision) {
                self.dns_sent.set(Some(self.history.dns_revision));
                Some(std::sync::Arc::new(self.history.dns_queries()))
            } else {
                None
            },
            connection_log: if matches!(self.page, 3 | 15 | 16) && self.connection_log_sent.get() != Some((self.page == 16, self.connection_log.revision())) {
                self.connection_log_sent.set(Some((self.page == 16, self.connection_log.revision())));
                Some(std::sync::Arc::new(self.connection_log.iter().cloned().collect()))
            } else {
                None
            },
            active_connections: self.connection_log.active_count(),
            connection_context: if matches!(self.page, 3 | 15 | 16) && self.connection_context_sent.get() != Some((self.page == 16, self.connection_log.revision(), self.mitm_revision)) {
                self.connection_context_sent.set(Some((self.page == 16, self.connection_log.revision(), self.mitm_revision)));
                Some(std::sync::Arc::new(self.connection_context()))
            } else {
                None
            },
            capture_overview: self.capture_overview(connected),
            proxy_picker: self.proxy_picker,
            request_records: if self.page == 3 {
                self.rates.records(&self.connections)
            } else if self.page == 15 {
                self.history.request_records()
            } else {
                Vec::new()
            },
            icon_revision: self.icons.revision.load(std::sync::atomic::Ordering::Relaxed),
            icon_sets: self.icon_sets.clone(),
            icon_sets_revision: self.icon_sets_revision,
            icon_set_updating: self.icon_set_jobs.ids(),
            proxy_groups: if browsing {
                group_names.iter().filter(|name| visible(name)).cloned()
                    .map(|name| {
                        let kind = all[&name]["type"].as_str().unwrap_or("").to_owned();
                        let expanded = self.unfolded.contains(&name);
                        crate::proxies::Group {
                            icon: all[&name]["icon"].as_str().unwrap_or("").to_owned(),
                            initial: name
                                .chars()
                                .find(|c| c.is_alphanumeric())
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "·".into()),
                            now: (if crate::proxies::computed(&kind) {
                                None
                            } else {
                                self.selections.value(&name)
                            })
                            .unwrap_or_else(|| all[&name]["now"].as_str().unwrap_or("—"))
                            .into(),
                            count: positions(&name).map_or_else(
                                || all[&name]["all"].as_array().map_or(0, Vec::len),
                                |matches| matches.len(),
                            ) as i32,
                            selectable: crate::proxies::selectable(&kind),
                            kind,
                            expanded,
                            nodes: if expanded {
                                crate::proxies::nodes_with_context(
                                    all,
                                    &name,
                                    &self.settings,
                                    positions(&name),
                                    &self.delays,
                                    self.selections.value(&name),
                                    self.forced_picks.get(&name).map(String::as_str),
                                    custom,
                                )
                            } else {
                                Vec::new()
                            },
                            name,
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            },
            history_rows: if matches!(self.page, 15 | 16) {
                self.history
                    .rows(self.page == 16, &self.search, &self.history_filter)
            } else {
                Vec::new()
            },
            history_detail: self.history_detail.clone(),
            request_total: self.history.request_total,
            dns_total: self.history.dns_total,
            event_source: self.native.is_some(),
            events_dropped: self.native.as_ref().map(|c| c.dropped()).unwrap_or(0),
            general: {
                let mut config = self.configs.clone();
                if !config.is_object() {
                    config = json!({});
                }
                if let Ok(text) = crate::tools::overrides(&self.store) {
                    if let Ok(yaml) = crate::tools::parse_overrides(&text) {
                        if let Ok(patch) = serde_json::to_value(yaml) {
                            if let Some(map) = patch.as_object() {
                                for (key, value) in map {
                                    config[key] = value.clone();
                                }
                            }
                        }
                    }
                }
                config
            },
            override_text: crate::tools::overrides(&self.store).unwrap_or_default(),
            dav_connected: match self.dav_ping.lock().map(|p| p.1).unwrap_or(None) {
                None => -1,
                Some(false) => 0,
                Some(true) => 1,
            },
            backup_alert: self.backup_alert.clone(),
            update: self.update.lock().map(|u| u.clone()).unwrap_or_default(),
            resources: if self.page == 12 { self.resource_rows().unwrap_or_default() } else { Vec::new() },
            error_message: self.error_message.clone(),
            settings_revision: self.settings_revision,
            settings: self.settings.clone(),
            mitm_status: self.mitm_status.clone(),
            mitm_address: self
                .mitm
                .as_ref()
                .map(|proxy| proxy.address().port())
                // The core decrypts on its own mixed port.
                .or_else(|| self.settings.managed_port.filter(|_| self.core_mitm.is_some()))
                .map(|port| format!("127.0.0.1:{port}"))
                .unwrap_or_default(),
            mitm_fingerprint: self.mitm_certificate.as_ref().map(|c| c.fingerprint.clone()).unwrap_or_default(),
            mitm_subject: self.mitm_certificate.as_ref().map(|c| c.subject.clone()).unwrap_or_default(),
            mitm_capture_no_host: self.capture_has_no_host(),
            mitm_capture_footer: if self.settings.mitm.enable && self.settings.mitm.capture && self.capture_has_no_host() {
                "未列出任何主机，不会记录内容。请在 MITM 的“主机名”中添加。".into()
            } else {
                "记录“主机名”中列出的主机的请求，在交换记录中查看。记录只保存在内存中。".into()
            },
            mitm_capture_limit_desc: format!(
                "达到此条数或占满 {} 内存后，先丢弃最早的记录。每段内容只保留前 {}。",
                crate::api::bytes(crate::mitm::capture_bytes(crate::mitm::Platform::Desktop)),
                crate::api::bytes(crate::mitm::max_body_size(crate::mitm::Platform::Desktop))
            ),
            mitm_not_after: self.mitm_certificate.as_ref().map(|c| c.not_after.chars().take(10).collect()).unwrap_or_default(),
            mitm_ca_path: self.store.dir.join("mitm/ca.pem").display().to_string(),
            mitm_trusted: self.mitm_trusted,
            mitm_rows: self.mitm_rows.clone(),
            http_exchanges: if self.page == 24 && self.http_sent.get() != Some(self.mitm_revision) {
                self.http_sent.set(Some(self.mitm_revision));
                Some(std::sync::Arc::new(self.mitm_feed().map(|feed| feed.summaries()).unwrap_or_default()))
            } else {
                None
            },
            mitm_detail: self.mitm_detail.clone(),
            mitm_detail_connection: self.mitm_detail_connection(),
            module_exits: self.module_exits.clone(),
            mitm_by_core: self.mitm_by_core(),
            mitm_body_view: self.mitm_body_view.clone(),
            mitm_detail_id: self.mitm_detail_id.clone(),
            mitm_menu: self.mitm_menu.clone(),
            mitm_revision: self.mitm_revision,
            connected,
            busy,
            loading: self.loading,
            updating_all: !self.update_batch.0.is_empty(),
            resources_loading: [self.resource_downloads.importing(), self.rule_set_compiles.active(), self.icon_set_jobs.active()],
            owned_core: self.child.is_some(),
            core_starting: self.core_starting,
            core_stop_reason: if self.connected { String::new() } else { self.core_stop_reason.clone() },
            notices: self.notices.latest(),
            #[cfg(test)]
            done: self.done,
            version: self.version.clone(),
            mode: self.configs["mode"].as_str().unwrap_or("rule").into(),
            tun: self.settings.network.tun_enable,
            tun_active: self.configs["tun"]["enable"].as_bool().unwrap_or(false),
            system_proxy: self.settings.network.system_proxy,
            download: self.down.clone(),
            upload: self.up.clone(),
            total,
            count,
            active_profile,
            bars: self.bars.iter().map(|b| *b as f32 / max).collect(),
            upload_bars: self.upload_bars.iter().map(|v| *v as f32).collect(),
            download_bars: self.download_bars.iter().map(|v| *v as f32).collect(),
            group_summary,
            group_timeouts,
            proxy_port: self.configs["mixed-port"]
                .as_u64()
                .filter(|p| *p > 0)
                .or_else(|| self.configs["port"].as_u64())
                .filter(|p| *p > 0)
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".into()),
            uptime: self
                .connected_since
                .map(|time| {
                    let s = time.elapsed().as_secs();
                    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
                })
                .unwrap_or_else(|| "00:00:00".into()),
            probes: self.probes.view(&self.settings.dashboard_view.service_order, &self.settings.dashboard_view.disabled_services),
            cards: crate::dashboard_cards::Cards { profile: active, stats: self.counter.stats.clone(), stats_failed: self.counter.failed },
            app_memory: if self.page == 0 { platform::memory() } else { 0 },
            core_memory: self.core_memory,
            memory_release: self.memory_release,
            memory_plot: self.memory_trending().then(|| self.memory_history.plot()).flatten(),
            memory_current: self.memory_history.current().unwrap_or(0),
            memory_span: self.memory_history.span().as_secs(),
            traffic_totals: self.traffic_total.unwrap_or_else(|| {
                // Only an unfiltered controller's own counters stand in.
                if self.native.is_some() || self.settings.only_statistics_proxy {
                    [0, 0]
                } else {
                    ["uploadTotal", "downloadTotal"].map(|k| self.connections[k].as_u64().unwrap_or(0))
                }
            }),
            traffic_peaks: [&self.upload_bars, &self.download_bars].map(|b| b.iter().copied().max().unwrap_or(0)),
            groups_ready: self.proxies["proxies"].is_object(),
            groups: group_names.clone(),
            selected_group: selected.to_owned(),
            group_testing: self.delays.testing_group(selected),
            nodes,
            profiles,
            records,
            #[cfg(test)]
            logs: self
                .logs
                .iter()
                .rev()
                .take(50)
                .map(crate::logs::Entry::diagnostic)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n"),
            log_entries: if self.page == 5 {
                self.logs.iter().cloned().collect()
            } else {
                Vec::new()
            },
            log_reset: self.log_reset,
        };
        let _ = tx.try_send(snapshot);
    }
}
#[cfg(test)]
#[path = "worker_mitm_sheet_tests.rs"]
mod mitm_sheet_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "loopback subscription download + worker responsiveness"]
    fn profile_edit_remains_responsive_during_download_and_keeps_latest_preferences() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let dir = std::env::temp_dir().join(format!(
            "flclash-worker-sub-test-{}",
            crate::subscriptions::unix_now()
        ));
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = format!("http://{}/sub", listener.local_addr().unwrap());
        let (accepted, waiting) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 512];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 8192 {
                let count = socket.read(&mut chunk).unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..count]);
            }
            accepted.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(5));
            let body = "proxies: []\nrules: [\"MATCH,DIRECT\"]\n";
            let response=format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Disposition: attachment; filename=server-name.yaml\r\nConnection: close\r\n\r\n{body}",body.len());
            socket.write_all(response.as_bytes()).unwrap();
            socket.shutdown(std::net::Shutdown::Write).unwrap();
            let mut tail = Vec::new();
            let _ = socket.read_to_end(&mut tail);
            eprintln!("worker subscription fixture completed");
        });
        let store = Store { dir: dir.clone() };
        store
            .commit_profile(
                &crate::store::Profile {
                    id: "1".into(),
                    name: "before".into(),
                    source: source.clone(),
                    auto_update: false,
                    ..Default::default()
                },
                b"proxies: []\n",
                None,
            )
            .unwrap();
        let (commands, receive) = mpsc::channel();
        let (publish, snapshots) = mpsc::sync_channel(8);
        let quit = Arc::new(AtomicBool::new(false));
        let stop = quit.clone();
        let home = dir.clone();
        let thread = std::thread::spawn(move || {
            run(
                Store { dir: home },
                Settings::default(),
                receive,
                publish,
                stop,
            )
        });
        let _ = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
        commands
            .send(Command::Profile("1".into(), "update".into()))
            .unwrap();
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let clock = Instant::now();
        commands
            .send(Command::SaveProfile(
                "1".into(),
                "edited during download".into(),
                source,
                false,
                "60".into(),
                String::new(),
                None,
                None,
            ))
            .unwrap();
        let mut acknowledged = false;
        while clock.elapsed() < Duration::from_secs(3) {
            if let Ok(s) = snapshots.recv_timeout(Duration::from_millis(200)) {
                if s.profile_saved > 0 {
                    acknowledged = !s.busy;
                    break;
                }
            }
        }
        let edit_time = clock.elapsed();
        let _ = release.send(());
        let deadline = Instant::now();
        let mut finished = false;
        let mut last_error = String::new();
        while deadline.elapsed() < Duration::from_secs(10) {
            if let Ok(snapshot) = snapshots.recv_timeout(Duration::from_millis(200)) {
                last_error = snapshot.error_message;
            }
            if store.profiles().unwrap()[0].last_update.is_some() {
                finished = true;
                break;
            }
        }
        commands.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        server.join().unwrap();
        let restored = store.profiles().unwrap().remove(0);
        assert_eq!(
            dir.canonicalize().unwrap().parent().unwrap(),
            std::env::temp_dir().canonicalize().unwrap()
        );
        std::fs::remove_dir_all(dir).unwrap();
        assert!(
            acknowledged && edit_time < Duration::from_secs(2),
            "editing blocked by background download"
        );
        assert!(
            finished,
            "subscription did not finish validation and commit: {last_error}"
        );
        assert_eq!(restored.name, "edited during download");
        assert!(!restored.auto_update);
        assert_eq!(restored.update_minutes, 60);
    }

    /// v0.9.6 saveContent: a file saved while its subscription downloads
    /// keeps its content; the late download is dropped, not committed.
    #[test]
    #[ignore = "loopback subscription download held while the file is saved"]
    fn a_file_saved_during_a_download_is_not_replaced_by_it() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let dir = std::env::temp_dir().join(format!("flclash-worker-supersede-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source = format!("http://{}/sub", listener.local_addr().unwrap());
        let (accepted, waiting) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 512];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 8192 {
                let count = socket.read(&mut chunk).unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..count]);
            }
            accepted.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(5));
            let body = "proxies: []\nrules: [\"MATCH,DIRECT\"]\n";
            let response = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = socket.write_all(response.as_bytes());
        });
        let store = Store { dir: dir.clone() };
        let profile = crate::store::Profile { id: "1".into(), name: "sub".into(), source, auto_update: false, ..Default::default() };
        store.commit_profile(&profile, b"proxies: []\n", None).unwrap();
        let (commands, receive) = mpsc::channel();
        let (publish, snapshots) = mpsc::sync_channel(8);
        let quit = Arc::new(AtomicBool::new(false));
        let home = dir.clone();
        let stop = quit.clone();
        let thread = std::thread::spawn(move || run(Store { dir: home }, Settings::default(), receive, publish, stop));
        let _ = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
        commands.send(Command::Profile("1".into(), "edit-file".into())).unwrap();
        commands.send(Command::Profile("1".into(), "update".into())).unwrap();
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let saved = "proxies: []\nrules: [\"MATCH,REJECT\"]\n";
        commands.send(Command::SaveProfileFile("1".into(), saved.into())).unwrap();
        let clock = Instant::now();
        let mut error = String::new();
        loop {
            let s = snapshots.recv_timeout(Duration::from_secs(5)).unwrap();
            if s.file_saved > 0 || !s.error_message.is_empty() {
                error = s.error_message;
                break;
            }
            assert!(clock.elapsed() < Duration::from_secs(10), "the save never ended");
        }
        let _ = release.send(());
        server.join().unwrap();
        // The download ends; give the worker time to take it.
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_secs(2) {
            let _ = snapshots.recv_timeout(Duration::from_millis(200));
        }
        commands.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        let content = crate::profile_ops::raw(&store, "1").unwrap();
        let restored = store.profiles().unwrap().remove(0);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(error.is_empty(), "{error}");
        assert_eq!(String::from_utf8(content).unwrap(), saved);
        assert!(restored.last_update.is_none(), "the late download was committed");
    }

    #[test]
    #[ignore = "isolated unused loopback controller; must not launch a core"]
    fn auto_run_disabled_keeps_client_idle() {
        let fixture = crate::profile_ops::tests::Fixture::new();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let (send, receive) = mpsc::channel();
        let (publish, snapshots) = mpsc::sync_channel(8);
        let home = fixture.0.dir.clone();
        let thread = std::thread::spawn(move || {
            run(
                Store { dir: home },
                Settings {
                    active_profile: "1".into(),
                    auto_run: Some(false),
                    endpoint,
                    managed_port: Some(17890),
                    ..Default::default()
                },
                receive,
                publish,
                Arc::new(AtomicBool::new(false)),
            )
        });
        let s = snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(!s.connected && !s.owned_core);
        assert!(s.error_message.is_empty());
        send.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
    }

    #[test]
    #[ignore = "bundled core on isolated loopback ports; delete rollback and final shutdown"]
    fn deleting_active_profile_switches_first_and_stops_only_owned_last_core() {
        use crate::profile_ops::tests::Fixture;
        use std::net::TcpListener;
        let fixture = Fixture::new();
        let home = fixture.0.dir.clone();
        for id in ["1", "2"] {
            fixture
                .0
                .commit_profile(
                    &crate::store::Profile {
                        id: id.into(),
                        name: format!("fixture-{id}"),
                        auto_update: false,
                        current_group_name: if id == "1" { "pick" } else { "other" }.into(),
                        selected_map: std::collections::HashMap::from([("pick".into(), if id == "1" { "REJECT" } else { "DIRECT" }.into())]),
                        unfold_set: std::collections::HashSet::from(["pick".into()]),
                        ..Default::default()
                    },
                    format!(
                        "proxies: []\nproxy-groups:\n  - name: pick\n    type: select\n    proxies: [DIRECT, REJECT]\n  - name: other\n    type: select\n    proxies: [DIRECT, REJECT]\nrules: [\"MATCH,DIRECT\"]\nmode: {}\n",
                        if id == "1" { "rule" } else { "direct" }
                    )
                    .as_bytes(),
                    None,
                )
                .unwrap();
        }
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let settings = Settings {
            active_profile: "1".into(),
            auto_run: Some(true),
            endpoint: format!("http://{}", control.local_addr().unwrap()),
            managed_port: Some(proxy.local_addr().unwrap().port()),
            secret: "isolated-delete-test".into(),
            event_core: true,
            ..Default::default()
        };
        let cache = fixture.0.dir.join("profiles/providers/1");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("test-cache"), b"fixture").unwrap();
        fixture.0.save_settings(&settings).unwrap();
        drop(control);
        drop(proxy);
        let api = Api::new(&settings.endpoint, &settings.secret).unwrap();
        let (commands, receive) = mpsc::channel();
        let (publish, snapshots) = mpsc::sync_channel(16);
        let quit = Arc::new(AtomicBool::new(false));
        let stop = quit.clone();
        let thread =
            std::thread::spawn(move || run(Store { dir: home }, settings, receive, publish, stop));
        struct Session {
            commands: mpsc::Sender<Command>,
            quit: Arc<AtomicBool>,
            thread: Option<std::thread::JoinHandle<()>>,
        }
        impl Drop for Session {
            fn drop(&mut self) {
                self.quit.store(true, Ordering::Relaxed);
                let _ = self.commands.send(Command::Shutdown);
                if let Some(t) = self.thread.take() {
                    let _ = t.join();
                }
            }
        }
        let session = Session {
            commands,
            quit,
            thread: Some(thread),
        };
        let initial = snapshots.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(
            initial.connected && initial.owned_core,
            "{}",
            initial.error_message
        );
        assert_eq!(initial.selected_group, "pick");
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["pick"]["now"],
            "REJECT"
        );
        session
            .commands
            .send(Command::Tool(
                "group-choose".into(),
                vec!["pick".into(), "DIRECT".into()],
            ))
            .unwrap();
        let wait = |predicate: &dyn Fn(&Snapshot) -> bool| {
            let deadline = Instant::now();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
                assert!(s.error_message.is_empty(), "{}", s.error_message);
                if !s.busy && predicate(&s) {
                    break s;
                }
                assert!(deadline.elapsed() < Duration::from_secs(15));
            }
        };
        wait(&|_| fixture.0.profiles().unwrap()[0].selected_map["pick"] == "DIRECT");
        session
            .commands
            .send(Command::Tool("proxy-toggle".into(), vec!["other".into()]))
            .unwrap();
        wait(&|s| s.selected_group == "other");
        assert!(fixture.0.profiles().unwrap()[0]
            .unfold_set
            .contains("other"));
        session
            .commands
            .send(Command::Profile("2".into(), "apply".into()))
            .unwrap();
        wait(&|s| s.active_profile == "fixture-2");
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["pick"]["now"],
            "DIRECT"
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(fixture.0.dir.join("profiles.json"))
                .unwrap();
            session
                .commands
                .send(Command::Tool(
                    "group-choose".into(),
                    vec!["pick".into(), "REJECT".into()],
                ))
                .unwrap();
            let deadline = Instant::now();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(10)).unwrap();
                if !s.busy && !s.error_message.is_empty() {
                    break;
                }
                assert!(deadline.elapsed() < Duration::from_secs(15));
            }
            assert_eq!(
                api.get(&["proxies"]).unwrap()["proxies"]["pick"]["now"],
                "DIRECT"
            );
            assert_eq!(
                fixture.0.profiles().unwrap()[0].selected_map["pick"],
                "DIRECT"
            );
            drop(lock);
            session.commands.send(Command::ClearError).unwrap();
            wait(&|s| s.error_message.is_empty());
        }
        session
            .commands
            .send(Command::Profile("1".into(), "apply".into()))
            .unwrap();
        let restored = wait(&|s| s.active_profile == "fixture-1");
        assert_eq!(restored.selected_group, "other");
        assert_eq!(
            api.get(&["proxies"]).unwrap()["proxies"]["pick"]["now"],
            "DIRECT"
        );
        // A file lock forces failure after the candidate has been applied. Both disk and core must roll back.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(fixture.0.dir.join("profiles/1.yaml"))
                .unwrap();
            session
                .commands
                .send(Command::Profile("1".into(), "delete".into()))
                .unwrap();
            let deadline = Instant::now();
            let mut failed = false;
            while deadline.elapsed() < Duration::from_secs(10) {
                if let Ok(s) = snapshots.recv_timeout(Duration::from_millis(200)) {
                    if !s.busy && !s.error_message.is_empty() {
                        failed = true;
                        break;
                    }
                }
            }
            assert!(failed);
            assert_eq!(fixture.0.settings().unwrap().active_profile, "1");
            assert_eq!(api.get(&["configs"]).unwrap()["mode"], "rule");
            drop(lock);
        }
        session
            .commands
            .send(Command::Profile("1".into(), "delete".into()))
            .unwrap();
        let deadline = Instant::now();
        let mut switched = false;
        // The active profile is persisted before profile.clearEffect finishes.
        // Wait for the worker to publish completion before checking the cache.
        while deadline.elapsed() < Duration::from_secs(10) {
            if let Ok(s) = snapshots.recv_timeout(Duration::from_millis(200)) {
                if !s.busy && s.settings.active_profile == "2" && s.profile_saved != 0 {
                    switched = true;
                    break;
                }
            }
        }
        assert_eq!(fixture.0.settings().unwrap().active_profile, "2");
        assert!(switched);
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "direct");
        assert_eq!(fixture.0.profiles().unwrap().len(), 1);
        assert!(
            !cache.exists(),
            "original event-core clearEffect should remove the deleted profile cache"
        );
        session
            .commands
            .send(Command::Profile("2".into(), "delete".into()))
            .unwrap();
        let deadline = Instant::now();
        let mut stopped = false;
        while deadline.elapsed() < Duration::from_secs(10) {
            if let Ok(s) = snapshots.recv_timeout(Duration::from_millis(200)) {
                if s.profiles.is_empty() && !s.owned_core && !s.connected {
                    stopped = true;
                    break;
                }
            }
        }
        assert!(stopped);
        assert!(api.get(&["version"]).is_err());
        drop(session);
    }

    #[test]
    #[ignore = "isolated real core; YAML editing, validation, disk and runtime rollback"]
    fn profile_file_editor_validates_preserves_metadata_and_rolls_back_owned_core() {
        use crate::profile_ops::tests::Fixture;
        use std::net::TcpListener;
        let fixture = Fixture::new();
        let original = "# original comment\nproxies: []\nrules: ['MATCH,DIRECT']\nmode: rule\n";
        for id in ["1", "2"] {
            fixture
                .0
                .commit_profile(
                    &crate::store::Profile {
                        id: id.into(),
                        name: format!("fixture-{id}"),
                        auto_update: false,
                        last_update: Some(123),
                        ..Default::default()
                    },
                    original.as_bytes(),
                    None,
                )
                .unwrap();
        }
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let settings = Settings {
            active_profile: "1".into(),
            auto_run: Some(true),
            event_core: true,
            endpoint: format!("http://{}", control.local_addr().unwrap()),
            managed_port: Some(proxy.local_addr().unwrap().port()),
            secret: "isolated-edit-test".into(),
            ..Default::default()
        };
        let api = Api::new(&settings.endpoint, &settings.secret).unwrap();
        drop(control);
        drop(proxy);
        fixture.0.save_settings(&settings).unwrap();
        let (commands, rx) = mpsc::channel();
        let (tx, snapshots) = mpsc::sync_channel(32);
        let quit = Arc::new(AtomicBool::new(false));
        let stop = quit.clone();
        let home = fixture.0.dir.clone();
        let thread = std::thread::spawn(move || run(Store { dir: home }, settings, rx, tx, stop));
        struct Session {
            commands: mpsc::Sender<Command>,
            quit: Arc<AtomicBool>,
            thread: Option<std::thread::JoinHandle<()>>,
        }
        impl Drop for Session {
            fn drop(&mut self) {
                self.quit.store(true, Ordering::Relaxed);
                let _ = self.commands.send(Command::Shutdown);
                if let Some(t) = self.thread.take() {
                    let _ = t.join();
                }
            }
        }
        let session = Session {
            commands,
            quit,
            thread: Some(thread),
        };
        let wait = |predicate: &dyn Fn(&Snapshot) -> bool| {
            let started = Instant::now();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(20)).unwrap();
                if !s.busy && predicate(&s) {
                    return s;
                }
                assert!(started.elapsed() < Duration::from_secs(25));
            }
        };
        assert!(wait(&|s| s.connected).owned_core);
        // live_status_deck.dart: a forced restart of this client's core shows
        // it starting, then running again.
        session.commands.send(Command::Action("restart-core".into())).unwrap();
        let started = Instant::now();
        loop {
            let s = snapshots.recv_timeout(Duration::from_secs(20)).unwrap();
            if s.busy && s.core_starting {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(25), "restart must report starting");
        }
        let restarted = wait(&|s| s.connected && !s.core_starting);
        assert!(restarted.owned_core && restarted.error_message.is_empty(), "{}", restarted.error_message);
        session
            .commands
            .send(Command::Profile("1".into(), "edit-file".into()))
            .unwrap();
        let opened = wait(&|s| s.document_revision == 1);
        assert_eq!(&*opened.document, original);
        assert_eq!(opened.document_edit_id, "1");
        let selected = fixture.0.dir.join("selected.yaml");
        let uploaded = original.replace("mode: rule", "mode: global");
        std::fs::write(&selected, &uploaded).unwrap();
        session
            .commands
            .send(Command::LoadProfileFile(
                "1".into(),
                selected.to_string_lossy().into(),
            ))
            .unwrap();
        let loaded = wait(&|s| s.document_revision == 2);
        assert!(loaded.document_file_load);
        assert_eq!(&*loaded.document, &uploaded);
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            original.as_bytes()
        );
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "rule");
        std::fs::write(&selected, [0xff]).unwrap();
        session
            .commands
            .send(Command::LoadProfileFile(
                "1".into(),
                selected.to_string_lossy().into(),
            ))
            .unwrap();
        let rejected = wait(&|s| !s.error_message.is_empty());
        assert_eq!(rejected.document_revision, 2);
        assert_eq!(&*rejected.document, &uploaded);
        session.commands.send(Command::ClearError).unwrap();
        wait(&|s| s.error_message.is_empty());
        // validateProfile: an uploaded share-link list becomes a config draft.
        std::fs::write(
            &selected,
            "trojan://fixture@example.invalid:443?sni=example.invalid#Upload%20T
",
        )
        .unwrap();
        session
            .commands
            .send(Command::LoadProfileFile(
                "1".into(),
                selected.to_string_lossy().into(),
            ))
            .unwrap();
        let converted = wait(&|s| s.document_revision == 3);
        let draft: serde_yaml::Value = serde_yaml::from_str(&converted.document).unwrap();
        assert_eq!(draft["proxies"][0]["name"], "Upload T");
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            original.as_bytes()
        );
        // Preserve newer metadata independently of the loaded YAML document.
        fixture
            .0
            .configure_profile("1", "renamed", "", false, "1440")
            .unwrap();
        session
            .commands
            .send(Command::SaveProfileFile("1".into(), "proxies: [".into()))
            .unwrap();
        assert_eq!(wait(&|s| !s.error_message.is_empty()).file_saved, 0);
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            original.as_bytes()
        );
        session.commands.send(Command::ClearError).unwrap();
        wait(&|s| s.error_message.is_empty());
        session
            .commands
            .send(Command::SaveProfileFile(
                "1".into(),
                "proxies: []\nrules: ['MATCH,nonexistent-target']\n".into(),
            ))
            .unwrap();
        assert_eq!(wait(&|s| !s.error_message.is_empty()).file_saved, 0);
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "rule");
        session.commands.send(Command::ClearError).unwrap();
        wait(&|s| s.error_message.is_empty());
        let edited = original.replace("mode: rule", "mode: direct");
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(fixture.0.dir.join("profiles/1.yaml"))
                .unwrap();
            session
                .commands
                .send(Command::SaveProfileFile("1".into(), edited.clone()))
                .unwrap();
            assert_eq!(wait(&|s| !s.error_message.is_empty()).file_saved, 0);
            assert_eq!(api.get(&["configs"]).unwrap()["mode"], "rule");
            assert_eq!(
                crate::profile_ops::raw(&fixture.0, "1").unwrap(),
                original.as_bytes()
            );
            drop(lock);
            session.commands.send(Command::ClearError).unwrap();
            wait(&|s| s.error_message.is_empty());
        }
        session
            .commands
            .send(Command::SaveProfileFile("1".into(), edited.clone()))
            .unwrap();
        let saved = wait(&|s| s.file_saved == 1);
        assert!(saved.error_message.is_empty(), "{}", saved.error_message);
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "direct");
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            edited.as_bytes()
        );
        let profile = &fixture.0.profiles().unwrap()[0];
        assert_eq!(profile.name, "renamed");
        assert_eq!(profile.last_update, Some(123));
        // Inactive edits never switch or reload the active core.
        session
            .commands
            .send(Command::Profile("2".into(), "edit-file".into()))
            .unwrap();
        wait(&|s| s.document_revision == 4);
        session
            .commands
            .send(Command::SaveProfileFile(
                "2".into(),
                original.replace("mode: rule", "mode: global"),
            ))
            .unwrap();
        wait(&|s| s.file_saved == 2);
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "direct");
        // An update after opening cannot be overwritten by the editor.
        session
            .commands
            .send(Command::Profile("1".into(), "edit-file".into()))
            .unwrap();
        wait(&|s| s.document_revision == 5);
        fixture
            .0
            .write("profiles/1.yaml", original.as_bytes())
            .unwrap();
        session
            .commands
            .send(Command::SaveProfileFile("1".into(), edited))
            .unwrap();
        assert_eq!(wait(&|s| !s.error_message.is_empty()).file_saved, 2);
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            original.as_bytes()
        );
        // edit.dart: the editor's Save only validates and hands the text back;
        // the form's Save writes it with the settings and applies it.
        session.commands.send(Command::ClearError).unwrap();
        wait(&|s| s.error_message.is_empty());
        session
            .commands
            .send(Command::Profile("1".into(), "edit-file".into()))
            .unwrap();
        wait(&|s| s.document_revision == 6);
        session
            .commands
            .send(Command::StageProfileFile("1".into(), "proxies: [".into()))
            .unwrap();
        assert_eq!(wait(&|s| !s.error_message.is_empty()).file_staged, 0);
        session.commands.send(Command::ClearError).unwrap();
        wait(&|s| s.error_message.is_empty());
        let staged = original.replace("mode: rule", "mode: global");
        session
            .commands
            .send(Command::StageProfileFile("1".into(), staged.clone()))
            .unwrap();
        let ready = wait(&|s| s.file_staged == 1);
        assert!(ready.error_message.is_empty(), "{}", ready.error_message);
        assert_eq!(ready.file_saved, 2);
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            original.as_bytes()
        );
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "direct");
        session
            .commands
            .send(Command::SaveProfile(
                "1".into(),
                "renamed with file".into(),
                String::new(),
                false,
                "1440".into(),
                String::new(),
                Some(staged.clone()),
                None,
            ))
            .unwrap();
        let saved = wait(&|s| s.profile_saved > ready.profile_saved || !s.error_message.is_empty());
        assert!(saved.error_message.is_empty(), "{}", saved.error_message);
        assert_eq!(saved.file_saved, 3);
        assert_eq!(
            crate::profile_ops::raw(&fixture.0, "1").unwrap(),
            staged.as_bytes()
        );
        assert_eq!(fixture.0.profiles().unwrap()[0].name, "renamed with file");
        assert_eq!(api.get(&["configs"]).unwrap()["mode"], "global");
        // general.dart externalController: the core's controller moves to
        // 127.0.0.1:9090 with a fresh 32-character secret, then back.
        session.commands.send(Command::ClearError).unwrap();
        wait(&|s| s.error_message.is_empty());
        if crate::bootstrap::controller_port_free("http://127.0.0.1:9090") {
            let before = fixture.0.settings().unwrap();
            session.commands.send(Command::Tool("controller".into(), vec!["enable".into(), "true".into()])).unwrap();
            let opened = wait(&|s| s.settings.external_controller || !s.error_message.is_empty());
            assert!(opened.error_message.is_empty(), "{}", opened.error_message);
            let opened = wait(&|s| s.connected && !s.core_starting);
            assert_eq!(opened.settings.endpoint, "http://127.0.0.1:9090");
            assert_eq!(opened.settings.secret.len(), 32);
            let external = Api::new("http://127.0.0.1:9090", &opened.settings.secret).unwrap();
            assert!(external.get(&["version"]).is_ok());
            assert!(Api::new("http://127.0.0.1:9090", "wrong").unwrap().get(&["version"]).is_err());
            session.commands.send(Command::Tool("controller".into(), vec!["secret".into(), " chosen-secret ".into()])).unwrap();
            wait(&|s| s.settings.secret == "chosen-secret" && s.connected && !s.core_starting);
            assert!(Api::new("http://127.0.0.1:9090", "chosen-secret").unwrap().get(&["version"]).is_ok());
            // An empty secret closes it, as upstream's effective config does.
            session.commands.send(Command::Tool("controller".into(), vec!["secret".into(), "  ".into()])).unwrap();
            let closed = wait(&|s| !s.settings.external_controller && s.connected && !s.core_starting);
            assert_ne!(closed.settings.endpoint, "http://127.0.0.1:9090");
            assert_ne!(closed.settings.secret, "chosen-secret");
            assert!(Api::new("http://127.0.0.1:9090", "chosen-secret").unwrap().get(&["version"]).is_err());
            assert!(Api::new(&closed.settings.endpoint, &closed.settings.secret).unwrap().get(&["version"]).is_ok());
            assert_eq!(fixture.0.settings().unwrap().endpoint, closed.settings.endpoint);
            assert_ne!(before.endpoint, "http://127.0.0.1:9090");
        }
        drop(session);
        assert!(api.get(&["version"]).is_err());
    }

    #[test]
    fn log_export_keeps_latest_five_thousand_records_and_clear_updates_visible_model() {
        let dir = std::env::temp_dir().join(format!(
            "flclash-log-worker-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        let (commands, rx) = mpsc::channel();
        let (tx, snapshots) = mpsc::sync_channel(8);
        let home = dir.clone();
        let thread = std::thread::spawn(move || {
            run(
                Store { dir: home },
                Settings {
                    secret: String::new(),
                    ..Default::default()
                },
                rx,
                tx,
                Arc::new(AtomicBool::new(false)),
            )
        });
        snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
        for n in 0..5005 {
            commands
                .send(Command::Tool(
                    "client-error".into(),
                    vec![format!("row-{n:04}")],
                ))
                .unwrap();
        }
        let file = dir.join("all.log");
        commands
            .send(Command::Tool(
                "export-logs".into(),
                vec![file.to_string_lossy().into_owned()],
            ))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
            if s.told(EXPORTED) {
                break;
            }
            assert!(Instant::now() < deadline);
        }
        let output = std::fs::read_to_string(&file).unwrap();
        assert_eq!(output.lines().count(), 5000);
        assert!(output.lines().next().unwrap().contains("row-0005"));
        assert!(output.lines().last().unwrap().contains("row-5004"));
        commands.send(Command::Navigate(5)).unwrap();
        loop {
            let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
            if s.request_page == 5 {
                assert_eq!(s.log_entries.len(), 5000);
                break;
            }
        }
        commands.send(Command::Action("clear-logs".into())).unwrap();
        loop {
            let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
            if !s.busy && s.log_entries.is_empty() {
                assert_eq!(
                    s.log_reset, 1,
                    "clear acknowledgement must advance even when new log messages can follow"
                );
                break;
            }
        }
        commands.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        assert_eq!(dir.parent().unwrap(), std::env::temp_dir());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_tun_switch_writes_the_saved_setting_while_stopped() {
        // setTun (8817fa5): every TUN switch shows and writes the saved
        // setting, whether or not a core runs.
        let dir = std::env::temp_dir().join(format!(
            "flclash-tun-switch-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        let (commands, receive) = mpsc::channel();
        let (publish, snapshots) = mpsc::sync_channel(8);
        let quit = Arc::new(AtomicBool::new(false));
        let home = dir.clone();
        let stop = quit.clone();
        let thread = std::thread::spawn(move || {
            run(Store { dir: home }, Settings { secret: String::new(), ..Default::default() }, receive, publish, stop)
        });
        let first = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(!first.tun && !first.tun_active);
        for want in [true, false] {
            commands.send(Command::Action("tun".into())).unwrap();
            let s = loop {
                let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                if !s.busy && s.tun == want {
                    break s;
                }
            };
            assert!(s.error_message.is_empty(), "{}", s.error_message);
            assert!(!s.tun_active);
            assert_eq!(Store { dir: dir.clone() }.settings().unwrap().network.tun_enable, want);
        }
        commands.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn proxy_menu_commands_publish_and_persist_every_option() {
        let dir = std::env::temp_dir().join(format!(
            "flclash-menu-options-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        let (commands, receive) = mpsc::channel();
        let (publish, snapshots) = mpsc::sync_channel(8);
        let quit = Arc::new(AtomicBool::new(false));
        let home = dir.clone();
        let stop = quit.clone();
        let thread = std::thread::spawn(move || {
            run(
                Store { dir: home },
                Settings {
                    secret: String::new(),
                    ..Default::default()
                },
                receive,
                publish,
                stop,
            )
        });
        let mut revision = snapshots
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .settings_revision;
        let cases = [
            ("风格", "proxy_layout", vec!["列表", "标签页", "折叠分组"]),
            ("排序", "proxy_sort", vec!["默认", "延迟", "名称"]),
            ("布局", "proxy_density", vec!["宽松", "标准", "紧凑"]),
            ("尺寸", "proxy_card", vec!["宽松", "标准", "紧凑"]),
            ("图标样式", "proxy_icon", vec!["色块", "纯图标", "隐藏"]),
            ("隐藏超时代理", "hide_timeouts", vec!["true", "false"]),
        ];
        for (section, field, options) in cases {
            for option in options {
                commands
                    .send(Command::Tool(
                        "proxy-option".into(),
                        vec![section.into(), option.into()],
                    ))
                    .unwrap();
                let updated = loop {
                    let snapshot = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                    assert!(
                        snapshot.error_message.is_empty(),
                        "{}",
                        snapshot.error_message
                    );
                    assert!(
                        !snapshot.busy,
                        "display-only options must not lock node controls"
                    );
                    if !snapshot.busy && snapshot.settings_revision > revision {
                        break snapshot;
                    }
                };
                revision = updated.settings_revision;
                let expected = if field == "hide_timeouts" {
                    Value::Bool(option == "true")
                } else {
                    Value::String(option.into())
                };
                assert_eq!(
                    serde_json::to_value(&updated.settings).unwrap()[field],
                    expected
                );
                let restored = Store { dir: dir.clone() }.settings().unwrap();
                assert_eq!(serde_json::to_value(restored).unwrap()[field], expected);
            }
        }
        for enabled in [true, false, true] {
            commands
                .send(Command::Tool(
                    "log-output".into(),
                    vec![enabled.to_string()],
                ))
                .unwrap();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(s.error_message.is_empty());
                assert!(!s.busy);
                if s.settings.open_logs == enabled {
                    break;
                }
            }
            assert_eq!(
                Store { dir: dir.clone() }.settings().unwrap().open_logs,
                enabled
            );
        }
        for (label, mode, dark) in [
            ("深色", "dark", true),
            ("浅色", "light", false),
            ("跟随系统", "system", platform::system_dark()),
        ] {
            commands
                .send(Command::Tool("theme-mode".into(), vec![label.into()]))
                .unwrap();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(s.error_message.is_empty());
                assert!(!s.busy);
                if s.settings.theme_mode.as_deref() == Some(mode) {
                    assert_eq!(s.settings.dark, dark);
                    break;
                }
            }
            assert_eq!(
                Store { dir: dir.clone() }
                    .settings()
                    .unwrap()
                    .theme_mode
                    .as_deref(),
                Some(mode)
            );
        }
        for enabled in [true, false] {
            commands
                .send(Command::Tool(
                    "traffic-scope".into(),
                    vec![enabled.to_string()],
                ))
                .unwrap();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(s.error_message.is_empty());
                assert!(!s.busy);
                if s.settings.only_statistics_proxy == enabled {
                    break;
                }
            }
            assert_eq!(
                Store { dir: dir.clone() }
                    .settings()
                    .unwrap()
                    .only_statistics_proxy,
                enabled
            );
        }
        for (run, silent) in [(false, true), (true, false)] {
            commands
                .send(Command::Tool(
                    "startup-preferences".into(),
                    vec![run.to_string(), silent.to_string()],
                ))
                .unwrap();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(s.error_message.is_empty());
                assert!(!s.busy);
                if s.settings.auto_run == Some(run) && s.settings.silent_launch == silent {
                    break;
                }
            }
            let saved = Store { dir: dir.clone() }.settings().unwrap();
            assert_eq!(saved.auto_run, Some(run));
            assert_eq!(saved.silent_launch, silent);
        }
        let dashboard_prefs = crate::dashboard_ui::Preferences {
            widths: std::collections::BTreeMap::from([(
                "live".into(),
                std::collections::BTreeMap::from([("source".into(), 196.0)]),
            )]),
                ..Default::default()
        };
        commands
            .send(Command::Tool(
                "dashboard-preferences".into(),
                vec![serde_json::to_string(&dashboard_prefs).unwrap()],
            ))
            .unwrap();
        loop {
            let snapshot = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
            assert!(
                !snapshot.busy,
                "dashboard display preferences must not lock UI"
            );
            assert!(snapshot.error_message.is_empty());
            if snapshot.settings.dashboard_view == dashboard_prefs {
                break;
            }
        }
        assert_eq!(
            Store { dir: dir.clone() }
                .settings()
                .unwrap()
                .dashboard_view,
            dashboard_prefs
        );
        // The editor sends the cards it shows; Android's stays in its place,
        // and neither edit touches the other's part.
        commands
            .send(Command::Tool("dashboard-cards".into(), vec!["memoryInfo".into(), "currentOutbound".into(), "networkSpeed".into()]))
            .unwrap();
        let cards = loop {
            let snapshot = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
            assert!(snapshot.error_message.is_empty(), "{}", snapshot.error_message);
            if snapshot.settings.dashboard_view.cards != dashboard_prefs.cards {
                break snapshot.settings.dashboard_view;
            }
        };
        assert_eq!(cards.cards.names(), ["memoryInfo", "currentOutbound", "networkSpeed", "vpnButton"]);
        assert_eq!(cards.widths, dashboard_prefs.widths);
        assert_eq!(Store { dir: dir.clone() }.settings().unwrap().dashboard_view, cards);
        let prefs = crate::request_view::Preferences {
            // Display preference coverage continues below the behavior checks.
            style: "表格".into(),
            recent: true,
            grouping: "exit".into(),
            widths: std::collections::BTreeMap::from([(
                "recent".into(),
                std::collections::BTreeMap::from([("process".into(), 192.0)]),
            )]),
            segment: "dns".into(),
            filters: std::collections::BTreeMap::from([(
                "connections".into(),
                crate::request_view::RecordFilterProps { status: Some("active".into()), order: "speed".into(), ..Default::default() },
            )]),
        };
        for timeout in crate::selection::TIMEOUTS {
            commands
                .send(Command::Tool(
                    "proxy-behavior".into(),
                    vec!["false".into(), format!("{timeout} ms")],
                ))
                .unwrap();
            loop {
                let s = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(s.error_message.is_empty(), "{}", s.error_message);
                assert!(!s.busy, "behavior preferences must not lock the page");
                if s.settings.proxy_behavior.delay_timeout == timeout
                    && !s.settings.proxy_behavior.close_connections
                {
                    break;
                }
            }
            let restored = Store { dir: dir.clone() }.settings().unwrap();
            assert_eq!(restored.proxy_behavior.delay_timeout, timeout);
            assert!(!restored.proxy_behavior.close_connections);
        }
        commands
            .send(Command::Tool(
                "request-preferences".into(),
                vec![serde_json::to_string(&prefs).unwrap()],
            ))
            .unwrap();
        let updated = loop {
            let snapshot = snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
            assert!(snapshot.error_message.is_empty());
            assert!(
                !snapshot.busy,
                "request display preferences must not lock the UI"
            );
            if snapshot.settings_revision > revision {
                break snapshot;
            }
        };
        assert_eq!(updated.settings.request_view, prefs);
        assert_eq!(
            Store { dir: dir.clone() }.settings().unwrap().request_view,
            prefs
        );
        commands.send(Command::Shutdown).unwrap();
        thread.join().unwrap();
        assert_eq!(
            dir.canonicalize().unwrap().parent().unwrap(),
            std::env::temp_dir().canonicalize().unwrap()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
#[cfg(test)]
mod proxy_regressions {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{atomic::AtomicUsize, Mutex},
        thread,
    };
    struct Fixture {
        dir: std::path::PathBuf,
        stop: Arc<AtomicBool>,
        server: Option<thread::JoinHandle<()>>,
        worker: Option<thread::JoinHandle<()>>,
        commands: mpsc::Sender<Command>,
        snapshots: Receiver<Snapshot>,
        requests: Arc<AtomicUsize>,
        log_requests: Arc<AtomicUsize>,
        urls: Arc<Mutex<Vec<String>>>,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.commands.send(Command::Shutdown);
            if let Some(t) = self.worker.take() {
                let _ = t.join();
            }
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.server.take() {
                let _ = t.join();
            }
            if self.dir.parent() == Some(std::env::temp_dir().as_path()) {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }
    }
    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "flclash-proxy-regression-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(dir.join("profiles")).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            let requests = Arc::new(AtomicUsize::new(0));
            let counted = requests.clone();
            let log_requests = Arc::new(AtomicUsize::new(0));
            let log_counted = log_requests.clone();
            let urls = Arc::new(Mutex::new(Vec::new()));
            let captured = urls.clone();
            let names: Vec<String> = (0..1103).map(|n| format!("n{n}")).collect();
            let mut all = serde_json::Map::new();
            all.insert("Large".into(),json!({"type":"Selector","all":names,"now":"n0","testUrl":"https://probe-a.invalid/"}));
            all.insert("Small".into(),json!({"type":"Selector","all":["n0"],"now":"n0","testUrl":"https://probe-b.invalid/"}));
            for n in names {
                all.insert(n, json!({"type":"Shadowsocks"}));
            }
            let proxies = Arc::new(json!({"proxies":all}).to_string());
            let server = thread::spawn(move || {
                let mut handles = Vec::new();
                while !stopped.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut socket, _)) => {
                            let count = counted.clone();
                            let log_count = log_counted.clone();
                            let urls = captured.clone();
                            let proxies = proxies.clone();
                            handles.push(thread::spawn(move || {
                                use std::io::BufRead;
                                socket.set_nonblocking(false).unwrap();
                                socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                                let mut reader = BufReader::new(socket.try_clone().unwrap());
                                // Serve persistent HTTP/1.1 requests instead of racing a
                                // half-close against reqwest's connection pool on Windows.
                                loop {
                                    let mut first = String::new();
                                    match reader.read_line(&mut first) {
                                        Ok(0) | Err(_) => return,
                                        Ok(_) => {}
                                    }
                                    let Some(path) = first.split_whitespace().nth(1) else {return;};
                                    let mut body_len = 0;
                                    loop {
                                        let mut line = String::new();
                                        if reader.read_line(&mut line).unwrap_or(0) == 0 {return;}
                                        if line == "\r\n" {break;}
                                        if let Some((name, value)) = line.split_once(':') {
                                            if name.eq_ignore_ascii_case("content-length") {
                                                body_len = value.trim().parse::<usize>().unwrap();
                                            }
                                        }
                                    }
                                    assert!(body_len <= 16 * 1024);
                                    let mut body = vec![0; body_len];
                                    if reader.read_exact(&mut body).is_err() {return;}
                                    let url = url::Url::parse(&format!("http://{address}{path}")).unwrap();
                                    if url.path() != "/memory" {count.fetch_add(1,Ordering::Relaxed);}
                                    let body = match url.path() {
                                        "/logs" => {log_count.fetch_add(1,Ordering::Relaxed);json!({"type":"info","payload":"fixture background log"}).to_string()},
                                        "/version" => json!({"version":"fixture"}).to_string(),
                                        "/configs" => json!({"mode":"rule"}).to_string(),
                                        "/connections" => json!({"connections":[]}).to_string(),
                                        "/memory" => {thread::sleep(Duration::from_millis(700));json!({"inuse":0}).to_string()},
                                        "/proxies" => (*proxies).clone(),
                                        "/proxies/n0/delay" => {
                                            let target=url.query_pairs().find(|(k,_)|k=="url").unwrap().1.to_string();
                                            urls.lock().unwrap().push(target.clone());
                                            thread::sleep(Duration::from_millis(450));
                                            json!({"delay":if target.contains("probe-a"){87}else{222}}).to_string()
                                        },
                                        _ => "{}".into()
                                    };
                                    let body = format!("{body}\n");
                                    let response=format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",body.len(),body);
                                    if socket.write_all(response.as_bytes()).is_err() {return;}
                                }
                            }));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2))
                        }
                        Err(e) => panic!("{e}"),
                    }
                }
                for h in handles {
                    h.join().unwrap();
                }
            });
            let (commands, receive) = mpsc::channel();
            let (publish, snapshots) = mpsc::sync_channel(8);
            let home = dir.clone();
            let worker = thread::spawn(move || {
                run(
                    Store { dir: home },
                    Settings {
                        secret: String::new(),
                        ..Default::default()
                    },
                    receive,
                    publish,
                    Arc::new(AtomicBool::new(false)),
                )
            });
            let fixture = Self {
                dir,
                stop,
                server: Some(server),
                worker: Some(worker),
                commands,
                snapshots,
                requests,
                log_requests,
                urls,
            };
            let connecting = Instant::now();
            fixture
                .commands
                .send(Command::Connect(Settings {
                    endpoint: format!("http://{address}"),
                    secret: String::new(),
                    ..Default::default()
                }))
                .unwrap();
            fixture.until(|s| s.connected && !s.busy);
            assert!(
                connecting.elapsed() < Duration::from_millis(600),
                "initial metadata must not wait for the memory stream"
            );
            fixture
        }
        #[track_caller]
        fn until(&self, test: impl Fn(&Snapshot) -> bool) -> Snapshot {
            let start = Instant::now();
            loop {
                let s = self.snapshots.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(
                    s.error_message.is_empty(),
                    "{}; fixture logs: {}",
                    s.error_message,
                    s.logs
                );
                if test(&s) {
                    return s;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "fixture timeout: page={}, group={}, nodes={}, first={:?}, probes={:?}",
                    s.request_page,
                    s.selected_group,
                    s.nodes.len(),
                    s.nodes
                        .first()
                        .map(|n| (n.name.as_str(), n.delay.as_str(), n.phase.as_str())),
                    self.urls.lock().unwrap()
                );
            }
        }
    }
    #[test]
    #[ignore = "isolated loopback log stream; no external traffic"]
    fn log_output_survives_page_and_visibility_changes_and_stops_when_disabled() {
        let fixture = Fixture::new();
        assert_eq!(fixture.log_requests.load(Ordering::Relaxed), 0);
        fixture
            .commands
            .send(Command::Tool("log-output".into(), vec!["true".into()]))
            .unwrap();
        fixture.until(|s| s.settings.open_logs);
        fixture.commands.send(Command::Navigate(1)).unwrap();
        fixture.until(|s| s.request_page == 1);
        fixture.commands.send(Command::Visible(false)).unwrap();
        thread::sleep(Duration::from_millis(200));
        let before = fixture.log_requests.load(Ordering::Relaxed);
        let clock = Instant::now();
        while fixture.log_requests.load(Ordering::Relaxed) <= before {
            assert!(
                clock.elapsed() < Duration::from_secs(3),
                "hidden worker stopped collecting logs"
            );
            thread::sleep(Duration::from_millis(20));
        }
        fixture.commands.send(Command::Visible(true)).unwrap();
        fixture.until(|s| s.logs.contains("[info] fixture background log"));
        fixture
            .commands
            .send(Command::Tool("log-output".into(), vec!["false".into()]))
            .unwrap();
        let disabled = fixture.until(|s| !s.settings.open_logs);
        assert!(
            disabled.logs.contains("fixture background log"),
            "disabling must preserve history"
        );
        thread::sleep(Duration::from_millis(100));
        let after = fixture.log_requests.load(Ordering::Relaxed);
        thread::sleep(Duration::from_millis(650));
        assert_eq!(
            fixture.log_requests.load(Ordering::Relaxed),
            after,
            "disabled stream must not reconnect"
        );
    }

    #[test]
    #[ignore = "isolated loopback controller; verifies cache navigation and background URL-scoped tests"]
    fn cached_navigation_has_every_node_and_probes_do_not_block_group_switching() {
        let f = Fixture::new();
        // The profile card's counts are read once, in the background.
        f.until(|s| s.cards.stats.is_some() || s.cards.stats_failed);
        let count = f.requests.load(Ordering::Relaxed);
        let started = Instant::now();
        f.commands.send(Command::Navigate(1)).unwrap();
        let s = f.until(|s| s.request_page == 1 && !s.busy);
        assert_eq!(s.nodes.len(), 1103);
        assert_eq!(
            f.requests.load(Ordering::Relaxed),
            count,
            "opening the cached proxy page must not wait for network refresh"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        f.commands
            .send(Command::Tool(
                "node-test".into(),
                vec!["Large".into(), "n0".into()],
            ))
            .unwrap();
        f.until(|s| s.nodes.iter().any(|n| n.phase == "running"));
        let started = Instant::now();
        f.commands.send(Command::Group("Small".into())).unwrap();
        let s = f.until(|s| s.selected_group == "Small" && !s.busy);
        assert!(
            started.elapsed() < Duration::from_millis(300),
            "probe must not hold the worker command queue"
        );
        assert_eq!(s.nodes[0].delay, "未测速");
        assert!(s.nodes[0].phase.is_empty());
        f.commands
            .send(Command::Tool(
                "node-test".into(),
                vec!["Small".into(), "n0".into()],
            ))
            .unwrap();
        f.until(|s| {
            s.selected_group == "Small"
                && s.nodes
                    .first()
                    .is_some_and(|n| n.delay == "222 ms" && n.phase.is_empty())
        });
        f.commands.send(Command::Group("Large".into())).unwrap();
        f.until(|s| {
            s.selected_group == "Large" && s.nodes.first().is_some_and(|n| n.delay == "87 ms")
        });
        let urls = f.urls.lock().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(
            urls.iter().any(|u| u == "https://probe-a.invalid/")
                && urls.iter().any(|u| u == "https://probe-b.invalid/")
        );
    }
    #[test]
    #[ignore = "isolated loopback controller; verifies picker cache and independent sidebar query"]
    fn picker_keeps_dashboard_active_and_restores_sidebar_query() {
        let f = Fixture::new();
        f.commands.send(Command::Navigate(1)).unwrap();
        f.until(|s| s.request_page == 1 && s.nodes.len() == 1103);
        f.commands.send(Command::Search("n1099".into())).unwrap();
        f.until(|s| s.nodes.len() == 1 && s.nodes[0].name == "n1099");
        f.commands.send(Command::Navigate(0)).unwrap();
        f.until(|s| s.request_page == 0 && !s.proxy_picker);
        f.commands
            .send(Command::ProxyPicker(true, "Small".into(), String::new()))
            .unwrap();
        let s = f.until(|s| s.proxy_picker && s.selected_group == "Small" && s.nodes.len() == 1);
        assert_eq!(
            s.request_page, 0,
            "picker must not navigate away from dashboard"
        );
        assert!(!s.proxy_groups.is_empty());
        assert!(!s.busy);
        f.commands.send(Command::Search("n0".into())).unwrap();
        f.until(|s| s.proxy_picker && s.nodes.len() == 1 && s.nodes[0].name == "n0");
        f.commands
            .send(Command::ProxyPicker(false, String::new(), "n1099".into()))
            .unwrap();
        f.until(|s| !s.proxy_picker && s.request_page == 0 && s.nodes.is_empty());
        f.commands.send(Command::Navigate(1)).unwrap();
        let s = f.until(|s| s.request_page == 1 && s.selected_group == "Large" && s.nodes.len() == 1);
        assert_eq!(s.nodes[0].name, "n1099");
        assert_eq!(s.proxy_groups.len(), 1);
        assert_eq!(s.proxy_groups[0].count, 1);
        f.commands.send(Command::Search("SHADOW   N1102".into())).unwrap();
        f.until(|s| s.nodes.len() == 1 && s.nodes[0].name == "n1102");
        f.commands.send(Command::Search("no match anywhere".into())).unwrap();
        let empty = f.until(|s| s.selected_group.is_empty() && s.proxy_groups.is_empty() && s.nodes.is_empty());
        assert_eq!(empty.groups.len(), 2, "navigation must survive an empty search");
        f.commands.send(Command::Search(String::new())).unwrap();
        f.until(|s| s.selected_group == "Small" && s.nodes.len() == 1 && s.proxy_groups.len() == 2);
    }
}
