//! Developer-only offscreen preview: no desktop windows, controller or worker is started.
use crate::AppWindow;
use slint::{
    platform::{
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        Platform, WindowAdapter,
    },
    ComponentHandle, Model, ModelRc, PhysicalSize, Rgb8Pixel, SharedPixelBuffer, VecModel,
};
use std::{io::Write, path::Path, rc::Rc, time::Instant};

thread_local! {
    static PACE: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
    // The time last read, and what Slint was told it was.
    static CLOCK: std::cell::Cell<[std::time::Duration; 2]> = const { std::cell::Cell::new([std::time::Duration::ZERO; 2]) };
}
struct Offscreen {
    window: Rc<MinimalSoftwareWindow>,
    started: Instant,
}
impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> std::time::Duration {
        // Slowed down where a picture takes longer than what it should catch.
        let now = self.started.elapsed();
        let [last, told] = CLOCK.get();
        let told = told + now.saturating_sub(last) / PACE.get();
        CLOCK.set([now, told]);
        told
    }
}
pub fn render(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    render_inner(dir, None)
}

/// tools.dart _LocaleItem: the 语言 row and its options, then the same pages
/// in English, at the common and narrow sizes.
pub fn render_language(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    let language = |code: &str| {
        crate::i18n::select(code);
        slint::select_bundled_translation(if code == "zh" { "" } else { code }).unwrap();
        let global = app.global::<crate::I18n>();
        global.set_revision(global.get_revision() + 1);
    };
    language("zh");
    app.set_page(6);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    render_startup_error(&app, &surface, dir)?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(&app, &surface, dir, "language-tools-zh")?;
    app.invoke_show_update_dialog("locale".into());
    frame(&app, &surface, dir, "language-popup-zh")?;
    app.invoke_show_update_dialog("close".into());
    surface.set_size(PhysicalSize::new(380, 740));
    app.set_page(0);
    frame(&app, &surface, dir, "language-dashboard-narrow-zh")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_page(6);
    app.set_locale("en".into());
    language("en");
    frame(&app, &surface, dir, "language-tools-en")?;
    app.invoke_show_update_dialog("locale".into());
    frame(&app, &surface, dir, "language-popup-en")?;
    app.invoke_show_update_dialog("close".into());
    for (page, name) in [(0, "dashboard"), (1, "proxies"), (2, "profiles"), (3, "requests"), (8, "theme"), (9, "general"), (10, "backup"), (11, "advanced"), (13, "about")] {
        app.set_page(page);
        frame(&app, &surface, dir, &format!("language-{name}-en"))?;
    }
    // Text Rust formats: a status with a name and a joined cause, and an
    // alert whose count and note are values of the template.
    app.set_page(10);
    app.set_backup_alert_title("恢复".into());
    app.set_backup_alert_message("恢复成功

已恢复 3 个配置，并替换了原有内容".into());
    app.invoke_show_backup_popup("alert".into());
    frame(&app, &surface, dir, "language-messages-en")?;
    app.invoke_show_backup_popup("close".into());
    surface.set_size(PhysicalSize::new(380, 740));
    app.set_dark(true);
    for (page, name) in [(6, "tools"), (9, "general"), (0, "dashboard")] {
        app.set_page(page);
        frame(&app, &surface, dir, &format!("language-{name}-narrow-en"))?;
    }
    // Upstream's other languages: the wide pages, the narrow dashboard
    // (long Russian and French words) and the message templates.
    app.set_dark(false);
    for code in ["es", "fr", "ja", "ko", "ru"] {
        surface.set_size(PhysicalSize::new(1176, 816));
        app.set_locale(code.into());
        language(code);
        for (page, name) in [(6, "tools"), (0, "dashboard"), (2, "profiles"), (11, "advanced")] {
            app.set_page(page);
            frame(&app, &surface, dir, &format!("language-{name}-{code}"))?;
        }
        app.set_page(10);
        app.invoke_show_backup_popup("alert".into());
        frame(&app, &surface, dir, &format!("language-messages-{code}"))?;
        app.invoke_show_backup_popup("close".into());
        surface.set_size(PhysicalSize::new(380, 740));
        app.set_page(0);
        frame(&app, &surface, dir, &format!("language-dashboard-narrow-{code}"))?;
    }
    // Eight options in a short window: the list scrolls inside the popup.
    surface.set_size(PhysicalSize::new(900, 420));
    app.set_page(6);
    app.invoke_show_update_dialog("locale".into());
    frame(&app, &surface, dir, "language-popup-short-ru")?;
    app.invoke_show_update_dialog("close".into());
    Ok(())
}
pub fn render_backup(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::loading::install(&app);
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    app.set_page(10);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    frame(&app, &surface, dir, "backup-unbound")?;
    app.invoke_show_backup_popup("form".into());
    app.set_dav_error("请输入有效的WebDAV地址".into());
    frame(&app, &surface, dir, "backup-form-new")?;
    app.invoke_show_backup_popup("close".into());
    app.set_dav_error("".into());
    // A bound account: checking, then connected and failed.
    app.set_dav_bound(true);
    app.set_dav_saved_url("https://dav.example.invalid/remote.php/dav/files/me".into());
    app.set_dav_saved_user("a.rather.long.account.name@example.invalid".into());
    app.set_dav_saved_password("not-a-real-password".into());
    app.set_dav_file("backup.zip".into());
    app.set_dav_connected(-1);
    frame(&app, &surface, dir, "backup-checking")?;
    app.set_dav_connected(1);
    app.set_backup_upstream(true);
    frame(&app, &surface, dir, "backup-light")?;
    app.invoke_show_backup_popup("form".into());
    frame(&app, &surface, dir, "backup-form-bound")?;
    app.invoke_show_backup_popup("close".into());
    app.set_dark(true);
    app.set_dav_connected(0);
    frame(&app, &surface, dir, "backup-dark")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "backup-narrow-dark")?;
    app.set_dark(false);
    app.set_restore_strategy("override".into());
    frame(&app, &surface, dir, "backup-narrow-light")?;
    app.invoke_show_backup_popup("option".into());
    frame(&app, &surface, dir, "backup-narrow-option")?;
    // Choosing one closes the dialog and restores.
    let chosen = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let note = chosen.clone();
    app.on_tool_action(move |kind, a, b, _, _| note.borrow_mut().push(format!("{kind} {a} {b}")));
    {
        let size = app.window().size();
        let position = slint::LogicalPosition::new(size.width as f32 / 2.0, size.height as f32 / 2.0 + 8.0);
        let button = slint::platform::PointerEventButton::Left;
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    }
    assert_eq!(chosen.take(), ["choose-backup open profiles"]);
    app.invoke_show_backup_popup("close".into());
    app.invoke_show_backup_popup("strategy".into());
    frame(&app, &surface, dir, "backup-narrow-strategy")?;
    app.invoke_show_backup_popup("close".into());
    app.invoke_show_backup_popup("file".into());
    frame(&app, &surface, dir, "backup-narrow-file")?;
    app.invoke_show_backup_popup("close".into());
    app.set_backup_alert_title("恢复".into());
    app.set_backup_alert_message("恢复成功

原版备份没有图标集，已保留本机设置".into());
    app.invoke_show_backup_popup("alert".into());
    frame(&app, &surface, dir, "backup-narrow-alert")?;
    app.invoke_show_backup_popup("close".into());
    // about.dart: the hero, 更新 and 更多, then checkUpdateResultHandle.
    app.set_page(13);
    app.set_app_version("0.33.0".into());
    frame(&app, &surface, dir, "about-narrow")?;
    app.invoke_show_update_dialog("channel".into());
    frame(&app, &surface, dir, "about-narrow-channel")?;
    app.invoke_show_update_dialog("close".into());
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_update_checking(true);
    // The update check's loading line grows in under the bar.
    frame(&app, &surface, dir, "about-checking")?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    frame(&app, &surface, dir, "about-checking")?;
    // backup_and_restore.dart: a backup under way shows the same line.
    app.set_update_checking(false);
    app.set_page(10);
    app.set_loading_tag("backup".into());
    frame(&app, &surface, dir, "backup-loading")?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    frame(&app, &surface, dir, "backup-loading")?;
    app.set_loading_tag("".into());
    app.set_page(13);
    app.set_update_checking(true);
    app.set_update_checking(false);
    app.set_update_kind("new".into());
    app.set_update_user(false);
    app.set_update_tag("v0.34.0".into());
    app.set_update_text(crate::app_update::release_text(&crate::app_update::Release {
        tag: "v0.34.0".into(),
        body: Some(r#"<!-- flclash:changelog:json {"schemaVersion":2,"versions":[{"version":"0.34.0","tag":"v0.34.0","groups":[{"type":"feat","entries":[{"id":"1","text":"检查更新与更新渠道"},{"id":"2","text":"备份页按原版重排，WebDAV 账号随设置保存"}]},{"type":"fix","entries":[{"id":"3","text":"恢复按原 ID 更新，不再重复追加"}]}]}]} -->"#.into()),
    }).into());
    app.invoke_show_update_dialog("result".into());
    frame(&app, &surface, dir, "about-new")?;
    app.invoke_show_update_dialog("close".into());
    app.set_update_replaceable(true);
    app.invoke_show_update_dialog("result".into());
    frame(&app, &surface, dir, "about-new-installed")?;
    app.invoke_show_update_dialog("close".into());
    app.set_update_kind("failed".into());
    app.set_update_user(true);
    app.set_update_text("下载的更新未通过校验。".into());
    app.invoke_show_update_dialog("result".into());
    frame(&app, &surface, dir, "about-update-failed")?;
    app.invoke_show_update_dialog("close".into());
    app.set_update_replaceable(false);
    app.set_dark(true);
    app.set_update_kind("current".into());
    app.set_update_user(true);
    app.set_update_text("当前应用已经是最新版了".into());
    app.invoke_show_update_dialog("result".into());
    frame(&app, &surface, dir, "about-current-dark")?;
    app.invoke_show_update_dialog("close".into());
    app.set_update_channel("pre".into());
    app.set_auto_check_update(false);
    frame(&app, &surface, dir, "about-dark")?;
    // about.dart _contributors, below 更多.
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(700.0, 500.0),
            delta_x: 0.0,
            delta_y: -1200.0,
        });
    frame(&app, &surface, dir, "about-contributors-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(400.0, 400.0),
            delta_x: 0.0,
            delta_y: -1200.0,
        });
    frame(&app, &surface, dir, "about-contributors-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    developer_examples(&app, &surface, dir)?;
    app.hide()?;
    Ok(())
}

/// about.dart _DeveloperModeDetector, tools.dart _DeveloperItem and
/// views/developer.dart.
fn developer_examples(
    app: &AppWindow,
    surface: &Rc<MinimalSoftwareWindow>,
    dir: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let calls = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let seen = calls.clone();
    app.on_tool_action(move |action, a, b, _, _| seen.borrow_mut().push(format!("{action}:{a}:{b}")));
    let seen = calls.clone();
    app.on_action(move |action| seen.borrow_mut().push(format!("action:{action}")));
    let seen = calls.clone();
    app.on_clear_data(move || seen.borrow_mut().push("clear-data".into()));
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    let wheel = |x: f32, y: f32| {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(x, y),
            delta_x: 0.0,
            delta_y: -60.0,
        });
    };
    // Five taps on the logo, the fifth turning developer mode on.
    app.set_dark(false);
    // Leaving the page drops the scrolled view of 其他贡献者.
    app.set_page(6);
    frame(app, surface, dir, "tools-before-developer")?;
    app.set_page(13);
    frame(app, surface, dir, "about-logo")?;
    for _ in 0..4 {
        click(686.0, 143.0);
    }
    assert!(calls.borrow().is_empty(), "four taps must not enable developer mode");
    click(686.0, 143.0);
    assert_eq!(calls.borrow().as_slice(), ["developer-mode:true:about"]);
    calls.borrow_mut().clear();
    app.set_developer_mode(true);
    app.set_page(6);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(700.0, 500.0),
            delta_x: 0.0,
            delta_y: -3000.0,
        });
    frame(app, surface, dir, "tools-developer")?;
    app.set_page(28);
    frame(app, surface, dir, "developer")?;
    click(400.0, 224.0);
    click(400.0, 280.0);
    click(400.0, 448.0);
    click(1089.0, 116.0);
    assert_eq!(calls.borrow().as_slice(), ["message-test::", "logs-test::", "prune-cache::", "developer-mode:false:"]);
    calls.borrow_mut().clear();
    click(400.0, 392.0);
    frame(app, surface, dir, "developer-clear-confirm")?;
    assert!(calls.borrow().is_empty(), "清除数据 asks first");
    click(631.0, 455.0);
    assert!(calls.borrow().is_empty(), "取消 clears nothing");
    click(400.0, 392.0);
    click(724.0, 455.0);
    assert_eq!(calls.borrow().as_slice(), ["clear-data"]);
    calls.borrow_mut().clear();
    // 实时状态卡片测试: one card of every kind in turn,
    // with the wheel on the front card; nothing reaches the core.
    app.set_connected(true);
    app.set_mitm_awaiting(slint::ModelRc::new(slint::VecModel::from(Vec::<slint::SharedString>::new())));
    click(400.0, 336.0);
    for name in ["stopped", "starting", "ready", "downloading", "consent", "tailnet-connected", "tailnet-connecting", "tailnet-needsLogin", "tailnet-needsApproval", "tailnet-failed", "running"] {
        frame(app, surface, dir, &format!("developer-live-{name}"))?;
        wheel(1000.0, 250.0);
    }
    // Back on stopped: 重启核心 does nothing in the preview.
    click(1000.0, 352.0);
    assert!(calls.borrow().is_empty(), "preview actions are inert");
    click(300.0, 600.0);
    assert!(!app.get_live_preview(), "closing leaves the sample cards");
    frame(app, surface, dir, "developer-live-closed")?;
    // live_status_deck.dart's update cards, with a running core behind.
    app.set_page(0);
    app.set_update_download("downloading".into());
    app.set_update_download_tag("v0.38.0".into());
    app.set_update_percent(-1);
    app.set_update_received("1.5 MB".into());
    frame(app, surface, dir, "update-pill-unknown")?;
    app.set_update_percent(42);
    app.set_update_received("29.4 MB".into());
    app.set_update_total("69.9 MB".into());
    frame(app, surface, dir, "update-pill")?;
    let tools = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = tools.clone();
    app.on_tool_action(move |action, _, _, _, _| sink.borrow_mut().push(action.into()));
    // The pill opens the deck at its front card, as the dashboard does.
    let open = |_: &AppWindow| click(1078.0, 48.0);
    open(app);
    frame(app, surface, dir, "update-downloading")?;
    click(1000.0, 344.0);
    frame(app, surface, dir, "update-stop-asked")?;
    click(920.0, 344.0);
    assert!(tools.borrow().is_empty(), "取消 keeps downloading");
    click(1000.0, 344.0);
    click(1080.0, 344.0);
    assert_eq!(tools.borrow().as_slice(), ["update-cancel"]);
    // Finished while asking: the question goes with the card.
    click(1000.0, 344.0);
    app.set_update_download("ready".into());
    frame(app, surface, dir, "update-ready")?;
    click(1140.0, 110.0);
    assert_eq!(tools.borrow().last().unwrap(), "update-discard");
    app.set_dark(true);
    frame(app, surface, dir, "update-ready-dark")?;
    app.set_dark(false);
    click(1000.0, 360.0);
    assert_eq!(tools.borrow().last().unwrap(), "update-install");
    frame(app, surface, dir, "update-ready-pill")?;
    app.set_update_download("".into());
    frame(app, surface, dir, "update-gone")?;
    Ok(())
}
pub fn render_mitm_modules(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::mitm::{
        manager::{Consent, Editor, View},
        modules::Module,
    };
    use std::{collections::BTreeMap, sync::Arc};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    app.set_page(20);
    frame(&app, &surface, dir, "modules-empty")?;
    let source="#!name=本地规则\n#!desc=模块说明示例\n#!system=ios\n#!requirement=CORE_VERSION>=99000000\n#!arguments=Enabled:true,Remark:demo\n[Argument]\nRegion = select,JP,SG,US,tag=地区\n[MITM]\nhostname=%APPEND% *.example.invalid\nclient-source-address=192.168.1.0/24\n[URL Rewrite]\n^https://example.invalid/ad reject\n[Map Local]\n^https://example.invalid/api data-type=text data='{}'\n[Body Rewrite]\nhttp-response-jq ^https://example.invalid 'del(.ad)'\n[Rule]\nUSER-AGENT,httpdns*,REJECT";
    let local = Module {
        id: 1,
        name: "本地规则".into(),
        description: "模块说明示例".into(),
        system: Some("ios".into()),
        last_update_time: "2026-11-17T12:00:00+08:00".into(),
        ..Default::default()
    };
    let remote = Module {
        id: 2,
        name: "网络优化".into(),
        enabled: false,
        url: Some("https://example.invalid/module.sgmodule".into()),
        scripts: 2,
        ..Default::default()
    };
    let mut view = View {
        revision: 1,
        modules: vec![
            local.clone(),
            remote.clone(),
            Module {
                id: 3,
                name: "这是一个用于检查窄窗口和省略显示的较长模块名称".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let calls = Rc::new(std::cell::RefCell::new(Vec::<(
        String,
        String,
        String,
        String,
    )>::new()));
    let observed = calls.clone();
    app.on_tool_action(move |action, a, b, c, _| {
        observed
            .borrow_mut()
            .push((action.into(), a.into(), b.into(), c.into()))
    });
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        for down in [true, false] {
            app.window().dispatch_event(if down {
                slint::platform::WindowEvent::PointerPressed {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            } else {
                slint::platform::WindowEvent::PointerReleased {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            });
        }
    };
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-list-light")?;
    click(1065.0, 174.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-enabled" && c.1 == "1" && c.2 == "false"));
    click(400.0, 166.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-open" && c.1 == "1"));
    click(1118.0, 259.0);
    frame(&app, &surface, dir, "modules-remote-menu")?;
    click(1050.0, 154.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-update" && c.1 == "2"));
    click(1142.0, 102.0);
    frame(&app, &surface, dir, "modules-add-menu")?;
    click(1045.0, 154.0);
    assert!(calls.borrow().iter().any(|c| c.0 == "module-new"));
    view.updating = vec![remote.id];
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-loading")?;
    let before = calls.borrow().len();
    click(1065.0, 259.0);
    click(1118.0, 259.0);
    assert_eq!(
        calls.borrow().len(),
        before,
        "updating controls must not submit duplicate actions"
    );
    view.updating.clear();
    crate::mitm_ui::accept(&app, &view);
    app.set_dark(true);
    frame(&app, &surface, dir, "modules-list-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "modules-list-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    view.selected = Some(local.clone());
    view.content = Some(crate::mitm::module::parse(
        source,
        &BTreeMap::new(),
        &BTreeMap::new(),
    ));
    // mitmModuleNetworkChanges: a replaced entry, one over the user's.
    view.network = vec![
        ("Nameserver".into(), "在前面添加 223.5.5.5\n会盖过你的设置".into()),
        ("Hosts".into(), "ads.example → 0.0.0.0\n已被模块 网络优化 覆盖".into()),
        ("排除域名".into(), "添加 *.corp".into()),
    ];
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-detail-light")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "modules-detail-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(800.0, 600.0),
            delta_x: 0.0,
            delta_y: -420.0,
        });
    frame(&app, &surface, dir, "modules-detail-arguments")?;
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(800.0, 600.0),
            delta_x: 0.0,
            delta_y: -1400.0,
        });
    frame(&app, &surface, dir, "modules-detail-rules")?;
    surface.set_size(PhysicalSize::new(380, 740));
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(300.0, 500.0),
            delta_x: 0.0,
            delta_y: -1400.0,
        });
    frame(&app, &surface, dir, "modules-detail-rules-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    view.editor = Some(Editor {
        sequence: 1,
        id: "1".into(),
        title: "编辑本地规则".into(),
        text: Arc::new(source.into()),
        modified: false,
    });
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-editor-light")?;
    view.consent = Some(Consent::preview(remote.id, &remote.name, remote.scripts));
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-editor-pending-consent")?;
    click(1094.0, 766.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-save" && c.1 == "1" && c.2 == source));
    app.set_error_message("保存失败时保留草稿（离屏测试）".into());
    frame(&app, &surface, dir, "modules-editor-error")?;
    app.set_error_message("".into());
    frame(&app, &surface, dir, "modules-editor-restored")?;
    click(500.0, 400.0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "X".into() });
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyReleased { text: "X".into() });
    frame(&app, &surface, dir, "modules-editor-dirty")?;
    click(994.0, 766.0);
    frame(&app, &surface, dir, "modules-editor-unsaved")?;
    click(565.0, 286.0);
    frame(&app, &surface, dir, "modules-editor-returned")?;
    click(1094.0, 766.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-save" && c.1 == "1" && c.2.contains('X')));
    click(994.0, 766.0);
    frame(&app, &surface, dir, "modules-editor-discard-again")?;
    click(697.0, 286.0);
    assert!(calls.borrow().iter().any(|c| c.0 == "module-cancel-edit"));
    view.editor = None;
    view.saved = 1;
    crate::mitm_ui::accept(&app, &view);
    view.consent = Some(Consent::preview(remote.id, &remote.name, remote.scripts));
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-script-consent")?;
    click(788.0, 546.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-consent-cancel"));
    view.consent = None;
    crate::mitm_ui::accept(&app, &view);
    let mut consent = Consent::preview(remote.id, &remote.name, remote.scripts);
    consent.sequence = 2;
    view.consent = Some(consent);
    crate::mitm_ui::accept(&app, &view);
    surface.set_size(PhysicalSize::new(380, 740));
    app.set_dark(true);
    frame(&app, &surface, dir, "modules-script-consent-narrow-dark")?;
    click(294.0, 555.0);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "module-consent-accept" && c.1 == "2" && c.2 == "2"));
    view.consent = None;
    view.selected = None;
    view.content = None;
    crate::mitm_ui::accept(&app, &view);
    // The page as Concord reads the module: skipped lines, remote files, refused rules.
    {
        use crate::mitm::reader::{self, ResourceStatus, Status};
        app.set_dark(false);
        let source = "#!name=视频去广告\n[Rule]\nDOMAIN,ads.example,REJECT\nDOMAIN,video.example,流媒体\nFINAL,DIRECT\n[MITM]\nhostname = api.example, -login.example, bad host\n[Script]\n签到 = type=cron,cronexp=\"0 8 * * *\",script-path=https://example.invalid/sign.js";
        view.selected = Some(local.clone());
        view.network.clear();
        view.content = Some(reader::content(source, &serde_json::json!({
            "declaredScripts": [9],
            "rules": [{"line": 3, "rule": "DOMAIN,ads.example", "policy": {"builtin": "REJECT"}}, {"line": 4, "rule": "DOMAIN,video.example", "policy": {"named": "流媒体"}}],
            "views": {
                "hostname": [{"index": 7, "view": {"type": "hosts", "entries": [{"host": "api.example"}, {"host": "login.example", "exclude": true}, {"host": "bad host", "reason": "invalid host"}]}}],
                "url-rewrite": [
                    {"index": 1, "view": {"type": "urlRewrite", "pattern": "^https?://api\\.example\\.com/v2/splash/list\\?device=.*&channel=.*&version=.*", "action": "302", "replacement": "https://example.invalid/empty.json"}},
                    {"index": 2, "view": {"type": "urlRewrite", "pattern": "^https://ads\\.example/", "action": "reject-dict"}}
                ],
                "header-rewrite": [{"index": 3, "view": {"type": "headerRewrite", "phase": "response", "pattern": "^https://api\\.example", "action": "header-replace", "name": "Cache-Control", "value": "no-store"}}],
                "map-local": [{"index": 4, "view": {"type": "mapLocal", "pattern": "^https://api\\.example/config", "dataType": "text", "data": "{\"ads\":[]}", "status": 200, "contentType": "application/json"}}],
                "script": [{"index": 9, "view": {"type": "script", "name": "签到", "kind": "cron", "cronexp": "0 8 * * *", "path": "https://example.invalid/sign.js", "requiresBody": true, "timeoutMs": 30000}}]
            },
            "issues": {"url-rewrite": [{"index": 5, "message": "unknown type \"307x\""}]},
            "ignored": [{"line": 5, "text": "FINAL,DIRECT", "reason": "finalRule"}]
        })));
        let file = |url: &str, state: &str, failed, fetching| ResourceStatus { url: url.into(), state: state.into(), failed, fetching };
        view.status = Status {
            resources: vec![
                file("https://example.invalid/sign.js", "已下载", false, false),
                file("https://example.invalid/a/long/path/that/does/not/fit/a/narrow/window/response.json", "正在下载", false, true),
                file("https://example.invalid/gone.js", "下载失败：服务器返回 404", true, false),
            ],
            refused: vec![(4, "no outbound named 流媒体".into())],
        };
        crate::mitm_ui::accept(&app, &view);
        let exits = crate::configuration::ModuleExits {
            profile: "示例配置".into(),
            targets: [("流媒体".to_string(), "香港".to_string()), ("广告".to_string(), "已删除的组".to_string())].into(),
            context: crate::configuration::ExitContext {
                loaded: true,
                groups: vec![("香港".into(), "select".into()), ("自动".into(), "url-test".into())],
                proxies: vec![("节点 1".into(), "ss".into())],
                ..Default::default()
            },
        };
        crate::configuration_ui::accept_module_exits(&app, &["流媒体".into(), "广告".into(), "其他".into()], Some(&exits));
        for (name, width, height) in [("modules-core-detail", 1176, 1300), ("modules-core-detail-narrow", 380, 1400)] {
            surface.set_size(PhysicalSize::new(width, height));
            frame(&app, &surface, dir, name)?;
        }
        app.set_dark(true);
        frame(&app, &surface, dir, "modules-core-detail-narrow-dark")?;
        app.set_dark(false);
        surface.set_size(PhysicalSize::new(1176, 1700));
        frame(&app, &surface, dir, "modules-core-detail")?;
        for pressed in [true, false] {
            let position = slint::LogicalPosition::new(400.0, 509.0);
            let button = slint::platform::PointerEventButton::Left;
            app.window().dispatch_event(if pressed {
                slint::platform::WindowEvent::PointerPressed { position, button }
            } else {
                slint::platform::WindowEvent::PointerReleased { position, button }
            });
        }
        frame(&app, &surface, dir, "modules-exit-picker")?;
        assert!(app.invoke_escape_dialog());
        frame(&app, &surface, dir, "modules-exit-picker-closed")?;
        for (y, name) in [(1139.0, "modules-core-hosts"), (1213.0, "modules-core-url"), (1287.0, "modules-core-header"), (1361.0, "modules-core-map-local"), (1435.0, "modules-core-script"), (1509.0, "modules-core-rules"), (1583.0, "modules-core-ignored")] {
            click(690.0, y);
            if name == "modules-core-url" {
                // showMitmLine, and the rows in a narrow window and in the dark.
                click(500.0, 180.0);
                frame(&app, &surface, dir, "modules-core-line")?;
                click(30.0, 30.0);
                click(260.0, 1600.0);
                surface.set_size(PhysicalSize::new(380, 740));
                app.set_dark(true);
                frame(&app, &surface, dir, "modules-core-url-narrow-dark")?;
                app.set_dark(false);
                surface.set_size(PhysicalSize::new(1176, 1700));
            }
            frame(&app, &surface, dir, name)?;
            // The close button, wherever the sheet's top is.
            for y in (30..140).step_by(8) {
                click(1120.0, y as f32);
            }
        }
        view.status = Status::default();
    }
    // mitmRunScriptItem / MitmTaskRunning / _runScript: script lines run now.
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    view.selected = Some(Module { enabled: true, ..local.clone() });
    view.content = Some(crate::mitm::module::parse(
        "#!name=脚本示例
[Script]
每日签到 = type=cron,cronexp=\"0 8 * * *\",script-path=https://example.invalid/checkin.js
面板 = type=generic,script-path=https://example.invalid/panel.js
改写 = type=http-response,pattern=^https://example.invalid,script-path=https://example.invalid/rewrite.js",
        &BTreeMap::new(),
        &["checkin", "panel", "rewrite"]
            .into_iter()
            .map(|n| (format!("https://example.invalid/{n}.js"), format!("{n}.js")))
            .collect(),
    ));
    view.network.clear();
    view.tasks_available = true;
    view.running_tasks = vec!["每日签到".into()];
    crate::mitm_ui::accept(&app, &view);
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(690.0, 600.0),
        delta_x: 0.0,
        delta_y: -4000.0,
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    frame(&app, &surface, dir, "modules-scripts-detail")?;
    click(690.0, 697.0);
    frame(&app, &surface, dir, "modules-scripts-lines")?;
    let right_click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Right,
        });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position,
            button: slint::platform::PointerEventButton::Right,
        });
    };
    // A running script and a request script have no menu.
    right_click(400.0, 166.0);
    right_click(400.0, 256.0);
    frame(&app, &surface, dir, "modules-scripts-no-menu")?;
    right_click(400.0, 211.0);
    frame(&app, &surface, dir, "modules-scripts-menu")?;
    click(490.0, 233.0);
    assert!(
        calls.borrow().iter().any(|c| c.0 == "module-run-script" && c.1 == "面板"),
        "the menu runs the line's script"
    );
    view.running_tasks.push("面板".into());
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-scripts-both-running")?;
    view.running_tasks = vec!["每日签到".into()];
    view.task_output = Some((
        9,
        "面板".into(),
        crate::mitm::tasks::output_text(&crate::mitm::MitmScriptOutput {
            logs: vec!["签到成功，获得 10 积分".into(), "下次签到：明天 08:00".into()],
            result: r#"{"title":"今日流量","content":"已用 1.2 GB / 剩余 98.8 GB"}"#.into(),
            error: String::new(),
        }),
    ));
    crate::mitm_ui::accept(&app, &view);
    frame(&app, &surface, dir, "modules-scripts-output")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "modules-scripts-output-narrow")?;
    click(277.0, 315.0);
    frame(&app, &surface, dir, "modules-scripts-lines-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // tools.dart MitmSection (v0.9.7): modules go back to the tools page.
    app.set_page(6);
    frame(&app, &surface, dir, "modules-back-settings")?;
    app.set_page(20);
    frame(&app, &surface, dir, "modules-return-clean")?;
    Ok(())
}
/// A captured request as the sheet shows it, through the real model.
fn sample_exchange(fields: serde_json::Value, request: &[u8], response: &[u8]) -> crate::ExchangeView {
    let mut data = serde_json::json!({
        "id": 1, "start": "2026-11-18T12:00:00.250Z", "pending": false, "duration": 1250, "ttfb": 820,
        "method": "POST", "url": "https://api.example.invalid/v1/items/a-long-path-segment?page=2&token=fixture-only",
        "status": 200, "request-size": request.len(), "response-size": response.len(),
        "proto": "HTTP/2", "reason": "OK", "connection-id": 9,
        "route": {"rule": "DOMAIN-SUFFIX", "rule-payload": "example.invalid", "chains": ["香港 01", "Proxy"]},
        "request-header": {"Host": ["api.example.invalid"], "Accept": ["application/json"], "User-Agent": ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36"]},
        "response-header": {"Content-Type": ["application/json"], "Set-Cookie": ["fixture=one", "fixture=two"]},
        "actions": [
            {"kind": "script", "phase": "response", "detail": "https://example.invalid/sign.js", "module": "示例模块"},
            {"kind": "header-rewrite", "phase": "response", "detail": "response-replace X-Fixture value", "module": "示例模块"}
        ],
    });
    data.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    let exchange: crate::mitm::MitmExchange = serde_json::from_value(data).unwrap();
    let body = |bytes: &[u8]| crate::mitm::MitmBody { data: crate::mitm::base64::encode(bytes), ..Default::default() };
    crate::mitm_detail_ui::view(&crate::mitm::detail::Detail::from_exchange(&exchange, &body(request), &body(response)))
}
pub fn render_mitm_exports(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    let find_controller=crate::mitm_find_ui::Controller::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    app.set_page(19);
    app.set_mitm_detail_id("1".into());
    app.set_mitm_detail_exists(true);
    app.set_mitm_detail_url("https://example.invalid/demo".into());
    app.set_mitm_can_response(true);
    app.set_mitm_can_body(true);
    app.set_mitm_can_map_local(true);
    app.set_mitm_detail(sample_exchange(serde_json::json!({}), b"{\"fixture\":true}", b"{\"result\":\"ok\",\"items\":[1,2,3]}"));
    app.set_mitm_detail_related(ModelRc::new(VecModel::from(vec![crate::ConnRow {
        id: "9".into(),
        letter: "E".into(),
        title: "example.exe".into(),
        text: "203.0.113.7:443".into(),
        chips: ModelRc::new(VecModel::from(vec![
            crate::ConnLabel { text: "香港 01".into(), error: false },
            crate::ConnLabel { text: "活动 3 秒".into(), error: false },
        ])),
        ..Default::default()
    }])));
    app.set_mitm_rows(ModelRc::new(VecModel::from(vec![crate::MitmRow {
        id: "1".into(),
        title: "GET /demo".into(),
        subtitle: "200".into(),
        tail: "10 ms".into(),
        failed: false,
        url: "https://example.invalid/demo".into(),
        can_response: true,
        can_body: true,
        can_map_local: true,
    }])));
    let calls = Rc::new(std::cell::RefCell::new(
        Vec::<(String, String, String)>::new(),
    ));
    let observed = calls.clone();
    app.on_tool_action(move |action, a, b, _, _| {
        observed
            .borrow_mut()
            .push((action.into(), a.into(), b.into()))
    });
    app.invoke_mitm_detail_present("1".into(),"https://example.invalid/demo".into());
    frame(&app, &surface, dir, "mitm-export-ready")?;
    // A long query keeps the title to two lines and the values to three.
    let shown = app.get_mitm_detail();
    let long = format!("https://data.example.invalid/log/web?{}", "%22event%22:%22page_show%22,%22value%22:{%22id%22:%226ycfep7rqeo0%22}|".repeat(40));
    app.set_mitm_detail(sample_exchange(
        serde_json::json!({"url": long, "actions": [{"kind": "script", "phase": "response", "detail": long, "module": "示例模块"}]}),
        b"{}",
        b"ok",
    ));
    frame(&app, &surface, dir, "mitm-long-url")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "mitm-long-url-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_mitm_detail(shown);
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        for pressed in [true, false] {
            app.window().dispatch_event(if pressed {
                slint::platform::WindowEvent::PointerPressed {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            } else {
                slint::platform::WindowEvent::PointerReleased {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            });
        }
    };
    click(1100.0, 38.0);
    frame(&app, &surface, dir, "mitm-export-menu")?;
    click(1020.0, 146.0);
    frame(&app, &surface, dir, "mitm-export-privacy-confirm")?;
    assert!(
        calls.borrow().is_empty(),
        "export must wait for confirmation"
    );
    click(670.0, 298.0);
    frame(&app, &surface, dir, "mitm-export-cancelled")?;
    assert!(calls.borrow().is_empty());
    app.invoke_mitm_export_request("curl".into());
    frame(&app, &surface, dir, "mitm-export-confirm-again")?;
    // A refresh/selection change must not export a different exchange.
    app.set_mitm_detail_id("2".into());
    click(772.0, 298.0);
    frame(&app, &surface, dir, "mitm-export-confirmed")?;
    assert!(calls
        .borrow()
        .contains(&("mitm-copy".into(), "1".into(), "curl".into())));
    app.set_mitm_detail_id("1".into());
    app.invoke_mitm_export_request("request".into());
    assert!(calls
        .borrow()
        .contains(&("mitm-copy".into(), "1".into(), "request".into())));
    app.invoke_mitm_export_request("har".into());
    assert!(calls
        .borrow()
        .contains(&("mitm-export".into(), "1".into(), "har".into())));
    app.set_dark(true);
    frame(&app, &surface, dir, "mitm-export-dark")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "mitm-export-narrow")?;
    click(294.0, 362.0);
    frame(&app, &surface, dir, "mitm-export-narrow-menu")?;
    app.invoke_mitm_export_request("link".into());
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(false);
    app.set_mitm_detail_id("1".into());
    let rules = Rc::new(std::cell::RefCell::new(Vec::<(
        String,
        String,
        String,
        String,
    )>::new()));
    let observed = rules.clone();
    app.on_tool_action(move |action, a, b, c, _| {
        observed
            .borrow_mut()
            .push((action.into(), a.into(), b.into(), c.into()))
    });
    app.set_mitm_local_module_rows(ModelRc::new(VecModel::from(vec![crate::ModuleRow {
        id: "9".into(),
        name: "本地规则（用于交换记录草稿）".into(),
        ..Default::default()
    }])));
    click(1100.0, 38.0);
    frame(&app, &surface, dir, "mitm-rule-menu")?;
    click(1020.0, 410.0);
    frame(&app, &surface, dir, "mitm-rule-targets")?;
    app.set_mitm_detail_id("2".into());
    frame(&app, &surface, dir, "mitm-rule-refreshed-selection")?;
    click(950.0, 174.0);
    assert!(
        rules.borrow().contains(&(
            "mitm-rule".into(),
            "1".into(),
            "map-local".into(),
            "9".into()
        )),
        "target callback: {:?}",
        rules.borrow()
    );
    app.invoke_mitm_rule_request("reject".into());
    frame(&app, &surface, dir, "mitm-rule-new-target")?;
    click(950.0, 130.0);
    assert!(rules
        .borrow()
        .contains(&("mitm-rule".into(), "2".into(), "reject".into(), "".into())));
    app.set_mitm_can_response(false);
    app.set_mitm_can_body(false);
    app.set_mitm_can_map_local(false);
    click(1100.0, 38.0);
    frame(&app, &surface, dir, "mitm-rule-pending-menu")?;
    app.invoke_mitm_export_request("link".into());
    let mut view = crate::mitm::manager::View {
        saved: 1,
        ..Default::default()
    };
    view.editor = Some(crate::mitm::manager::Editor {
        sequence: 7,
        id: "9".into(),
        title: "添加交换记录规则".into(),
        text: std::sync::Arc::new("[URL Rewrite]\n^https://example.invalid/api reject\n".into()),
        modified: true,
    });
    crate::mitm_ui::accept(&app, &view);
    assert_eq!(app.get_page(), 20);
    frame(&app, &surface, dir, "mitm-rule-editor")?;
    let before = rules.borrow().len();
    click(994.0, 766.0);
    frame(&app, &surface, dir, "mitm-rule-generated-unsaved")?;
    assert_eq!(
        rules.borrow().len(),
        before,
        "generated draft must ask before discarding"
    );
    click(697.0, 286.0);
    assert!(rules.borrow().iter().any(|c| c.0 == "module-cancel-edit"));
    view.editor = None;
    crate::mitm_ui::accept(&app, &view);
    app.set_page(19);
    surface.set_size(PhysicalSize::new(380, 740));
    app.invoke_mitm_rule_request("reject".into());
    frame(&app, &surface, dir, "mitm-rule-targets-narrow")?;
    app.set_mitm_local_module_rows(ModelRc::new(VecModel::from(vec![crate::ModuleRow {
        id: "9".into(),
        name: "用于检查窄窗口和省略显示的较长本地模块名称".into(),
        ..Default::default()
    }])));
    frame(&app, &surface, dir, "mitm-rule-targets-narrow-long")?;
    click(610.0, 700.0);
    surface.set_size(PhysicalSize::new(1176, 816));
    let complete = crate::MitmRow {
        id: "1".into(),
        title: "GET /complete".into(),
        subtitle: "200".into(),
        url: "https://example.invalid/complete".into(),
        can_response: true,
        can_body: true,
        can_map_local: true,
        ..Default::default()
    };
    let pending = crate::MitmRow {
        id: "2".into(),
        title: "GET /pending".into(),
        subtitle: "进行中".into(),
        url: "https://example.invalid/pending?token=fixture-only".into(),
        ..Default::default()
    };
    app.set_mitm_rows(ModelRc::new(VecModel::from(vec![
        complete.clone(),
        pending.clone(),
    ])));
    app.set_mitm_detail_id("1".into());
    frame(&app, &surface, dir, "mitm-row-context-ready")?;
    let right = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        app.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                position,
                button: slint::platform::PointerEventButton::Right,
            });
        app.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position,
                button: slint::platform::PointerEventButton::Right,
            });
    };
    let before = rules.borrow().len();
    right(400.0, 232.0);
    frame(&app, &surface, dir, "mitm-row-context-pending")?;
    assert_eq!(
        rules.borrow().len(),
        before,
        "row menu must not fetch a detail merely to open"
    );
    app.set_mitm_detail_id("other-selection".into());
    app.set_mitm_rows(ModelRc::new(VecModel::from(Vec::<crate::MitmRow>::new())));
    frame(&app, &surface, dir, "mitm-row-context-evicted")?;
    click(450.0, 262.0);
    assert!(
        rules.borrow().contains(&(
            "mitm-copy-link".into(),
            pending.url.to_string(),
            "".into(),
            "".into()
        )),
        "retained summary link callback: {:?}",
        rules.borrow()
    );
    app.set_mitm_rows(ModelRc::new(VecModel::from(vec![complete.clone()])));
    frame(&app, &surface, dir, "mitm-row-context-complete-ready")?;
    right(400.0, 176.0);
    frame(&app, &surface, dir, "mitm-row-context-complete")?;
    click(450.0, 470.0);
    frame(&app, &surface, dir, "mitm-row-context-rule-target")?;
    app.set_mitm_detail_id("2".into());
    click(950.0, 130.0);
    assert!(rules
        .borrow()
        .contains(&("mitm-rule".into(), "1".into(), "reject".into(), "".into())));
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "mitm-row-context-narrow-ready")?;
    right(560.0, 194.0);
    frame(&app, &surface, dir, "mitm-row-context-narrow")?;
    app.invoke_mitm_export_request("link".into());
    surface.set_size(PhysicalSize::new(1176, 816));
    app.invoke_mitm_detail_present(app.get_mitm_detail_id(),app.get_mitm_detail_url());
    frame(&app, &surface, dir, "mitm-detail-overview")?;
    surface.set_size(PhysicalSize::new(1176, 1500));
    frame(&app, &surface, dir, "mitm-detail-overview-tall")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    click(1176.0-app.get_desktop_sheet_width()/2.0,186.0);
    assert_eq!(app.get_mitm_detail_tab(), 1, "request detail tab must respond to a real click");
    frame(&app, &surface, dir, "mitm-detail-request")?;
    click(1176.0-16.0-(app.get_desktop_sheet_width()-32.0)/6.0,186.0);
    assert_eq!(app.get_mitm_detail_tab(), 2, "response detail tab must respond to a real click");
    frame(&app, &surface, dir, "mitm-detail-response")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "mitm-detail-response-narrow")?;
    click(190.0,498.0);
    assert_eq!(app.get_mitm_detail_tab(), 1, "narrow request tab must respond");
    click(300.0,498.0);
    assert_eq!(app.get_mitm_detail_tab(), 2, "narrow response tab must respond");
    app.set_dark(true);
    frame(&app, &surface, dir, "mitm-detail-response-narrow-dark")?;
    let body = crate::mitm::hex::View {
        sequence:77, ticket:String::new(), title:"响应正文".into(), footer:"正文已截断；只复制已捕获字节。".into(),
        bytes:(0..=255).cycle().take(4099).collect::<Vec<u8>>().into(),
        kind:crate::mitm::body::Kind::Binary,text:Default::default(),language:None,image:None,show_content:false,
    };
    crate::mitm_ui::body(&app,Some(&body));
    app.set_page(21);
    app.set_dark(false);
    let char_width=app.get_mitm_body_char_width();
    assert!(char_width>1.0,"hex font measurement must be available");
    // The sidebar is gone up to 600, a strip up to 840 and 220 above.
    let between=|a,b| {
        let area = 44.0 + (a+b) as f32 * char_width / 2.0;
        (if area <= 600.0 {area} else if area + 48.0 <= 840.0 {area + 48.0} else {area + 220.0}) as u32
    };
    for (width,columns) in [(1176,16),(between(app.get_mitm_body_line16(),app.get_mitm_body_line12()),12),(between(app.get_mitm_body_line12(),app.get_mitm_body_line8()),8),(between(app.get_mitm_body_line8(),crate::mitm::body::hex_line_length(body.bytes.len(),4) as i32),4)] {
        surface.set_size(PhysicalSize::new(width,740));
        frame(&app,&surface,dir,&format!("mitm-hex-{columns}-columns"))?;
        assert_eq!(app.get_mitm_body_columns(),columns,"hex columns at width {width}");
    }
    surface.set_size(PhysicalSize::new(500,740));
    frame(&app,&surface,dir,"mitm-hex-500px")?;
    app.set_dark(true);
    frame(&app,&surface,dir,"mitm-hex-narrow-dark")?;
    surface.set_size(PhysicalSize::new(1176,816));
    app.set_dark(false);
    app.set_mitm_export_accepted(false);
    frame(&app,&surface,dir,"mitm-hex-copy-ready")?;
    let before=rules.borrow().len();
    click(1100.0,102.0);
    frame(&app,&surface,dir,"mitm-hex-copy-confirm")?;
    assert_eq!(rules.borrow().len(),before,"Base64 copy must await first export consent");
    click(760.0,286.0);
    assert!(rules.borrow().iter().any(|c|c.0=="mitm-body-copy64" && c.1=="77"));
    crate::mitm_ui::body(&app,None);
    frame(&app,&surface,dir,"mitm-hex-cleared")?;
    click(254.0,48.0);
    assert_eq!(app.get_page(),19,"hex view back button must return to exchanges");
    frame(&app,&surface,dir,"mitm-hex-back")?;
    let exchange:crate::mitm::MitmExchange=serde_json::from_value(serde_json::json!({"id":1,"start":"fixture","response-header":{"Content-Type":["text/plain; charset=utf-8"]}}))?;
    let full_text="完整正文行\n".repeat(7000)+"末尾验证";
    let data=crate::mitm::MitmBody {data:crate::mitm::base64::encode(full_text.as_bytes()),..Default::default()};
    let mut view=crate::mitm::hex::View::new(88,&exchange,&data,true)?;
    view.show_content=true;
    crate::mitm_ui::body(&app,Some(&view));
    app.set_page(21);
    assert_eq!(app.get_mitm_body_mode(),1);
    assert!(app.get_mitm_body_text().ends_with("末尾验证"));
    assert!(app.get_mitm_body_text().chars().count()>24_000);
    frame(&app,&surface,dir,"mitm-body-full-text")?;
    click(400.0,300.0);
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {text:slint::platform::Key::Control.into()});
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {text:slint::platform::Key::End.into()});
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased {text:slint::platform::Key::End.into()});
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased {text:slint::platform::Key::Control.into()});
    frame(&app,&surface,dir,"mitm-body-full-text-end")?;
    click(373.0,150.0);
    assert_eq!(app.get_mitm_body_mode(),0);
    frame(&app,&surface,dir,"mitm-body-text-as-hex")?;
    click(279.0,150.0);
    assert_eq!(app.get_mitm_body_mode(),1);
    frame(&app,&surface,dir,"mitm-body-text-return")?;
    surface.set_size(PhysicalSize::new(500,740));
    frame(&app,&surface,dir,"mitm-body-text-narrow")?;
    use image::ImageEncoder;
    let raster=image::RgbaImage::from_fn(640,360,|x,y|image::Rgba([((x/5)%256) as u8,((y/2)%256) as u8,210,if x<320 {255}else{120}]));
    let mut png=Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(raster.as_raw(),640,360,image::ExtendedColorType::Rgba8)?;
    let mut image_exchange=exchange.clone();
    image_exchange.response_header.insert("Content-Type".into(),vec!["image/png".into()]);
    let data=crate::mitm::MitmBody {data:crate::mitm::base64::encode(&png),..Default::default()};
    let mut view=crate::mitm::hex::View::new(89,&image_exchange,&data,true)?;
    view.show_content=true;
    crate::mitm_ui::body(&app,Some(&view));
    assert!(app.get_mitm_body_image_valid());
    assert_eq!(app.get_mitm_body_mode(),2);
    frame(&app,&surface,dir,"mitm-body-image-narrow")?;
    surface.set_size(PhysicalSize::new(1176,816));
    frame(&app,&surface,dir,"mitm-body-image-wide")?;
    app.set_dark(true);
    frame(&app,&surface,dir,"mitm-body-image-dark")?;
    app.set_dark(false);
    click(373.0,150.0);
    assert_eq!(app.get_mitm_body_mode(),0);
    frame(&app,&surface,dir,"mitm-body-image-as-hex")?;
    let data=crate::mitm::MitmBody {data:crate::mitm::base64::encode(b"broken image"),..Default::default()};
    let mut view=crate::mitm::hex::View::new(90,&image_exchange,&data,true)?;
    view.show_content=true;
    crate::mitm_ui::body(&app,Some(&view));
    assert!(!app.get_mitm_body_image_valid());
    frame(&app,&surface,dir,"mitm-body-image-fallback")?;
    click(373.0,150.0);
    assert_eq!(app.get_mitm_body_mode(),0);
    frame(&app,&surface,dir,"mitm-body-broken-as-hex")?;
    crate::mitm_ui::body(&app,None);
    assert!(app.get_mitm_body_text().is_empty());
    assert!(!app.get_mitm_body_image_valid());
    assert_eq!(app.get_mitm_body_image().size().width,0);
    frame(&app,&surface,dir,"mitm-body-content-cleared")?;
    let find_text="标题😀\nPort port sport\n".to_owned()+&"正文普通行\n".repeat(1000)+"尾部Port";
    let data=crate::mitm::MitmBody {data:crate::mitm::base64::encode(find_text.as_bytes()),..Default::default()};
    let mut view=crate::mitm::hex::View::new(91,&exchange,&data,true)?;
    view.show_content=true;
    crate::mitm_ui::body(&app,Some(&view));
    app.set_page(21);
    frame(&app,&surface,dir,"mitm-find-ready")?;
    let key=|text:slint::SharedString| {
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {text:text.clone()});
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased {text});
    };
    click(400.0,300.0);
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {text:slint::platform::Key::Control.into()});
    key("f".into());
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased {text:slint::platform::Key::Control.into()});
    assert!(app.get_mitm_find_open(),"Ctrl+F must open the native finder");
    frame(&app,&surface,dir,"mitm-find-open")?;
    for ch in ["p","o","r","t"] {key(ch.into());}
    let wait_count=|count:i32| {
        let deadline=Instant::now()+std::time::Duration::from_secs(3);
        loop {
            find_controller.poll();slint::platform::update_timers_and_animations();
            if app.get_mitm_find_count()==count && !app.get_mitm_find_summary().contains("查找中") {break;}
            assert!(Instant::now()<deadline,"find result: {}",app.get_mitm_find_summary());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    wait_count(4);
    assert_eq!(app.get_mitm_find_query(),"port");
    assert_eq!(app.get_mitm_find_anchor(),find_text.find("Port").unwrap() as i32);
    frame(&app,&surface,dir,"mitm-find-default")?;
    key(slint::platform::Key::Return.into());
    assert_eq!(app.get_mitm_find_summary(),"2/4");
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {text:slint::platform::Key::Shift.into()});
    key(slint::platform::Key::Return.into());
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased {text:slint::platform::Key::Shift.into()});
    assert_eq!(app.get_mitm_find_summary(),"1/4");
    click(1072.0,228.0);
    assert_eq!(app.get_mitm_find_summary(),"4/4","previous button must wrap to the last match");
    assert_eq!(app.get_mitm_find_anchor(),find_text.rfind("Port").unwrap() as i32);
    frame(&app,&surface,dir,"mitm-find-tail")?;
    click(920.0,228.0);assert!(app.get_mitm_find_case());wait_count(2);
    frame(&app,&surface,dir,"mitm-find-case")?;
    click(956.0,228.0);assert!(app.get_mitm_find_regex());
    app.set_mitm_find_query("(?<=尾部)Port".into());app.invoke_mitm_find_event("query".into());wait_count(1);
    assert_eq!(app.get_mitm_find_anchor(),find_text.rfind("Port").unwrap() as i32);
    frame(&app,&surface,dir,"mitm-find-lookbehind")?;
    app.set_mitm_find_query("[".into());app.invoke_mitm_find_event("query".into());wait_count(0);
    assert_eq!(app.get_mitm_find_summary(),"无结果");
    frame(&app,&surface,dir,"mitm-find-invalid")?;
    app.set_mitm_find_query("^正文".into());app.invoke_mitm_find_event("query".into());wait_count(1000);
    frame(&app,&surface,dir,"mitm-find-multiline")?;
    app.set_mitm_find_regex(false);app.set_mitm_find_query("😀".into());app.invoke_mitm_find_event("query".into());wait_count(1);
    assert_eq!((app.get_mitm_find_anchor(),app.get_mitm_find_focus()),(6,10));
    surface.set_size(PhysicalSize::new(500,740));
    frame(&app,&surface,dir,"mitm-find-unicode-narrow")?;
    app.set_dark(true);frame(&app,&surface,dir,"mitm-find-narrow-dark")?;app.set_dark(false);
    key(slint::platform::Key::Escape.into());
    assert!(!app.get_mitm_find_open());assert_eq!(app.get_mitm_find_count(),0);
    assert_eq!(app.get_mitm_find_query(),"😀","closing the panel preserves the query");
    frame(&app,&surface,dir,"mitm-find-closed")?;
    surface.set_size(PhysicalSize::new(1176,816));
    frame(&app,&surface,dir,"mitm-find-reopen-ready")?;
    click(1032.0,102.0);assert!(app.get_mitm_find_open());wait_count(1);
    assert_eq!(app.get_mitm_find_query(),"😀");
    frame(&app,&surface,dir,"mitm-find-reopened")?;
    crate::mitm_ui::body(&app,None);find_controller.poll();
    assert_eq!(app.get_mitm_find_query(),"");assert_eq!(app.get_mitm_find_count(),0);
    assert_eq!(app.get_mitm_find_anchor(),-1);
    frame(&app,&surface,dir,"mitm-find-reset")?;

    // List rows use the production adapter: metadata must not diverge in previews.
    app.set_page(19);app.set_mitm_detail(Default::default());app.set_mitm_capture(true);
    surface.set_size(PhysicalSize::new(1176,816));
    let summary = |id, url:&str, status, duration, pending, error:&str| {
        serde_json::from_value::<crate::mitm::MitmExchangeSummary>(serde_json::json!({
            "id":id,"start":"2026-11-18T12:00:00Z","method":"GET","url":url,
            "status":status,"duration":duration,"pending":pending,"error":error
        })).unwrap()
    };
    let list_rows=vec![
        summary(101,"https://example.invalid/complete",200,999,false,""),
        summary(102,"https://example.invalid/waiting",0,10000,true,""),
        summary(103,"https://example.invalid/headers-ready",200,10000,true,""),
        summary(104,"https://example.invalid/a-long-path/that-must-wrap-without-covering-the-trailing-duration?fixture=yes",502,1234,false,"上游转发失败：这是用于两行错误展示的合成说明，保留实际错误内容；窄窗口也不能与右侧耗时重叠。"),
        summary(105,&format!("https://example.invalid/{}?fixture=yes","long-path-segment/".repeat(12)),204,60000,false,""),
    ];
    app.set_mitm_rows(ModelRc::new(VecModel::from(list_rows.iter().map(crate::mitm_ui::exchange_row).collect::<Vec<_>>())));
    frame(&app,&surface,dir,"mitm-list-source-light")?;
    click(400.0,176.0);
    assert!(rules.borrow().iter().any(|call| call.0=="mitm-exchange" && call.1=="101"),"row click must retain summary identity");
    assert!(app.get_mitm_detail_opened());app.invoke_mitm_detail_close();
    frame(&app,&surface,dir,"mitm-list-source-detail-closed")?;
    right(400.0,232.0);frame(&app,&surface,dir,"mitm-list-source-pending-menu")?;
    click(450.0,262.0);
    assert!(rules.borrow().iter().any(|call|call.0=="mitm-copy-link" && call.1==list_rows[1].url),"pending menu must retain its own URL");
    app.set_dark(true);frame(&app,&surface,dir,"mitm-list-source-dark")?;
    surface.set_size(PhysicalSize::new(620,740));frame(&app,&surface,dir,"mitm-list-source-narrow-dark")?;
    app.set_dark(false);frame(&app,&surface,dir,"mitm-list-source-narrow-light")?;
    app.set_mitm_rows(ModelRc::new(VecModel::from(Vec::<crate::MitmRow>::new())));
    frame(&app,&surface,dir,"mitm-list-source-empty")?;
    app.set_mitm_capture(false);frame(&app,&surface,dir,"mitm-list-source-capture-off")?;
    // Real desktop sheet geometry and modal/nested-popup behavior.
    app.set_mitm_detail_id("101".into());app.set_mitm_detail_url("https://example.invalid/sheet".into());
    app.set_mitm_detail(sample_exchange(serde_json::json!({}), b"{\"fixture\":true}", b"sheet body"));
    app.set_mitm_can_response(true);app.set_mitm_can_body(true);app.set_mitm_can_map_local(true);
    app.invoke_mitm_detail_present("101".into(),app.get_mitm_detail_url());
    for (width,expected) in [(700,360.0),(1280,512.0),(1920,560.0),(1000,400.0)] {
        surface.set_size(PhysicalSize::new(width,800));
        frame(&app,&surface,dir,&format!("mitm-sheet-width-{width}"))?;
        assert!((app.get_desktop_sheet_width()-expected).abs()<0.1);
        assert!(app.get_mitm_detail_opened());
    }
    surface.set_size(PhysicalSize::new(1280,800));frame(&app,&surface,dir,"mitm-sheet-menu-ready")?;
    click(1202.0,38.0);frame(&app,&surface,dir,"mitm-sheet-menu-nested")?;
    assert!(app.get_mitm_detail_opened(),"export menu must not replace its sheet");
    let escape=|| {for pressed in [true,false] {app.window().dispatch_event(if pressed {
        slint::platform::WindowEvent::KeyPressed {text:slint::platform::Key::Escape.into()}
    }else{slint::platform::WindowEvent::KeyReleased {text:slint::platform::Key::Escape.into()}});}};
    escape();frame(&app,&surface,dir,"mitm-sheet-menu-escaped")?;
    assert!(app.get_mitm_detail_opened(),"first Escape dismisses only the nested menu");
    assert!(app.invoke_escape_dialog());frame(&app,&surface,dir,"mitm-sheet-escaped")?;
    assert!(!app.get_mitm_detail_opened());
    app.set_mitm_rows(ModelRc::new(VecModel::from((0..200).map(|n| {let mut row=complete.clone();row.id=(n+1).to_string().into();row.title=format!("GET /background/{n}").into();row}).collect::<Vec<_>>())));
    frame(&app,&surface,dir,"mitm-sheet-scroll-ready")?;
    app.set_mitm_list_scroll_y(-500.0);frame(&app,&surface,dir,"mitm-sheet-scroll-set")?;
    assert!((app.get_mitm_list_scroll_y()+500.0).abs()<1.0);
    app.invoke_mitm_detail_present("101".into(),app.get_mitm_detail_url());frame(&app,&surface,dir,"mitm-sheet-body-request-ready")?;
    click(1024.0,186.0);assert_eq!(app.get_mitm_detail_tab(),1);
    frame(&app,&surface,dir,"mitm-sheet-body-request-tab")?;
    click(1024.0,596.0);let cancelled=app.get_mitm_body_ticket();
    assert!(!cancelled.is_empty());assert!(app.invoke_mitm_body_eligible(cancelled.clone()));
    app.invoke_mitm_detail_close();assert!(!app.invoke_mitm_body_eligible(cancelled.clone()),"closing rejects a delayed body reply");
    frame(&app,&surface,dir,"mitm-sheet-body-cancelled")?;
    app.invoke_mitm_detail_present("101".into(),app.get_mitm_detail_url());frame(&app,&surface,dir,"mitm-sheet-body-reopened")?;
    click(1184.0,186.0);assert_eq!(app.get_mitm_detail_tab(),2);
    frame(&app,&surface,dir,"mitm-sheet-body-response-tab")?;
    click(1024.0,549.0);let ticket=app.get_mitm_body_ticket();
    assert_ne!(ticket,cancelled);assert!(!app.invoke_mitm_body_eligible(cancelled));assert!(app.invoke_mitm_body_eligible(ticket.clone()));
    let mut sheet_body=crate::mitm::hex::View::new(120,&exchange,&crate::mitm::MitmBody {data:crate::mitm::base64::encode(b"sheet body"),..Default::default()},true)?;
    sheet_body.ticket=ticket.into();sheet_body.show_content=true;
    crate::mitm_ui::body(&app,Some(&sheet_body));app.invoke_mitm_body_enter();app.set_page(21);
    frame(&app,&surface,dir,"mitm-sheet-body-page")?;assert!(!app.get_mitm_detail_opened());
    click(254.0,48.0);frame(&app,&surface,dir,"mitm-sheet-body-return-initial")?;
    let restored_deadline=Instant::now()+std::time::Duration::from_millis(250);
    while (app.get_mitm_list_scroll_y()+500.0).abs()>=1.0 && Instant::now()<restored_deadline {
        slint::platform::update_timers_and_animations();std::thread::sleep(std::time::Duration::from_millis(2));
    }
    frame(&app,&surface,dir,"mitm-sheet-body-return")?;
    assert_eq!(app.get_page(),19);assert!(app.get_mitm_detail_opened());assert_eq!(app.get_mitm_detail_tab(),2);
    assert!((app.get_mitm_list_scroll_y()+500.0).abs()<1.0,"returning from body preserves list scroll");
    crate::mitm_ui::body(&app,None);assert!(app.get_mitm_detail_opened());
    app.set_mitm_detail(Default::default());app.set_mitm_detail_tab(0);app.set_mitm_detail_exists(false);
    app.set_mitm_can_response(false);app.set_mitm_can_body(false);app.set_mitm_can_map_local(false);
    frame(&app,&surface,dir,"mitm-sheet-evicted")?;
    let before=rules.borrow().len();click(100.0,300.0);frame(&app,&surface,dir,"mitm-sheet-barrier-closed")?;
    assert!(!app.get_mitm_detail_opened());assert_eq!(rules.borrow().len(),before,"barrier click must not reach the sidebar");assert_eq!(app.get_page(),19);
    app.invoke_mitm_detail_present("999".into(),"https://example.invalid/loading".into());
    frame(&app,&surface,dir,"mitm-sheet-loading")?;
    app.set_mitm_detail_id("999".into());app.set_mitm_detail_exists(true);app.set_mitm_detail(sample_exchange(serde_json::json!({"pending": true, "status": 0, "actions": []}), b"", b""));
    app.set_dark(true);frame(&app,&surface,dir,"mitm-sheet-loaded-dark")?;app.set_dark(false);
    app.set_page(6);frame(&app,&surface,dir,"mitm-sheet-navigation-away")?;assert!(!app.get_mitm_detail_opened());
    app.set_page(19);frame(&app,&surface,dir,"mitm-sheet-navigation-closed")?;
    assert!(!app.get_mitm_detail_opened(),"ordinary navigation must not resurrect a dismissed sheet");
    assert!(app.get_mitm_list_scroll_y().abs()<1.0);
    app.invoke_mitm_detail_present("999".into(),app.get_mitm_detail_url());frame(&app,&surface,dir,"mitm-sheet-runtime-ready")?;
    crate::mitm_ui::detail_session(&app,"");app.set_mitm_detail_id("".into());app.set_mitm_detail_exists(false);
    frame(&app,&surface,dir,"mitm-sheet-runtime-stopped")?;
    assert!(!app.get_mitm_detail_opened());assert!(app.get_mitm_sheet_id().is_empty());assert!(app.get_mitm_body_ticket().is_empty());


    Ok(())
}
pub fn render_configuration(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    configuration_examples(&app, &surface, dir)
}
fn configuration_examples(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    crate::configuration_ui::install_rule_search(app);
    // dialers.dart: the first proxy row and the sheet's 无.
    const DIALER_ROW: f32 = 212.0;
    const DIALER_OPTION: (f32, f32) = (900.0, 110.0);
    // The node form's field page (field-page) and its dialogs.
    const FIELD_OK: (f32, f32) = (792.0, 674.0);
    const FIELD_CANCEL: (f32, f32) = (712.0, 285.0);
    const FIELD_ROW: f32 = 197.0;
    const FIELD_DELETE: (f32, f32) = (960.0, 97.0);
    const FIELD_CONFIRM: (f32, f32) = (792.0, 225.0);
    use crate::configuration::{Extension, Resources, Rule, Script};
    // The node form handler and its core validation requests (no core here).
    let validations = Rc::new(std::cell::RefCell::new(Vec::<(String, String)>::new()));
    crate::configuration_ui::install_provider_form(app);
    // icon_sets.dart / icon.dart: sample sets drawn from a local icon cache.
    let icon_set_dir = std::env::temp_dir().join(format!("flclash-rs-preview-icon-sets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&icon_set_dir);
    crate::group_icons::install(app, icon_set_dir.clone());
    let picker = crate::icon_picker::install(app);
    crate::icon_picker::accept(app, &picker, preview_icon_sets(&icon_set_dir)?, &["qure".to_string()]);
    let filter_checks = Rc::new(std::cell::RefCell::new(Vec::<(String, [String; 2])>::new()));
    let group_form = crate::configuration_ui::install_group_form(app, picker.clone(), {
        let checks = filter_checks.clone();
        move |ticket, filters| checks.borrow_mut().push((ticket, filters))
    });
    crate::configuration_ui::install_rule_form(app);
    crate::configuration_ui::install_override_form(app);
    let proxy_form = crate::configuration_ui::install_proxy_form(app, {
        let validations = validations.clone();
        move |ticket, code| validations.borrow_mut().push((ticket, code))
    });
    *proxy_form.taken.borrow_mut() = vec!["Local".into(), "Main".into()];
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(false);
    app.set_busy(false);
    app.set_error_message("".into());
    let calls = Rc::new(std::cell::RefCell::new(Vec::<Vec<String>>::new()));
    let captured = calls.clone();
    app.on_configuration_action(move |a, b, c, d, e| {
        captured
            .borrow_mut()
            .push(vec![a.into(), b.into(), c.into(), d.into(), e.into()])
    });
    let captured = calls.clone();
    app.on_configuration_script_save(move |a, b, c, d, e| {
        captured.borrow_mut().push(vec![
            "script-save".into(),
            a.into(),
            b.into(),
            c.into(),
            d.into(),
            e.into(),
        ])
    });
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        for pressed in [true, false] {
            app.window().dispatch_event(if pressed {
                slint::platform::WindowEvent::PointerPressed {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            } else {
                slint::platform::WindowEvent::PointerReleased {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            });
        }
    };
    let resources = Resources {
        rules: vec![Rule { custom_exit: true, ..Rule::parse("DOMAIN-SUFFIX,example.invalid,MATCH")? }],
        scripts: vec![Script {
            id: "demo-script".into(),
            name: "示例转换脚本".into(),
            url: "https://example.invalid/transform.js".into(),
            content: std::sync::Arc::new("function main(config) { return config; }".into()),
            last_update: 1794268800,
            ..Default::default()
        }],
        ..Default::default()
    };
    let profile = crate::store::Profile {
        id: "1".into(),
        name: "示例订阅".into(),
        extension: Extension {
            rules: vec![
                Rule::parse("DOMAIN,service.invalid,REJECT")?,
                // added_rules.dart invalidMessageOf: a target the profile lacks.
                Rule::parse("IP-CIDR,10.0.0.0/8,旧分组,no-resolve")?,
                Rule { custom_exit: true, ..Rule::parse("DOMAIN-SUFFIX,openai.invalid,AI")? },
            ],
            // A picked target the profile no longer has shows red.
            exit_targets: std::collections::BTreeMap::from([("AI".into(), "已删除的组".into())]),
            ..Default::default()
        },
        ..Default::default()
    };
    let exits = crate::configuration::ExitContext {
        groups: vec![("Proxy".into(), "select".into()), ("Streaming".into(), "url-test".into())],
        proxies: vec![("香港 01".into(), "ss".into())],
        fallback: Some("Proxy".into()),
        error: String::new(),
        module_exits: vec![("AI".into(), vec!["AI 分流".into()])],
        loaded: true,
        mesh: Vec::new(),
    };
    crate::configuration_ui::accept(
        app,
        Some(&profile),
        &resources,
        crate::configuration::targets(b"proxies: []\nproxy-groups: [{name: Proxy}]\n"),
        &[],
    );
    crate::configuration_ui::accept_exits(app, Some(&profile), &resources, &exits);
    app.invoke_show_configuration();
    frame(app, surface, dir, "configuration-standard-light")?;
    // ExitsSection: the picker lists default, basic targets, groups, nodes.
    click(500.0, 672.0);
    frame(app, surface, dir, "configuration-exit-picker")?;
    click(800.0, 590.0);
    assert!(
        calls.borrow().iter().any(|v| v[0] == "exit-target" && v[1] == "AI" && v[2] == "Streaming"),
        "picking a group must map the exit"
    );
    click(957.0, 322.0);
    frame(app, surface, dir, "configuration-rule-editor")?;
    click(752.0, 649.0);
    assert!(
        calls
            .borrow()
            .iter()
            .any(|v| v[0] == "rule-save" && v[3] == "DOMAIN,service.invalid,REJECT"),
        "rule editor must dispatch the original structured rule"
    );
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-rule-saved")?;
    // added_rules.dart _OutboundSheet (v0.9.7): a profile rule picks its target from
    // the basic targets, the profile's groups and nodes, and the global rules' exits.
    click(1051.0, 265.0);
    frame(app, surface, dir, "configuration-rule-new")?;
    click(580.0, 389.0);
    frame(app, surface, dir, "configuration-rule-target-menu")?;
    click(770.0, 545.0);
    frame(app, surface, dir, "configuration-rule-target-picked")?;
    click(752.0, 649.0);
    assert!(
        calls.borrow().iter().any(|v| v[0] == "rule-save" && v[1] == "profile" && v[3].ends_with(",Streaming") && v[4].is_empty()),
        "a picked group is the rule's own target"
    );
    click(580.0, 389.0);
    click(770.0, 711.0);
    click(752.0, 649.0);
    assert!(
        calls.borrow().iter().any(|v| v[0] == "rule-save" && v[1] == "profile" && v[3].ends_with(",MATCH") && v[4] == "exit"),
        "a picked exit maps the rule to it"
    );
    click(679.0, 649.0);
    app.set_dark(true);
    frame(app, surface, dir, "configuration-standard-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-standard-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    let profile = crate::store::Profile {
        extension: Extension {
            mode: "script".into(),
            script_id: "demo-script".into(),
            ..profile.extension
        },
        ..profile
    };
    crate::configuration_ui::accept(
        app,
        Some(&profile),
        &resources,
        vec!["MATCH".into(), "DIRECT".into()],
        &[],
    );
    app.invoke_show_configuration();
    crate::configuration_ui::accept_exits(app, Some(&profile), &resources, &exits);
    // v0.9.4: the script row sits above the added rules, the exits below.
    frame(app, surface, dir, "configuration-extend")?;
    click(936.0, 156.0);
    frame(app, surface, dir, "configuration-extend-script-menu")?;
    click(836.0, 196.0);
    assert!(
        calls.borrow().iter().any(|v| v[0] == "script-select" && v[1].is_empty()),
        "picking none must clear the profile's script"
    );
    frame(app, surface, dir, "configuration-extend-picked")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-extend-probe")?;
    frame(app, surface, dir, "configuration-extend-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-extend-probe")?;
    click(500.0, 206.0);
    frame(app, surface, dir, "configuration-scripts")?;
    click(1070.0, 120.0);
    frame(app, surface, dir, "configuration-script-add-menu")?;
    click(980.0, 155.0);
    frame(app, surface, dir, "configuration-script-new")?;
    click(1050.0, 740.0);
    assert!(calls.borrow().iter().any(|v| v[0] == "script-save"
        && v[1].is_empty() && v[2].is_empty() && v[3].is_empty()
        && v[4] == "const main = (config) => {\n  return config;\n}"
        && v[5].is_empty()), "new scripts must use the upstream template");
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-script-list")?;
    click(1070.0, 120.0);
    frame(app, surface, dir, "configuration-script-file-menu")?;
    click(980.0, 247.0);
    assert!(calls.borrow().iter().any(|v| v[0] == "script-import-file"));
    frame(app, surface, dir, "configuration-script-list")?;
    click(1070.0, 120.0);
    frame(app, surface, dir, "configuration-script-url-menu")?;
    click(980.0, 201.0);
    frame(app, surface, dir, "configuration-script-url")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-script-url-narrow")?;
    assert!(app.invoke_escape_dialog());
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-script-list")?;
    click(969.0, 213.0);
    frame(app, surface, dir, "configuration-script-editor")?;
    click(1050.0, 740.0);
    assert!(
        calls.borrow().iter().any(|v| v[0] == "script-save"
            && v[1] == "demo-script"
            && v[4].contains("function main")
            && !v[5].is_empty()),
        "script editor must retain content and concurrency token"
    );
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-script-saved")?;
    // extend.dart: back to the page, then the global rules' switches and
    // their editor, and the added rules' quick actions.
    click(119.0, 120.0);
    frame(app, surface, dir, "configuration-extend-back")?;
    // added_rules.dart selection: right-click two rules, delete them at once.
    let right_click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Right });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Right });
    };
    let ids: Vec<String> = app.get_configuration_rules().iter().map(|r| r.id.to_string()).collect();
    right_click(500.0, 333.0);
    right_click(500.0, 509.0);
    frame(app, surface, dir, "configuration-rules-picked")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-rules-picked-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-rules-picked-restored")?;
    click(963.0, 265.0);
    frame(app, surface, dir, "configuration-rules-delete-confirm")?;
    click(1037.0, 294.0);
    let last = calls.borrow().last().unwrap().clone();
    assert_eq!(&last[..3], ["rule-delete", "profile", &format!("{},{}", ids[0], ids[2])], "both selected rules go");
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-rules-deleted")?;
    click(500.0, 585.0);
    frame(app, surface, dir, "configuration-global-switches")?;
    click(500.0, 226.0);
    frame(app, surface, dir, "configuration-global-edit")?;
    // rules.dart selection on the global rules: select all, then cancel.
    right_click(500.0, 236.0);
    frame(app, surface, dir, "configuration-global-picked")?;
    click(1075.0, 172.0);
    frame(app, surface, dir, "configuration-global-pick-cancelled")?;
    // rules.dart search: the action and the raw rule; nothing else matches.
    click(500.0, 166.0);
    for text in ["suffix", " ", "nomatch"] {
        for ch in text.chars() {
            let text: slint::SharedString = ch.to_string().into();
            app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
            app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
        }
        if text == "suffix" {
            frame(app, surface, dir, "configuration-global-search")?;
        }
    }
    frame(app, surface, dir, "configuration-global-search-empty")?;
    click(119.0, 120.0);
    click(119.0, 120.0);
    click(1007.0, 265.0);
    frame(app, surface, dir, "configuration-extend-presets")?;
    rule_set_examples(app, surface, dir, &calls, &click)?;
    let raw=b"proxies: [{name: Local, type: ss, server: example.invalid, port: 443, cipher: aes-128-gcm, password: demo}]\nproxy-groups: [{name: Main, type: select, proxies: [Local, DIRECT]}, {name: Automatic, type: url-test, proxies: [Local]}]\nrules: ['MATCH,Main']\n";
    let custom = crate::store::Profile {
        id: "2".into(),
        name: "示例自定义配置".into(),
        custom: true,
        ..Default::default()
    };
    crate::configuration_ui::accept(
        app,
        Some(&custom),
        &resources,
        crate::configuration::targets(raw),
        &[],
    );
    // custom.dart ExitsSection(modulesOnly: true): only the modules' exits.
    crate::configuration_ui::accept_exits(app, Some(&custom), &resources, &exits);
    app.set_configuration_custom_section("proxy-groups".into());
    // The worker's group context: local nodes, the profile's groups, subscriptions.
    app.set_configuration_group_context(
        serde_json::to_string(&crate::group_form::Context {
            nodes: vec![("Local".into(), "ss".into())],
            groups: vec![("Main".into(), "select".into(), vec!["Local".into(), "DIRECT".into()]), ("Automatic".into(), "url-test".into(), vec!["Local".into()])],
            providers: vec!["机场订阅".into()],
            rule_sets: vec!["ads".into()],
        })?
        .into(),
    );
    app.set_configuration_custom_token(crate::custom_profiles::token(raw).into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(
        raw,
        "proxy-groups",
    )?)));
    // custom.dart _Overview over the groups, as the worker counts it.
    let context: crate::group_form::Context = serde_json::from_str(&app.get_configuration_group_context())?;
    let overview = crate::custom_profiles::overview(&crate::store::validate_profile(raw)?, &context, &[], &[]);
    app.set_configuration_custom_overview(overview.clone());
    app.invoke_show_configuration();
    frame(app, surface, dir, "configuration-custom-groups")?;
    app.set_configuration_custom_overview(crate::CustomOverview { rule_issues: 1, dialers: 2, dialer_issue: true, ntp: true, more: 2, issues: 2, ..overview.clone() });
    frame(app, surface, dir, "configuration-custom-overview-issues")?;
    // custom.dart titleMenuItems: the name opens 重命名 / 运行配置.
    click(150.0, 68.0);
    frame(app, surface, dir, "configuration-custom-title-menu")?;
    let menu_actions = Rc::new(std::cell::RefCell::new(Vec::<(String, String)>::new()));
    {
        let menu_actions = menu_actions.clone();
        app.on_profile_action(move |id, action| menu_actions.borrow_mut().push((id.into(), action.into())));
    }
    click(140.0, 168.0);
    frame(app, surface, dir, "configuration-custom-title-menu-closed")?;
    let id = app.get_configuration_profile_id().to_string();
    assert_eq!(menu_actions.borrow().last(), Some(&(id.clone(), "preview".to_string())), "运行配置 previews this profile");
    // The runtime config it asked for opens over the editor, which stays.
    app.set_profile_document("mixed-port: 7890\nproxies: []\n".into());
    app.invoke_show_profile_document();
    frame(app, surface, dir, "configuration-custom-runtime")?;
    click(588.0, 805.0); // outside the sheet's text, on its edge
    frame(app, surface, dir, "configuration-custom-runtime-closed")?;
    // 重命名: the name dialog over the editor, saved with the new name.
    click(150.0, 68.0);
    click(140.0, 122.0);
    frame(app, surface, dir, "configuration-custom-rename")?;
    let control: slint::SharedString = slint::platform::Key::Control.into();
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: control.clone() });
    for k in ["a"] {
        let text: slint::SharedString = k.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: control });
    for ch in "家用".chars() {
        let text: slint::SharedString = ch.to_string().into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    frame(app, surface, dir, "configuration-custom-rename-typed")?;
    let enter: slint::SharedString = slint::platform::Key::Return.into();
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: enter.clone() });
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: enter });
    frame(app, surface, dir, "configuration-custom-rename-closed")?;
    assert_eq!(menu_actions.borrow().last(), Some(&(id.clone(), "rename:家用".to_string())), "重命名 saves the typed name");
    app.set_configuration_custom_overview(overview);
    // _MoreSectionsView: 拨号代理 / NTP / 域名嗅探 / 虚拟网卡 and the exits.
    app.set_configuration_custom_section("more".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(Vec::<crate::ConfigurationCustomRow>::new())));
    frame(app, surface, dir, "configuration-custom-more")?;
    app.set_configuration_custom_section("proxy-groups".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw, "proxy-groups")?)));
    click(926.0, 409.0); // edit, left of copy and delete, under the overview
    frame(app, surface, dir, "configuration-custom-group-editor")?;
    // icon.dart IconPickerView from the form's icon row: recommended first.
    app.invoke_configuration_group_form("text".into(), "icon".into(), "https://icons.example.invalid/qure/Netflix.png".into());
    frame(app, surface, dir, "icon-picker-row")?;
    app.invoke_configuration_group_form("text".into(), "name".into(), "Netflix".into());
    click(970.0, 253.0);
    frame(app, surface, dir, "icon-picker-open")?;
    app.global::<crate::IconPicker>().invoke_choose_source("qure".into());
    frame(app, surface, dir, "icon-picker-set")?;
    app.global::<crate::IconPicker>().invoke_search("o".into());
    frame(app, surface, dir, "icon-picker-search")?;
    // A popup nested in the editor closes when the window resizes, so the
    // narrow window opens it again.
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "icon-picker-narrow-form")?;
    click(292.0, 295.0);
    frame(app, surface, dir, "icon-picker-narrow")?;
    app.global::<crate::IconPicker>().invoke_choose_source("recommended".into());
    frame(app, surface, dir, "icon-picker-narrow-recommended")?;
    app.set_dark(true);
    frame(app, surface, dir, "icon-picker-narrow-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "icon-picker-restored")?;
    click(970.0, 253.0);
    app.global::<crate::IconPicker>().invoke_choose_source("qure".into());
    frame(app, surface, dir, "icon-picker-reopened")?;
    click(158.0, 510.0);
    frame(app, surface, dir, "icon-picker-chosen")?;
    let code: serde_yaml::Value = serde_yaml::from_str(&app.invoke_configuration_group_form("text".into(), "name".into(), "Main".into())).unwrap();
    assert_eq!(code["icon"].as_str(), Some("https://icons.example.invalid/qure/GitHub.png"), "a tile sets the icon");
    app.invoke_configuration_group_form("text".into(), "icon".into(), "".into());
    // A smart group (v0.9.7) takes a tolerance.
    app.invoke_configuration_group_form("choice".into(), "type".into(), "smart".into());
    app.invoke_configuration_group_form("add".into(), "".into(), "tolerance".into());
    frame(app, surface, dir, "configuration-custom-group-form-smart")?;
    // groups.dart: options apply to the type; a load-balance group offers its strategy.
    let code: serde_yaml::Value = serde_yaml::from_str(&app.invoke_configuration_group_form("choice".into(), "type".into(), "load-balance".into())).unwrap();
    assert_eq!(code["type"], "load-balance");
    app.invoke_configuration_group_form("add".into(), "".into(), "strategy".into());
    app.invoke_configuration_group_form("add".into(), "".into(), "provider:机场订阅".into());
    app.invoke_configuration_group_form("move".into(), "run:2".into(), "1".into());
    frame(app, surface, dir, "configuration-custom-group-form-edited")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-group-form-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-custom-group-form-restored")?;
    // members.dart: a row drags from anywhere on it, the others make room,
    // and Escape puts it back.
    let drag = |kind: &str, x: f32, y: f32| {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(match kind {
            "down" => WindowEvent::PointerPressed { position, button: PointerEventButton::Left },
            "up" => WindowEvent::PointerReleased { position, button: PointerEventButton::Left },
            _ => WindowEvent::PointerMoved { position },
        });
    };
    let members = || -> Vec<String> {
        app.get_configuration_group_rows().iter().filter(|r| r.kind == "member").map(|r| r.title.to_string()).collect()
    };
    let before = members();
    let first = 318.0;
    drag("move", 600.0, first);
    drag("down", 600.0, first);
    drag("move", 600.0, first + 60.0);
    drag("move", 600.0, first + 80.0);
    frame(app, surface, dir, "configuration-custom-group-dragging")?;
    assert!(app.invoke_escape_dialog(), "Escape cancels the drag first");
    drag("up", 600.0, first + 80.0);
    assert_eq!(members(), before);
    drag("down", 600.0, first);
    drag("move", 600.0, first + 80.0);
    drag("up", 600.0, first + 80.0);
    assert_eq!(members(), [before[1].clone(), before[2].clone(), before[0].clone()]);
    frame(app, surface, dir, "configuration-custom-group-dragged")?;
    drag("down", 600.0, first + 92.0);
    drag("move", 600.0, first - 200.0);
    drag("up", 600.0, first - 200.0);
    assert_eq!(members(), before, "past the end stops at the first place");
    // SortHandle._handleKey: a lifted row follows the up and down keys.
    let sorting = app.global::<crate::DragSort>();
    let key = |key: slint::platform::Key| {
        let text: slint::SharedString = key.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    };
    sorting.set_lifted_index(0);
    sorting.set_lifted_list("members".into());
    frame(app, surface, dir, "configuration-custom-group-lifted")?;
    for _ in 0..3 {
        key(slint::platform::Key::DownArrow);
        frame(app, surface, dir, "configuration-custom-group-lifted-moved")?;
    }
    assert_eq!(members(), [before[1].clone(), before[2].clone(), before[0].clone()], "the focus stays with the row");
    assert_eq!(sorting.get_lifted_index(), 2);
    assert!(app.invoke_escape_dialog() && sorting.get_lifted_list().is_empty());
    key(slint::platform::Key::UpArrow);
    app.invoke_configuration_group_form("move".into(), "run:2".into(), "0".into());
    assert_eq!(members(), before, "a row put down stays");
    // _scheduleFilterCheck: only a filter asks the core, 400 ms later, and
    // only the latest reply shows.
    assert!(filter_checks.borrow().is_empty());
    let unfiltered = app.invoke_configuration_group_form("text".into(), "name".into(), "Main".into());
    app.invoke_configuration_group_form("open".into(), "Main".into(), format!("{unfiltered}filter: (HK\n").into());
    std::thread::sleep(std::time::Duration::from_millis(450));
    frame(app, surface, dir, "configuration-custom-group-filter-checking")?;
    let (ticket, filters) = filter_checks.borrow().last().cloned().expect("the filter is checked as it changes");
    assert_eq!(filters, ["(HK".to_string(), String::new()]);
    let reply = |ticket: &str, issue: &str| vec![ticket.to_string(), "filters".into(), issue.to_string(), String::new()];
    group_form.accept(app, &reply("0", "stale"));
    assert_eq!(app.get_configuration_group_filter_issue(), "");
    group_form.accept(app, &reply(&ticket, "筛选不是有效的正则：missing closing )"));
    frame(app, surface, dir, "configuration-custom-group-filter-issue")?;
    app.invoke_configuration_group_form("remove".into(), "filter:0".into(), "".into());
    assert_eq!(app.get_configuration_group_filter_issue(), "");
    click(1050.0, 740.0);
    let save = calls.borrow().iter().rev().find(|v| v[0] == "custom-save").cloned().expect("group form saves its code");
    let saved: serde_yaml::Value = serde_yaml::from_str(&save[2]).unwrap();
    assert_eq!(saved["name"], "Main");
    assert_eq!(saved["proxies"], serde_yaml::from_str::<serde_yaml::Value>("[Local, DIRECT]").unwrap());
    assert_eq!(saved["use"][0], "机场订阅");
    assert_eq!(saved["use-position"]["机场订阅"], 1);
    assert_eq!(saved["strategy"], "consistent-hashing");
    assert!(!save[3].is_empty(), "the edit token goes with the save");
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-custom-group-saved")?;
    // rules.dart: the rule list marks what the profile lacks; the form edits one.
    let rules_raw = b"proxies: []
proxy-groups: [{name: Main, type: select, proxies: [DIRECT]}]
rules: ['DOMAIN-SUFFIX,example.invalid,Main', 'RULE-SET,lost,REJECT', 'NETWORK,icmp,Main', 'MATCH,Main']
";
    let context = crate::group_form::Context { groups: vec![("Main".into(), "select".into(), vec![])], rule_sets: vec!["ads".into()], ..Default::default() };
    let mut rule_rows = crate::custom_profiles::view(rules_raw, "rules")?;
    for row in &mut rule_rows {
        if let Some(issue) = crate::rule_form::issue(&row.yaml, &context) {
            row.members = "invalid".into();
            row.kind = issue.into();
        }
    }
    // The proxy list as links, and the question before one goes.
    app.set_configuration_custom_section("proxies".into());
    frame(app, surface, dir, "configuration-custom-proxies-list")?;
    app.invoke_configuration_link_reply(
        "list".into(),
        "links".into(),
        "trojan://fixture@a.invalid:443#Node%20A\ntrojan://fixture@b.invalid:443#Node%20B".into(),
        "".into(),
    );
    frame(app, surface, dir, "configuration-custom-proxies-quick")?;
    app.invoke_configuration_link_reply(
        "list".into(),
        "replaced".into(),
        "以下代理将被删除：Node B。改了名字的行按新代理处理，自定义配置中对被删除代理的引用会标为缺失。确定应用吗？".into(),
        "".into(),
    );
    frame(app, surface, dir, "configuration-custom-proxies-quick-confirm")?;
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-custom-proxies-quick-closed")?;
    app.set_configuration_custom_section("rules".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(rule_rows)));
    frame(app, surface, dir, "configuration-custom-rules")?;
    // ListEditorPage: right-click selects, select all takes the visible rows.
    {
        let right_click = |x: f32, y: f32| {
            let position = slint::LogicalPosition::new(x, y);
            app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Right });
            app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Right });
        };
        let typed = |text: &str| {
            for ch in text.chars() {
                let text: slint::SharedString = ch.to_string().into();
                app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
                app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
            }
        };
        right_click(500.0, 273.0);
        right_click(500.0, 425.0);
        frame(app, surface, dir, "configuration-custom-rules-picked")?;
        click(1029.0, 119.0);
        frame(app, surface, dir, "configuration-custom-rules-all")?;
        click(1075.0, 119.0);
        // Search: the action and the raw rule; drag handles hide meanwhile.
        assert!(app.invoke_find_dialog(), "Ctrl+F is the page's search");
        frame(app, surface, dir, "configuration-custom-rules-find")?;
        typed("match");
        frame(app, surface, dir, "configuration-custom-rules-search")?;
        right_click(500.0, 273.0);
        click(983.0, 119.0);
        let request = calls.borrow().last().unwrap().clone();
        assert_eq!(&request[..2], ["custom-delete-preview", "3"], "only the visible selection is deleted");
        app.invoke_configuration_saved();
        let backspace: slint::SharedString = slint::platform::Key::Backspace.into();
        click(500.0, 204.0);
        for _ in 0..5 {
            app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: backspace.clone() });
            app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: backspace.clone() });
        }
        typed("nomatch");
        frame(app, surface, dir, "configuration-custom-rules-search-empty")?;
        for _ in 0..7 {
            app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: backspace.clone() });
            app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: backspace.clone() });
        }
        frame(app, surface, dir, "configuration-custom-rules-search-cleared")?;
        // EdgeDraggingAutoScroller: a row held past the list's edge scrolls
        // it, and the drag outlives the row the long list unloads.
        let rows = app.get_configuration_custom_rows();
        let mut raw = String::from("proxies: []\nproxy-groups: [{name: Main, type: select, proxies: [DIRECT]}]\nrules:\n");
        for i in 0..60 {
            raw.push_str(&format!("  - DOMAIN,host-{i}.invalid,Main\n"));
        }
        app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw.as_bytes(), "rules")?)));
        frame(app, surface, dir, "configuration-custom-rules-long")?;
        let sorting = app.global::<crate::DragSort>();
        let pointer = |kind: &str, y: f32| {
            use slint::platform::{PointerEventButton, WindowEvent};
            let position = slint::LogicalPosition::new(1065.0, y);
            app.window().dispatch_event(match kind {
                "down" => WindowEvent::PointerPressed { position, button: PointerEventButton::Left },
                "up" => WindowEvent::PointerReleased { position, button: PointerEventButton::Left },
                _ => WindowEvent::PointerMoved { position },
            });
        };
        let wait = |until: &dyn Fn() -> bool| {
            for _ in 0..400 {
                if until() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                slint::platform::update_timers_and_animations();
                surface.request_redraw();
                let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(1176, 816);
                surface.draw_if_needed(|renderer| {
                    renderer.render(pixels.make_mut_slice(), 1176);
                });
            }
            false
        };
        pointer("move", 273.0);
        pointer("down", 273.0);
        pointer("move", 790.0);
        assert_eq!(sorting.get_list(), "custom", "the handle was pressed");
        assert!(wait(&|| sorting.get_to() >= 20), "the held row scrolls the list");
        frame(app, surface, dir, "configuration-custom-rules-long-dragging")?;
        pointer("move", 500.0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        frame(app, surface, dir, "configuration-custom-rules-long-held")?;
        let to = sorting.get_to();
        frame(app, surface, dir, "configuration-custom-rules-long-still")?;
        assert_eq!(sorting.get_to(), to, "away from the edge the list rests");
        pointer("up", 500.0);
        let request = calls.borrow().last().unwrap().clone();
        assert_eq!(&request[..3], ["custom-move", "0", &to.to_string()], "the unloaded row still moves");
        assert!(!request[3].is_empty(), "with its token");
        assert!(wait(&|| sorting.get_list().is_empty()), "a refused move puts the row back");
        // Where the list stopped decides where its handles are.
        for y in [500.0, 525.0, 550.0, 475.0] {
            pointer("move", y);
            pointer("down", y);
            if sorting.get_list() == "custom" {
                break;
            }
            pointer("up", y);
        }
        pointer("move", 100.0);
        assert!(wait(&|| sorting.get_to() == 0), "and up again");
        assert!(app.invoke_escape_dialog(), "Escape lets go of it");
        pointer("up", 100.0);
        assert_eq!(calls.borrow().last().unwrap()[..3], request[..3], "nothing more is sent");
        // _SortHandleState.didUpdateWidget: a row the keys move stays in view.
        sorting.set_reveal_step(76.0);
        sorting.set_reveal_top(900.0);
        sorting.set_lifted_index(12);
        sorting.set_lifted_list("custom".into());
        sorting.set_reveal(sorting.get_reveal() + 1);
        frame(app, surface, dir, "configuration-custom-rules-long-revealed")?;
        sorting.set_lifted_list("".into());
        app.set_configuration_custom_rows(rows);
        frame(app, surface, dir, "configuration-custom-rules-short")?;
    }
    click(925.0, 263.0);
    frame(app, surface, dir, "configuration-custom-rule-form")?;
    // rules.dart _handleSelectedType: the types over what they match.
    click(600.0, 157.0);
    frame(app, surface, dir, "configuration-custom-rule-types")?;
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "configuration-custom-rule-types-left")?;
    // _handleSelectedTarget: sections, each target under its kind.
    click(600.0, 204.0);
    frame(app, surface, dir, "configuration-custom-rule-targets")?;
    assert!(app.invoke_escape_dialog());
    app.invoke_configuration_rule_form("choice".into(), "action".into(), "RULE-SET".into());
    app.invoke_configuration_rule_form("choice".into(), "rule-set".into(), "ads".into());
    let code = app.invoke_configuration_rule_form("toggle".into(), "src".into(), "true".into());
    assert_eq!(code.as_str(), "RULE-SET,ads,Main,src");
    frame(app, surface, dir, "configuration-custom-rule-form-set")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-rule-form-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-custom-rule-form-restored")?;
    app.invoke_configuration_saved();
    // RulePresetSheet and the list's quick edit.
    click(880.0, 120.0); // the overview's 导入 is not on this page
    frame(app, surface, dir, "configuration-custom-rule-presets")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-rule-presets-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-custom-rule-presets-restored")?;
    click(900.0, 80.0);
    click(900.0, 366.0);
    frame(app, surface, dir, "configuration-custom-rule-presets-chosen")?;
    click(1119.0, 777.0);
    let presets = calls.borrow().iter().rev().find(|v| v[0] == "custom-rule-presets").cloned().expect("presets dispatch");
    assert_eq!(presets[1], "block-quic,lan-direct,");
    app.invoke_configuration_saved();
    click(970.0, 120.0);
    frame(app, surface, dir, "configuration-custom-rule-quick")?;
    // showQuickEdit: Escape asks about a changed text, and stays on a second.
    let popups = || slint::private_unstable_api::re_exports::WindowInner::from_pub(app.window()).active_popups().len();
    let open = popups();
    click(500.0, 300.0);
    let text: slint::SharedString = "#".into();
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "configuration-custom-rule-quick-asked")?;
    assert_eq!(popups(), open, "a changed text is asked about");
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "configuration-custom-rule-quick-kept")?;
    assert_eq!(popups(), open);
    let backspace: slint::SharedString = slint::platform::Key::Backspace.into();
    // Not a double click, which would pick a word.
    std::thread::sleep(std::time::Duration::from_millis(700));
    click(500.0, 300.0);
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: backspace.clone() });
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: backspace });
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "configuration-custom-rule-quick-left")?;
    assert_eq!(popups(), open - 1, "an unchanged one closes");
    app.invoke_configuration_saved();
    // override.dart pages: NTP and the sniffer.
    let settings_raw = b"proxies: []
proxy-groups: [{name: Main, type: select, proxies: [DIRECT]}]
rules: ['MATCH,Main']
sniffer: {enable: true, sniff: {TLS: {ports: ['443']}}, skip-domain: ['+.push.apple.com']}
";
    app.set_configuration_custom_section("sniffer".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::override_rows(settings_raw, "sniffer")?)));
    frame(app, surface, dir, "configuration-custom-sniffer")?;
    click(1053.0, 212.0);
    frame(app, surface, dir, "configuration-custom-sniffer-form")?;
    app.invoke_configuration_override_form("add".into(), "".into(), "sniff.HTTP".into());
    let code: serde_yaml::Value = serde_yaml::from_str(&app.invoke_configuration_override_form("choice".into(), "sniff.HTTP:destination".into(), "已关闭".into())).unwrap();
    assert_eq!(code["sniff"]["HTTP"]["override-destination"], false);
    frame(app, surface, dir, "configuration-custom-sniffer-form-edited")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-sniffer-form-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-custom-sniffer-form-restored")?;
    click(1050.0, 740.0);
    let save = calls.borrow().iter().rev().find(|v| v[0] == "custom-save").cloned().unwrap();
    assert_eq!(save[1], "sniffer");
    assert!(save[2].contains("override-destination: false"), "{}", save[2]);
    app.invoke_configuration_saved();
    app.set_configuration_custom_section("ntp".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::override_rows(settings_raw, "ntp")?)));
    frame(app, surface, dir, "configuration-custom-ntp")?;
    click(1053.0, 212.0);
    app.invoke_configuration_override_form("add".into(), "".into(), "port".into());
    app.invoke_configuration_override_form("text".into(), "port".into(), "70000".into());
    frame(app, surface, dir, "configuration-custom-ntp-form-issue")?;
    app.invoke_configuration_saved();
    // dialers.dart: the named local proxies and each one's dialer sheet.
    let dialer_raw: serde_yaml::Value = serde_yaml::from_str("proxy-groups: [{name: Main, type: select, proxies: [HK-01, JP-02]}, {name: Chain, type: fallback, proxies: [JP-02]}]")?;
    let dialer_local: Vec<(String, String)> = [("HK-01", "ss"), ("JP-02", "vmess"), ("SG-03", "trojan")].iter().map(|(n, k)| (n.to_string(), k.to_string())).collect();
    let dialer_map = std::collections::HashMap::from([("HK-01".to_string(), "Chain".to_string()), ("JP-02".to_string(), "Gone".to_string())]);
    app.set_configuration_custom_section("dialers".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::proxy_dialers::rows(&dialer_raw, &dialer_local, &dialer_map, "t"))));
    frame(app, surface, dir, "configuration-custom-dialers")?;
    click(400.0, DIALER_ROW);
    frame(app, surface, dir, "configuration-custom-dialers-sheet")?;
    click(DIALER_OPTION.0, DIALER_OPTION.1);
    let pick = calls.borrow().iter().rev().find(|v| v[0] == "custom-dialer").cloned().unwrap();
    assert_eq!(&pick[1..4], ["HK-01", "", "t"]);
    frame(app, surface, dir, "configuration-custom-dialers-picked")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-dialers-narrow")?;
    click(200.0, DIALER_ROW + 66.0 + 42.0);
    frame(app, surface, dir, "configuration-custom-dialers-sheet-narrow")?;
    // Pulled up, it has the sheet under it shrink back.
    let wheel = |delta_y: f32| {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(200.0, 345.0), delta_x: 0.0, delta_y });
        std::thread::sleep(std::time::Duration::from_millis(700));
        slint::platform::update_timers_and_animations();
    };
    wheel(-60.0);
    assert!(app.global::<crate::Sheets>().get_cover() > 0.99);
    frame(app, surface, dir, "configuration-custom-dialers-sheet-tall")?;
    wheel(60.0);
    // Picking the current dialer only closes the sheet.
    let sent = calls.borrow().len();
    click(200.0, 588.0);
    assert_eq!(calls.borrow().len(), sent);
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-custom-dialers-restored")?;
    let dns_raw = b"proxies: []
rules: ['MATCH,DIRECT']
dns: {enable: true, enhanced-mode: fake-ip, nameserver: ['223.5.5.5'], nameserver-policy: {'geosite:cn': '223.5.5.5'}, fallback-filter: {geoip: false}}
";
    app.set_configuration_custom_section("dns".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::override_rows(dns_raw, "dns")?)));
    frame(app, surface, dir, "configuration-custom-dns")?;
    click(330.0, 118.0);
    frame(app, surface, dir, "configuration-custom-sections-open")?;
    click(330.0, 700.0);
    frame(app, surface, dir, "configuration-custom-sections-closed")?;
    click(1053.0, 212.0);
    frame(app, surface, dir, "configuration-custom-dns-form")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-dns-form-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-custom-dns-form-restored")?;
    // ListEditView / MapEditView: a copy saved, reset or discarded on leaving.
    let override_value = |key: &str| app.get_configuration_override_rows().iter().find(|r| r.key == key).map(|r| r.value.to_string()).unwrap_or_default();
    let tab = || {
        let text: slint::SharedString = slint::platform::Key::Tab.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    };
    let type_text = |s: &str| {
        for ch in s.chars() {
            let text: slint::SharedString = ch.to_string().into();
            app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
            app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
        }
    };
    let enter = || {
        let text: slint::SharedString = slint::platform::Key::Return.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    };
    click(900.0, 291.0);
    frame(app, surface, dir, "configuration-override-policy-page")?;
    click(1048.0, 96.0);
    type_text("geosite:cn");
    tab();
    type_text("1.1.1.1");
    enter();
    frame(app, surface, dir, "configuration-override-policy-exists")?;
    let replace = |x: f32, y: f32, value: &str| {
        click(x, y);
        let control: slint::SharedString = slint::platform::Key::Control.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: control.clone() });
        type_text("a");
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: control });
        type_text(value);
    };
    replace(560.0, 205.0, "+.example.invalid");
    replace(560.0, 279.0, "1.1.1.1");
    enter();
    frame(app, surface, dir, "configuration-override-policy-added")?;
    assert_eq!(override_value("nameserver-policy"), "geosite:cn: 223.5.5.5", "the form waits for the page's save");
    click(126.0, 96.0);
    frame(app, surface, dir, "configuration-override-policy-save")?;
    click(FIELD_CONFIRM.0, FIELD_CONFIRM.1);
    frame(app, surface, dir, "configuration-override-policy-saved")?;
    assert!(override_value("nameserver-policy").contains("+.example.invalid: 1.1.1.1"), "{}", override_value("nameserver-policy"));
    // _handleReset, then back with nothing changed leaves at once.
    click(900.0, 337.0);
    click(1048.0, 96.0);
    type_text("1.1.1.1");
    enter();
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-override-list-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-override-list-changed")?;
    click(873.0, 96.0);
    frame(app, surface, dir, "configuration-override-list-reset")?;
    click(FIELD_CONFIRM.0, FIELD_CONFIRM.1);
    click(126.0, 96.0);
    frame(app, surface, dir, "configuration-override-list-left")?;
    assert_eq!(override_value("nameserver"), "223.5.5.5");
    app.invoke_configuration_saved();
    app.set_configuration_custom_section("proxies".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(
        raw, "proxies",
    )?)));
    frame(app, surface, dir, "configuration-custom-nodes")?;
    click(1006.0, 247.0);
    frame(app, surface, dir, "configuration-delete-dependency-pending")?;
    let request = calls.borrow().last().unwrap().clone();
    assert_eq!(request[0], "custom-delete-preview");
    assert!(!calls.borrow().iter().any(|c| c[0] == "custom-delete"));
    let warning = "Local 仍被 示例自定义配置、另一个配置 使用，删除后这些配置会异常。确定删除吗？";
    app.invoke_configuration_delete_ready("other".into(), "proxies".into(), request[1].as_str().into(), request[2].as_str().into(), request[3].as_str().into(), warning.into());
    frame(app, surface, dir, "configuration-delete-wrong-profile-ignored")?;
    assert!(!app.get_configuration_delete_accepted());
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), request[1].as_str().into(), request[2].as_str().into(), request[3].as_str().into(), warning.into());
    frame(app, surface, dir, "configuration-delete-dependency-light")?;
    assert!(app.get_configuration_delete_accepted());
    app.set_dark(true);
    frame(app, surface, dir, "configuration-delete-dependency-dark")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-delete-dependency-narrow")?;
    click(212.0, 336.0);
    frame(app, surface, dir, "configuration-delete-dependency-cancelled")?;
    assert!(!calls.borrow().iter().any(|c| c[0] == "custom-delete"));
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), request[1].as_str().into(), request[2].as_str().into(), request[3].as_str().into(), warning.into());
    frame(app, surface, dir, "configuration-delete-duplicate-ignored")?;
    assert!(!app.get_configuration_delete_accepted());
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-delete-ready-again")?;
    click(1006.0, 247.0);
    frame(app, surface, dir, "configuration-delete-second-pending")?;
    let request = calls.borrow().last().unwrap().clone();
    assert_eq!(request[0], "custom-delete-preview");
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), request[1].as_str().into(), request[2].as_str().into(), request[3].as_str().into(), warning.into());
    frame(app, surface, dir, "configuration-delete-second-confirm")?;
    assert!(app.get_configuration_delete_accepted());
    click(1030.0, 294.0);
    frame(app, surface, dir, "configuration-delete-dispatched")?;
    assert!(calls.borrow().iter().any(|c| c[0] == "custom-delete" && c[1] == request[1] && c[2] == request[2]));
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-delete-saved")?;
    click(1006.0, 247.0);
    frame(app, surface, dir, "configuration-delete-before-close")?;
    let request = calls.borrow().last().unwrap().clone();
    assert_eq!(request[0], "custom-delete-preview");
    click(1074.0, 70.0);
    frame(app, surface, dir, "configuration-delete-view-closed")?;
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), request[1].as_str().into(), request[2].as_str().into(), request[3].as_str().into(), warning.into());
    frame(app, surface, dir, "configuration-delete-late-after-close-ignored")?;
    assert!(!app.get_configuration_delete_accepted());
    app.invoke_show_configuration();
    frame(app, surface, dir, "configuration-delete-view-reopened")?;
    // custom_proxies.dart / groups.dart selection: right-click starts it,
    // the bar offers delete and select all.
    let right_click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Right });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Right });
    };
    app.set_configuration_custom_section("proxies".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw, "proxies")?)));
    frame(app, surface, dir, "configuration-pick-none")?;
    right_click(500.0, 247.0);
    frame(app, surface, dir, "configuration-pick-one")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-pick-one-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-pick-restored")?;
    let deletes = || calls.borrow().iter().filter(|c| c[0] == "custom-delete").count();
    let deletes_before = deletes();
    click(983.0, 119.0);
    let request = calls.borrow().last().unwrap().clone();
    assert_eq!(&request[..2], ["custom-delete-preview", "0"], "the bar deletes the selected keys");
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), "0".into(), request[2].as_str().into(), request[3].as_str().into(), "确定删除选中的代理吗？".into());
    frame(app, surface, dir, "configuration-pick-delete-confirm")?;
    assert!(app.get_configuration_delete_accepted());
    click(965.0, 294.0);
    assert_eq!(deletes(), deletes_before, "cancel sends nothing");
    click(1075.0, 119.0);
    frame(app, surface, dir, "configuration-pick-cancelled")?;
    frame(app, surface, dir, "configuration-import-ready")?;
    // custom.dart import menu: URL / file, replace confirmation and notice.
    // The menu is on the overview, beside the groups' 添加.
    app.set_configuration_custom_section("proxy-groups".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw, "proxy-groups")?)));
    let calls_before = calls.borrow().len();
    click(974.0, 350.0);
    frame(app, surface, dir, "configuration-import-menu")?;
    click(987.0, 403.0);
    frame(app, surface, dir, "configuration-import-url")?;
    click(1037.0, 274.0);
    assert_eq!(calls.borrow().len(), calls_before, "an empty URL must not import");
    click(500.0, 190.0);
    for ch in "https://example.invalid/custom.yaml".chars() {
        let text: slint::SharedString = ch.to_string().into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    frame(app, surface, dir, "configuration-import-url-filled")?;
    click(1037.0, 274.0);
    let token = app.get_configuration_custom_token().to_string();
    assert!(
        calls.borrow().iter().any(|c| c[0] == "custom-import-url"
            && c[1] == "https://example.invalid/custom.yaml"
            && c[2] == token),
        "URL import must dispatch the address and the edit token"
    );
    app.set_configuration_importing(true);
    frame(app, surface, dir, "configuration-importing")?;
    click(974.0, 350.0);
    frame(app, surface, dir, "configuration-importing-menu-blocked")?;
    app.set_configuration_importing(false);
    click(974.0, 350.0);
    click(987.0, 449.0);
    assert!(
        calls.borrow().iter().any(|c| c[0] == "custom-import-file" && c[2] == token),
        "file import must dispatch the edit token"
    );
    let replace = "导入会替换此配置现有的策略组、规则和设置";
    app.invoke_configuration_import_prompt("confirm".into(), replace.into(), "n1".into());
    frame(app, surface, dir, "configuration-import-confirm-light")?;
    app.set_dark(true);
    frame(app, surface, dir, "configuration-import-confirm-dark")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-import-confirm-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(false);
    frame(app, surface, dir, "configuration-import-confirm-restored")?;
    click(955.0, 274.0);
    frame(app, surface, dir, "configuration-import-cancelled")?;
    assert!(calls.borrow().iter().any(|c| c[0] == "custom-import-cancel" && c[1] == "n1"));
    assert!(!calls.borrow().iter().any(|c| c[0] == "custom-import-confirm"));
    app.invoke_configuration_import_prompt("confirm".into(), replace.into(), "n2".into());
    click(1037.0, 274.0);
    frame(app, surface, dir, "configuration-import-confirmed")?;
    assert!(calls.borrow().iter().any(|c| c[0] == "custom-import-confirm" && c[1] == "n2"));
    let notice = "自定义配置不支持子规则，已丢弃 2 条 SUB-RULE 规则";
    app.invoke_configuration_import_prompt("notice".into(), notice.into(), "".into());
    frame(app, surface, dir, "configuration-import-notice")?;
    let before_notice = calls.borrow().len();
    click(1037.0, 274.0);
    frame(app, surface, dir, "configuration-import-notice-closed")?;
    assert_eq!(calls.borrow().len(), before_notice, "the notice only closes");
    app.set_configuration_custom_section("proxies".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw, "proxies")?)));
    // custom_proxies.dart _EditCustomProxyView as a native form.
    let row_y = |key: &str| -> f32 {
        let mut top = 101.0;
        for row in app.get_configuration_proxy_rows().iter() {
            let height = match row.kind.as_str() {
                "header" => 34.0,
                "pem" => 112.0,
                _ => 44.0,
            };
            if row.key == key {
                return top + height / 2.0;
            }
            top += height + 2.0;
        }
        panic!("no form row {key}");
    };
    let has = |key: &str| app.get_configuration_proxy_rows().iter().any(|r| r.key == key);
    let keys = |keys: &[&str]| {
        for k in keys {
            let text: slint::SharedString = (*k).into();
            app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
            app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
        }
    };
    let select_all = || {
        let control: slint::SharedString = slint::platform::Key::Control.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: control.clone() });
        keys(&["a"]);
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: control });
    };
    click(970.0, 247.0);
    frame(app, surface, dir, "configuration-proxy-form")?;
    assert!(has("password") && has("cipher") && !has("uuid"), "an ss form shows its own fields");
    click(575.0, row_y("add"));
    frame(app, surface, dir, "configuration-proxy-add-open")?;
    click(300.0, 303.0);
    frame(app, surface, dir, "configuration-proxy-add-picked")?;
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "configuration-proxy-option-added")?;
    assert!(
        app.get_configuration_proxy_rows().iter().any(|r| r.key == "udp-over-tcp" && r.removable && r.value == "true"),
        "an added toggle option starts on and can be removed"
    );
    click(107.0, row_y("udp-over-tcp"));
    frame(app, surface, dir, "configuration-proxy-option-removed")?;
    assert!(!has("udp-over-tcp"));
    click(650.0, row_y("type"));
    frame(app, surface, dir, "configuration-proxy-type-open")?;
    // A list of ten or more has a search, which Ctrl+F reaches.
    assert!(app.invoke_find_dialog());
    frame(app, surface, dir, "configuration-proxy-type-find")?;
    keys(&["v", "m", "e", "s", "s"]);
    frame(app, surface, dir, "configuration-proxy-type-found")?;
    assert!(app.invoke_escape_dialog(), "Escape clears the search first");
    frame(app, surface, dir, "configuration-proxy-type-cleared")?;
    assert!(app.invoke_find_dialog());
    frame(app, surface, dir, "configuration-proxy-type-find")?;
    keys(&["v", "m", "e", "s", "s"]);
    frame(app, surface, dir, "configuration-proxy-type-found")?;
    click(300.0, 194.0);
    frame(app, surface, dir, "configuration-proxy-vmess")?;
    assert!(has("uuid") && has("alterId") && !has("password"), "vmess reads uuid and alterId, not a password");
    // _ProxyValuesView: a list field opens a page of its own.
    app.invoke_configuration_proxy_form("add".into(), "".into(), "alpn".into());
    frame(app, surface, dir, "configuration-proxy-alpn-row")?;
    click(900.0, row_y("alpn"));
    frame(app, surface, dir, "configuration-proxy-field-page")?;
    let value_of = |key: &str| app.get_configuration_proxy_rows().iter().find(|r| r.key == key).map(|r| r.value.to_string()).unwrap_or_default();
    let enter = || {
        let text: slint::SharedString = slint::platform::Key::Return.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    };
    // showListEntryDialog: one value, not one already listed.
    click(1048.0, 96.0);
    frame(app, surface, dir, "configuration-proxy-field-add")?;
    keys(&["h", "2"]);
    enter();
    frame(app, surface, dir, "configuration-proxy-field-added")?;
    assert_eq!(value_of("alpn"), "h2", "the entry goes straight into the form");
    click(1048.0, 96.0);
    keys(&["h", "2"]);
    enter();
    frame(app, surface, dir, "configuration-proxy-field-exists")?;
    assert_eq!(value_of("alpn"), "h2");
    click(FIELD_CANCEL.0, FIELD_CANCEL.1);
    // showListQuickEdit: one value a line.
    click(982.0, 96.0);
    frame(app, surface, dir, "configuration-proxy-field-quick")?;
    keys(&["x"]);
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "configuration-proxy-field-quick-asked")?;
    assert!(app.invoke_escape_dialog(), "and back to editing");
    frame(app, surface, dir, "configuration-proxy-field-quick-kept")?;
    click(500.0, 400.0);
    select_all();
    keys(&["h", "3"]);
    enter();
    keys(&["h", "t", "t", "p", "/", "1", ".", "1"]);
    click(FIELD_OK.0, FIELD_OK.1);
    frame(app, surface, dir, "configuration-proxy-field-quick-applied")?;
    assert_eq!(value_of("alpn"), "h3
http/1.1");
    // ListEditorPage selection and delete.
    let right_click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Right });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Right });
    };
    right_click(400.0, FIELD_ROW);
    frame(app, surface, dir, "configuration-proxy-field-picked")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-proxy-field-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-proxy-field-restored")?;
    click(FIELD_DELETE.0, FIELD_DELETE.1);
    frame(app, surface, dir, "configuration-proxy-field-delete")?;
    click(FIELD_CONFIRM.0, FIELD_CONFIRM.1);
    frame(app, surface, dir, "configuration-proxy-field-deleted")?;
    assert_eq!(value_of("alpn"), "http/1.1");
    click(126.0, 96.0);
    frame(app, surface, dir, "configuration-proxy-field-closed")?;
    assert!(app.get_configuration_proxy_rows().iter().any(|r| r.key == "alpn" && r.value == "http/1.1"));
    click(900.0, row_y("name"));
    select_all();
    keys(&["M", "a", "i", "n"]);
    frame(app, surface, dir, "configuration-proxy-duplicate")?;
    assert!(app.get_configuration_proxy_issues().contains("名称 Main 已被其他代理或策略组使用"));
    assert!(app.get_configuration_proxy_rows().iter().any(|r| r.key == "name" && r.invalid));
    select_all();
    keys(&["V", "m"]);
    assert_eq!(app.get_configuration_proxy_issues(), "");
    app.set_dark(true);
    frame(app, surface, dir, "configuration-proxy-form-dark")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-proxy-form-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(false);
    // The editor re-anchors one tick after the resize.
    frame(app, surface, dir, "configuration-proxy-form-restored")?;
    click(1050.0, 76.0);
    frame(app, surface, dir, "configuration-proxy-code")?;
    assert!(!calls.borrow().last().is_some_and(|c| c[0] == "share-link-encode"));
    click(1050.0, 76.0);
    frame(app, surface, dir, "configuration-proxy-form-again")?;
    assert!(has("uuid"), "the form reopens from the edited code");
    // _validate: debounced requests carry the current code; only the latest
    // reply counts, and a core issue blocks saving (showSaveBlocked).
    // The request goes out 400 ms after the last change.
    std::thread::sleep(std::time::Duration::from_millis(450));
    frame(app, surface, dir, "configuration-proxy-validating")?;
    let (ticket, code) = validations.borrow().last().cloned().expect("the form asks the core to validate");
    assert!(code.contains("name: Vm") && code.contains("type: vmess"));
    let reply = |t: &str, v: &str| vec![t.to_string(), "validate".into(), v.to_string(), String::new()];
    proxy_form.accept(app, &reply(&ticket, "missing uuid"));
    proxy_form.accept(app, &reply("0", "stale reply"));
    assert_eq!(app.get_configuration_proxy_core_issue(), "内核无法解析该代理：missing uuid");
    let before_save = calls.borrow().len();
    click(1050.0, 740.0);
    frame(app, surface, dir, "configuration-proxy-save-blocked")?;
    assert_eq!(calls.borrow().len(), before_save, "a core issue blocks saving: {:?}", calls.borrow().last());
    proxy_form.accept(app, &reply(&ticket, ""));
    assert_eq!(app.get_configuration_proxy_core_issue(), "");
    click(1050.0, 740.0);
    let saved = calls.borrow().last().unwrap().clone();
    assert_eq!(saved[0], "custom-save", "the form saves through custom-save");
    let code: serde_yaml::Value = serde_yaml::from_str(&saved[2])?;
    assert_eq!(code["name"], "Vm");
    assert_eq!(code["type"], "vmess");
    // withType keeps a cipher vmess also accepts (upstream custom_state_test).
    assert_eq!(code["cipher"], "aes-128-gcm");
    assert_eq!(code["alterId"], 0);
    assert!(code.get("password").is_none());
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-proxy-saved")?;
    // custom_proxy_pem_field.dart: OpenVPN's CA certificate, pasted whole.
    click(970.0, 247.0);
    app.invoke_configuration_proxy_form("choice".into(), "type".into(), "openvpn".into());
    app.invoke_configuration_proxy_form("pem".into(), "ca".into(), "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----".into());
    app.invoke_configuration_proxy_form("add".into(), "".into(), "cert".into());
    frame(app, surface, dir, "configuration-proxy-openvpn")?;
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(600.0, 400.0),
        delta_x: 0.0,
        delta_y: -1200.0,
    });
    frame(app, surface, dir, "configuration-proxy-openvpn-end")?;
    assert!(
        app.get_configuration_proxy_rows().iter().any(|r| r.key == "ca" && r.kind == "pem" && r.value.contains("MIIB")),
        "OpenVPN's CA is a certificate field"
    );
    assert!(has("cert"), "an added client certificate gets a row");
    app.invoke_configuration_saved();
    // _handleQuickEdit: the node's link, edited and read back through the core.
    click(970.0, 247.0);
    click(972.0, 76.0);
    let encode = calls.borrow().last().unwrap().clone();
    assert_eq!(encode[0], "share-link-encode", "quick edit asks the core for the node's link");
    assert!(encode[2].contains("name: Local"));
    let own = "ss://YWVzLTEyOC1nY206Zml4dHVyZQ@example.invalid:443#Local";
    app.invoke_configuration_link_reply(encode[1].as_str().into(), "encode".into(), own.into(), "".into());
    frame(app, surface, dir, "configuration-proxy-link")?;
    let before_link = calls.borrow().len();
    click(1027.0, 308.0);
    assert_eq!(calls.borrow().len(), before_link, "an unchanged link only closes");
    frame(app, surface, dir, "configuration-proxy-link-closed")?;
    click(972.0, 76.0);
    let encode = calls.borrow().last().unwrap().clone();
    app.invoke_configuration_link_reply(encode[1].as_str().into(), "encode".into(), own.into(), "".into());
    frame(app, surface, dir, "configuration-proxy-link-reopened")?;
    click(580.0, 220.0);
    select_all();
    keys(&["t", "r", "o", "j", "a", "n", ":", "/", "/", "x"]);
    click(1027.0, 308.0);
    let decode = calls.borrow().last().unwrap().clone();
    assert_eq!(decode[0], "share-link-decode");
    assert_eq!(decode[2], "trojan://x");
    assert_eq!(decode[4], "Local", "the node's own name is not taken");
    app.invoke_configuration_link_reply(decode[1].as_str().into(), "decode".into(), "".into(), "无法从链接中读取代理".into());
    frame(app, surface, dir, "configuration-proxy-link-error")?;
    app.invoke_configuration_link_reply(decode[1].as_str().into(), "decode".into(), "name: Local
type: trojan
server: b.invalid
port: 443
password: p
".into(), "".into());
    frame(app, surface, dir, "configuration-proxy-link-applied")?;
    assert!(has("password") && !has("cipher"), "the form reopens with the link's trojan node");
    assert!(
        app.get_configuration_proxy_rows().iter().any(|r| r.key == "server" && r.value == "b.invalid"),
        "the decoded server reaches the form"
    );
    // The form's own 删除 (action section): dependency-checked, confirmed
    // over the editor, which stays open when cancelled.
    let deletes = || calls.borrow().iter().filter(|c| c[0] == "custom-delete").count();
    let deletes_before = deletes();
    click(300.0, row_y("delete"));
    let preview = calls.borrow().last().unwrap().clone();
    assert_eq!(preview[0], "custom-delete-preview", "the form delete asks for dependencies first");
    let users = "Local 仍被 示例自定义配置 使用，删除后这些配置会异常。确定删除吗？";
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), preview[1].as_str().into(), preview[2].as_str().into(), preview[3].as_str().into(), users.into());
    frame(app, surface, dir, "configuration-proxy-delete-confirm")?;
    assert!(app.get_configuration_delete_accepted());
    app.set_dark(true);
    frame(app, surface, dir, "configuration-proxy-delete-dark")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-proxy-delete-narrow")?;
    frame(app, surface, dir, "configuration-proxy-delete-narrow-settled")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(false);
    frame(app, surface, dir, "configuration-proxy-delete-restored")?;
    frame(app, surface, dir, "configuration-proxy-delete-restored-settled")?;
    click(927.0, 288.0);
    frame(app, surface, dir, "configuration-proxy-delete-cancelled")?;
    assert_eq!(deletes(), deletes_before, "cancelling sends no delete");
    assert!(has("delete"), "cancelling keeps the editor open");
    click(300.0, row_y("delete"));
    let preview = calls.borrow().last().unwrap().clone();
    app.invoke_configuration_delete_ready("2".into(), "proxies".into(), preview[1].as_str().into(), preview[2].as_str().into(), preview[3].as_str().into(), users.into());
    frame(app, surface, dir, "configuration-proxy-delete-again")?;
    click(1007.0, 288.0);
    let deleted = calls.borrow().last().unwrap().clone();
    assert_eq!(deleted[0], "custom-delete");
    assert_eq!((deleted[1].as_str(), deleted[2].as_str()), (preview[1].as_str(), preview[2].as_str()));
    app.invoke_configuration_saved();
    frame(app, surface, dir, "configuration-proxy-deleted")?;
    app.set_dark(true);
    frame(app, surface, dir, "configuration-custom-dark")?;
    app.set_dark(false);
    // An open menu closes before its window changes size: the overview's
    // import menu, over the dialog.
    app.set_configuration_custom_section("proxy-groups".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw, "proxy-groups")?)));
    click(974.0, 350.0);
    frame(app, surface, dir, "configuration-custom-import-menu-open")?;
    let menus = || slint::private_unstable_api::re_exports::WindowInner::from_pub(app.window()).active_popups().len();
    let open = menus();
    crate::hotkeys::ui::close_menus(app);
    assert_eq!(menus() + 1, open, "only the menu closes, not the dialog under it");
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "configuration-custom-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "configuration-before-close")?;
    click(1074.0, 70.0);
    frame(app, surface, dir, "configuration-closed")?;
    // The app-wide DNS / 虚拟网卡 / 内核 override pages on 进阶配置.
    let tools = Rc::new(std::cell::RefCell::new(Vec::<Vec<String>>::new()));
    app.on_tool_action({
        let tools = tools.clone();
        move |a, b, c, d, e| tools.borrow_mut().push([a, b, c, d, e].iter().map(|s| s.to_string()).collect())
    });
    let overrides = "mode: rule
dns:
  enable: true
  enhanced-mode: fake-ip
  nameserver: ['223.5.5.5', 'tls://1.1.1.1']
tun:
  mtu: 1500
  strict-route: true
ipv6: true
";
    app.set_override_text(overrides.into());
    app.set_page(11);
    // mitmTakeover: a module replacing the listed nameserver.
    crate::configuration_ui::set_takeover(app, crate::mitm::network::Takeover {
        keys: vec![(crate::mitm::network::Key::Nameserver, "示例模块".into())],
        ..Default::default()
    });
    for page in ["dns", "tun", "general"] {
        app.set_app_override_page(page.into());
        app.set_app_override_code(app.invoke_app_override_form("open".into(), page.into(), overrides.into()));
        frame(app, surface, dir, &format!("advanced-override-{page}"))?;
    }
    app.set_app_override_page("dns".into());
    app.set_app_override_code(app.invoke_app_override_form("open".into(), "dns".into(), overrides.into()));
    app.invoke_app_override_form("add".into(), "".into(), "listen".into());
    app.invoke_app_override_form("text".into(), "listen".into(), "bad".into());
    frame(app, surface, dir, "advanced-override-dns-issue")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "advanced-override-dns-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.invoke_app_override_form("text".into(), "listen".into(), "0.0.0.0:1053".into());
    frame(app, surface, dir, "advanced-override-dns-fixed")?;
    // The app-wide pages open list fields on the same ListEditView page.
    // No tab bar since v0.9.7 split the advanced page up (8fbbe3a).
    click(1000.0, 331.0);
    frame(app, surface, dir, "advanced-override-field-page")?;
    click(1142.0, 34.0);
    for ch in "9.9.9.9".chars() {
        let text: slint::SharedString = ch.to_string().into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    let text: slint::SharedString = slint::platform::Key::Return.into();
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    frame(app, surface, dir, "advanced-override-field-added")?;
    assert!(!app.get_app_override_code().contains("9.9.9.9"), "the page keeps a copy until saved");
    click(740.0, 34.0);
    frame(app, surface, dir, "advanced-override-field-save")?;
    click(1110.0, 162.0);
    frame(app, surface, dir, "advanced-override-field-saved")?;
    assert!(app.get_app_override_code().contains("9.9.9.9"), "{}", app.get_app_override_code());
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "advanced-override-field-narrow-probe")?;
    click(300.0, 341.0);
    frame(app, surface, dir, "advanced-override-field-narrow")?;
    click(40.0, 110.0);
    frame(app, surface, dir, "advanced-override-field-left")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    click(680.0, 374.0);
    frame(app, surface, dir, "advanced-override-dns-add-open")?;
    let rows = app.get_app_override_rows().iter().count();
    click(850.0, 252.0);
    frame(app, surface, dir, "advanced-override-dns-add-picked")?;
    assert_eq!(app.get_app_override_rows().iter().count(), rows + 1, "the pick is a row already");
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "advanced-override-dns-add-closed")?;
    app.set_dark(true);
    app.set_app_override_page("tun".into());
    app.set_app_override_code(app.invoke_app_override_form("open".into(), "tun".into(), overrides.into()));
    frame(app, surface, dir, "advanced-override-tun-dark")?;
    app.set_dark(false);
    // network.dart's desktop rows on the 网络 tab.
    app.set_app_override_page("network".into());
    app.set_net_bypass(crate::network::DEFAULT_BYPASS_DOMAIN.join("
").into());
    app.set_net_bypass_takeover("已被模块 示例模块 覆盖".into());
    frame(app, surface, dir, "advanced-network")?;
    app.set_net_bypass_takeover("".into());
    click(1037.0, 703.0);
    frame(app, surface, dir, "advanced-network-stack-open")?;
    click(600.0, 760.0);
    frame(app, surface, dir, "advanced-network-stack-closed")?;
    app.set_net_interface_mode("自定义".into());
    app.set_net_interface_name("以太网".into());
    frame(app, surface, dir, "advanced-network-custom-interface")?;
    for _ in 0..8 {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(680.0, 500.0), delta_x: 0.0, delta_y: -120.0 });
    }
    frame(app, surface, dir, "advanced-network-scrolled")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "advanced-network-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(true);
    frame(app, surface, dir, "advanced-network-dark")?;
    app.set_dark(false);
    let before = tools.borrow().len();
    for _ in 0..8 {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(680.0, 500.0), delta_x: 0.0, delta_y: 120.0 });
    }
    frame(app, surface, dir, "advanced-network-top")?;
    let _ = before;
    // v0.9.4 PacModeItem / PacScriptItem.
    app.set_net_pac_script(crate::system_proxy::DEFAULT_PAC_SCRIPT.into());
    app.set_net_pac_mode(true);
    frame(app, surface, dir, "advanced-network-pac")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "advanced-network-pac-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(true);
    frame(app, surface, dir, "advanced-network-pac-dark")?;
    app.set_dark(false);
    app.set_net_pac_mode(false);
    // theme.dart: pure black, the font picker and the text scale.
    let families = crate::platform::system_font_families();
    assert!(families.len() > 10, "DirectWrite should list the installed fonts");
    app.set_font_families(ModelRc::new(VecModel::from(families.iter().map(|f| slint::SharedString::from(f.as_str())).collect::<Vec<_>>())));
    app.set_page(8);
    frame(app, surface, dir, "theme-page")?;
    app.set_dark(true);
    app.global::<crate::Appearance>().set_pure_black(true);
    frame(app, surface, dir, "theme-page-pure-black")?;
    app.set_page(6);
    frame(app, surface, dir, "tools-pure-black")?;
    app.global::<crate::Appearance>().set_pure_black(false);
    app.set_dark(false);
    app.set_page(8);
    // The font row, below the theme colours.
    surface.set_size(PhysicalSize::new(1176, 1700));
    click(680.0, 1540.0);
    frame(app, surface, dir, "theme-font-picker")?;
    click(20.0, 1290.0);
    let face = families.iter().find(|f| f.as_str() == "SimSun" || f.as_str() == "Consolas").cloned().unwrap_or_else(|| families[0].clone());
    app.set_font_family(face.as_str().into());
    frame(app, surface, dir, "theme-font-applied")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_font_family("".into());
    app.set_text_scale_custom(true);
    app.set_text_scale_value(1.4);
    app.global::<crate::Appearance>().set_text_scale(1.4);
    frame(app, surface, dir, "theme-scale-140")?;
    for page in [0, 6, 9] {
        app.set_page(page);
        frame(app, surface, dir, &format!("scale-140-page-{page}"))?;
    }
    app.set_page(11);
    app.set_app_override_page("dns".into());
    app.set_app_override_code(app.invoke_app_override_form("open".into(), "dns".into(), overrides.into()));
    frame(app, surface, dir, "scale-140-advanced-dns")?;
    surface.set_size(PhysicalSize::new(380, 740));
    app.set_page(8);
    frame(app, surface, dir, "theme-scale-140-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.global::<crate::Appearance>().set_text_scale(1.0);
    app.set_text_scale_custom(false);
    // list.dart _GroupIcon and dashboard proxy_groups.dart: inline SVG,
    // inline PNG, a downloaded icon and the monogram fallback.
    let icon_dir = std::env::temp_dir().join(format!("flclash-rs-preview-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&icon_dir);
    crate::group_icons::install(app, icon_dir.clone());
    let encode = |bytes: &[u8]| -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
            for i in 0..4 {
                out.push(if i <= chunk.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            }
        }
        out
    };
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="#e5484d"/><path d="M7 12h10M12 7v10" stroke="white" stroke-width="2.4"/></svg>"##;
    let png = {
        let img = image::RgbaImage::from_fn(96, 96, |x, y| image::Rgba([(x * 2) as u8, 120, (y * 2) as u8, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    };
    let remote = "https://icons.example.invalid/streaming.png";
    std::fs::create_dir_all(crate::group_icons::cache_path(&icon_dir, remote).parent().unwrap())?;
    std::fs::write(crate::group_icons::cache_path(&icon_dir, remote), &png)?;
    let svg_src = format!("data:image/svg+xml;base64,{}", encode(svg));
    let png_src = format!("data:image/png;base64,{}", encode(&png));
    let icon_groups = [("节点选择", svg_src.as_str()), ("流媒体", remote), ("自动选择", png_src.as_str()), ("漏网之鱼", ""), ("未下载", "https://icons.example.invalid/missing.png")];
    app.set_proxy_layout("列表".into());
    app.set_page(1);
    for style in ["色块", "纯图标"] {
        app.set_proxy_icon(style.into());
        crate::apply_proxy_groups(
            app,
            icon_groups
                .iter()
                .map(|(name, icon)| crate::proxies::Group {
                    name: name.to_string(),
                    kind: "Selector".into(),
                    now: "DIRECT".into(),
                    count: 2,
                    expanded: false,
                    selectable: true,
                    initial: crate::dashboard::monogram(name),
                    icon: icon.to_string(),
                    nodes: Vec::new(),
                })
                .collect(),
        );
        frame(app, surface, dir, if style == "色块" { "group-icons-filled" } else { "group-icons-plain" })?;
    }
    app.set_group_summary(ModelRc::new(VecModel::from(
        icon_groups
            .iter()
            .map(|(name, icon)| crate::SummaryGroup { name: (*name).into(), now: "DIRECT".into(), initial: crate::dashboard::monogram(name).into(), icon: (*icon).into(), timed_out: false })
            .collect::<Vec<_>>(),
    )));
    app.set_page(0);
    frame(app, surface, dir, "group-icons-dashboard")?;
    let _ = std::fs::remove_dir_all(&icon_dir);
    app.set_page(9);
    frame(app, surface, dir, "general-core-override-entry")?;
    for _ in 0..6 {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(680.0, 500.0), delta_x: 0.0, delta_y: -120.0 });
    }
    frame(app, surface, dir, "general-core-override-entry-scrolled")?;
    // resources.dart (v0.9.4): the geo auto update switch and interval.
    app.set_page(12);
    app.set_resource_rows(ModelRc::new(VecModel::from(resource_examples())));
    crate::install_general_input_check(app);
    frame(app, surface, dir, "resources-auto-update")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "resources-auto-update-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    let press = |x: f32, y: f32, button| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    press(600.0, 290.0, slint::platform::PointerEventButton::Right);
    frame(app, surface, dir, "resources-row-menu")?;
    press(1100.0, 780.0, slint::platform::PointerEventButton::Left);
    press(600.0, 290.0, slint::platform::PointerEventButton::Left);
    frame(app, surface, dir, "resources-geo-url")?;
    app.set_page(11);
    app.set_app_override_page("custom".into());
    frame(app, surface, dir, "profile-resources")?;
    app.set_page(11);
    // Record physical keys without registering any desktop shortcuts.
    use crate::hotkeys::{Action as HotAction, Binding, Modifier};
    use slint::winit_030::winit::keyboard::KeyCode;
    let existing = Binding {
        action: HotAction::View,
        key: 0x70004,
        modifiers: std::collections::BTreeSet::from([Modifier::Control, Modifier::Alt]),
    };
    let mut hotkeys = crate::hotkeys::ui::Controller::new(app, vec![existing.clone()], false);
    app.set_page(17);
    hotkeys.open(app, HotAction::Mode.id() as i32);
    hotkeys.physical(app, KeyCode::ControlLeft, true);
    hotkeys.physical(app, KeyCode::AltLeft, true);
    hotkeys.physical(app, KeyCode::KeyA, true);
    assert!(app.get_hotkey_can_save());
    assert!(app.get_hotkey_note().contains("显示/隐藏"));
    frame(app, surface, dir, "hotkey-conflict-recorder")?;
    let (_, saved) = hotkeys.finish(app, "save").unwrap();
    let transferred = crate::hotkeys::with_binding(&[existing], HotAction::Mode, saved).unwrap();
    assert_eq!(transferred.len(), 1);
    assert_eq!(transferred[0].action, HotAction::Mode);
    hotkeys.update(app, transferred);
    hotkeys.physical(app, KeyCode::ControlLeft, false);
    hotkeys.physical(app, KeyCode::AltLeft, false);
    hotkeys.physical(app, KeyCode::KeyA, false);
    hotkeys.open(app, HotAction::Mode.id() as i32);
    hotkeys.physical(app, KeyCode::KeyB, true);
    assert!(!app.get_hotkey_can_save());
    frame(app, surface, dir, "hotkey-invalid-recorder")?;
    assert!(hotkeys.finish(app, "save").is_none());
    hotkeys.physical(app, KeyCode::Escape, true);
    assert!(!app.get_hotkey_recording());
    assert_eq!(hotkeys.rows().iter().filter(|r| r.bound).count(), 1);
    hotkeys.open(app, HotAction::Mode.id() as i32);
    assert_eq!(
        hotkeys.finish(app, "remove").unwrap(),
        (HotAction::Mode, None)
    );
    hotkeys.shutdown(app);
    let _ = std::fs::remove_dir_all(&icon_set_dir);
    // Escape steps back and Ctrl+F opens the page's search, then its focus.
    // Escape closes one open dialog at a time, and no more than are open.
    let dialogs = || slint::private_unstable_api::re_exports::WindowInner::from_pub(app.window()).active_popups().len();
    let open = dialogs();
    assert!(open > 0, "the geo link's dialog was still open");
    for left in (0..open).rev() {
        assert!(app.invoke_escape_dialog());
        assert_eq!(dialogs(), left);
    }
    assert!(!app.invoke_escape_dialog() && !app.invoke_find_dialog());
    // WindowHeaderActions' pin.
    click(198.0, 30.0);
    assert!(app.get_window_pinned());
    frame(app, surface, dir, "window-pinned")?;
    click(198.0, 30.0);
    assert!(!app.get_window_pinned());
    app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(0.0, 0.0) });
    app.set_page(26);
    assert!(app.invoke_find_shortcut() && app.get_hosts_searching());
    frame(app, surface, dir, "shortcut-find-hosts")?;
    assert!(app.invoke_find_shortcut());
    assert!(app.invoke_escape_back() && !app.get_hosts_searching());
    assert_eq!(app.get_page(), 26);
    for page in [9, 6] {
        assert!(app.invoke_escape_back());
        assert_eq!(app.get_page(), page);
    }
    assert!(!app.invoke_escape_back() && !app.invoke_find_shortcut(), "a page of the sidebar has nowhere to go");
    // advanced.dart: the shared proxies, with no profile behind them.
    app.set_configuration_custom(false);
    app.set_configuration_profile_id("".into());
    app.set_configuration_profile_name("".into());
    app.set_configuration_custom_section("proxies".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(crate::custom_profiles::view(raw, "proxies")?)));
    app.set_configuration_tab("proxies".into());
    let same = |a: &str, b: &str| -> std::io::Result<bool> {
        Ok(std::fs::read(dir.join(format!("{a}.bmp")))? == std::fs::read(dir.join(format!("{b}.bmp")))?)
    };
    frame(app, surface, dir, "escape-page")?;
    app.invoke_show_configuration();
    frame(app, surface, dir, "shared-proxies")?;
    // Escape leaves the editor, then the dialog under it.
    click(969.0, 313.0);
    frame(app, surface, dir, "escape-editor")?;
    assert!(!same("escape-editor", "shared-proxies")?, "the editor opened");
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "escape-editor-left")?;
    assert!(app.invoke_escape_dialog());
    frame(app, surface, dir, "escape-dialog-left")?;
    assert!(same("escape-dialog-left", "escape-page")?);
    app.invoke_show_configuration();
    frame(app, surface, dir, "shared-proxies")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "shared-proxies-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    Ok(())
}
fn render_startup_error(app: &AppWindow, surface: &Rc<MinimalSoftwareWindow>, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    app.set_startup_error("设置文件损坏，请检查 settings.json\nexpected value at line 1 column 1".into());
    frame(app, surface, dir, "startup-error")?;
    app.set_startup_error_confirming(true);
    frame(app, surface, dir, "startup-error-clear")?;
    app.set_startup_error_confirming(false);
    app.set_startup_error_notice("复制成功".into());
    app.set_dark(true);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "startup-error-dark-narrow")?;
    assert!(!app.invoke_escape_back() && !app.invoke_find_shortcut());
    app.set_dark(false);
    app.set_startup_error("".into());
    Ok(())
}
fn resource_examples() -> Vec<crate::ResourceRow> {
    let resource = |id: &str, section: &str, title: &str, detail: &str, chip: &str, updating: bool| crate::ResourceRow {
        id: id.into(),
        section: section.into(),
        title: title.into(),
        detail: detail.into(),
        url: "https://example.invalid/file".into(),
        chip: chip.into(),
        updating,
        editable: id.starts_with("geo:"),
    };
    vec![
        resource("geo:MMDB", "Geo", "MMDB", "3 天前", "8.2 MB", false),
        resource("geo:ASN", "", "ASN", "3 天前", "9.6 MB", true),
        resource("geo:GEOIP", "", "GEOIP", "刚刚", "18.1 MB", false),
        resource("geo:GEOSITE", "", "GEOSITE", "未知", "", false),
        resource("icon-set:1", "图标集", "示例图标集", "2 小时前", "312", false),
        resource("app-rules:2", "规则集", "中国大陆 IP", "22 小时前", "64 KB", false),
        resource("app-rules:3", "", "Apple 服务：名称很长的规则集合会在末尾省略而不是把右侧的大小挤出去", "1 个月前", "3.1 KB", false),
        resource("script:1", "脚本", "示例脚本", "刚刚", "1.2 KB", false),
    ]
}
pub fn render_layout(dir: &Path, source: &Path) -> Result<(), Box<dyn std::error::Error>> {
    render_inner(dir, Some(source))
}
fn render_inner(dir: &Path, source: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    let _dashboard = crate::dashboard_ui::install(&app, Default::default(), |_| {});
    let (log_commands, log_receive) = std::sync::mpsc::sync_channel(8);
    let log_controller = crate::log_ui::install(&app, log_commands, Default::default());
    surface.set_size(PhysicalSize::new(1176, 816));
    dashboard_cards(&app);
    app.show()?;
    // Resources: a core provider, and shared sets (a remote one syncs).
    app.set_connected(true);
    app.set_resource_rows(ModelRc::new(VecModel::from(resource_examples())));
    for dark in [false, true] {
        app.set_dark(dark);
        for (page, name) in [
            "dashboard",
            "proxies",
            "profiles",
            "connections",
            "rules",
            "logs",
            "tools",
            "core-settings",
            "theme",
            "general",
            "backup",
            "advanced",
            "resources",
            "about",
            "disclaimer",
            "recent-requests",
            "dns-queries",
        ]
        .iter()
        .enumerate()
        {
            app.set_page(page as i32);
            slint::platform::update_timers_and_animations();
            surface.request_redraw();
            let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(1176, 816);
            surface.draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), 1176);
            });
            let file = dir.join(format!(
                "{name}-{}.bmp",
                if dark { "dark" } else { "light" }
            ));
            write_bmp(&file, pixels.as_slice(), 1176, 816)?;
        }
    }
    app.set_dark(false);
    app.set_page(9);
    for dark in [false, true] {
        app.set_dark(dark);
        app.set_mitm_enabled(true);
        app.set_mitm_hosts("api.example.com\n- private.example.com\n*.internal.test".into());
        app.set_mitm_capture(true);
        app.set_mitm_trusted(true);
        app.set_mitm_fingerprint(
            "AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:\
             AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89"
                .into(),
        );
        app.set_mitm_rows(ModelRc::new(VecModel::from(vec![
            crate::MitmRow {
                id: "12".into(),
                title: "GET /api/items".into(),
                subtitle: "200 · 32 ms · ↑120 B ↓1.2 KB".into(),
                tail: "12:01:02".into(),
                failed: false,
                ..Default::default()
            },
            crate::MitmRow {
                id: "11".into(),
                title: "POST /login".into(),
                subtitle: "错误 · 15 ms · ↑340 B ↓0 B".into(),
                tail: "12:00:58".into(),
                failed: true,
                ..Default::default()
            },
        ])));
        // The MITM section of 进阶配置 and its sub-pages (advanced.dart, mitm.dart).
        let theme = if dark { "dark" } else { "light" };
        crate::mitm_hosts_ui::install(&app);
        {
            use crate::mitm::reader::{HostPage, HostSection, Line};
            let line = |text: &str, issue: Option<&str>, excluded| Line { text: text.into(), issue: issue.map(Into::into), excluded, ..Default::default() };
            crate::mitm_hosts_ui::set_read(&app, &std::sync::Arc::new(HostPage {
                issues: [("bad host".to_string(), "invalid host \"bad host\"".to_string())].into(),
                sections: vec![
                    HostSection { title: "视频去广告".into(), rows: vec![line("video.example.com", None, false), line("login.example.com:443", None, true), line("wrong host", Some("invalid host \"wrong host\""), false)], unread: None },
                    HostSection { title: "读不出的模块".into(), rows: vec![], unread: Some("内核未能读取 MITM 模块".into()) },
                ],
            }));
        }
        crate::mitm_hosts_ui::set_lines(&app, &["api.example.com".into(), "-private.example.com".into(), "*.internal.test".into(), "bad host".into()]);
        app.set_mitm_subject("FlClash CA 1A2B3C4D".into());
        app.set_mitm_not_after("2036-11-25".into());
        app.set_mitm_capture_entries("1000".into());
        app.set_mitm_capture_options(ModelRc::new(VecModel::from(
            ["500", "1000", "2000", "5000", "10000", "20000"].map(slint::SharedString::from).to_vec(),
        )));
        app.set_mitm_capture_footer("记录“主机名”中列出的主机的请求，在交换记录中查看。记录只保存在内存中。".into());
        app.set_mitm_capture_limit_desc("达到此条数或占满 64 MB 内存后，先丢弃最早的记录。每段内容只保留前 4 MB。".into());
        app.set_mitm_quic_block(true);
        app.set_mitm_by_core(!dark);
        app.set_page(6);
        frame(&app, &surface, dir, &format!("mitm-tools-{theme}"))?;
        app.invoke_open_mitm_certificate();
        frame(&app, &surface, dir, &format!("mitm-certificate-{theme}"))?;
        app.set_mitm_trusted(false);
        surface.set_size(PhysicalSize::new(380, 740));
        frame(&app, &surface, dir, &format!("mitm-certificate-untrusted-narrow-{theme}"))?;
        app.set_mitm_trusted(true);
        surface.set_size(PhysicalSize::new(1176, 816));
        frame(&app, &surface, dir, &format!("mitm-certificate-again-{theme}"))?;
        app.set_mitm_certificate_asking("remove".into());
        frame(&app, &surface, dir, &format!("mitm-certificate-remove-{theme}"))?;
        assert!(app.invoke_escape_dialog());
        assert!(app.invoke_escape_dialog());
        frame(&app, &surface, dir, &format!("mitm-certificate-closed-{theme}"))?;
        app.set_page(18);
        frame(&app, &surface, dir, &format!("mitm-{theme}"))?;
        app.set_mitm_trusted(false);
        frame(&app, &surface, dir, &format!("mitm-options-untrusted-{theme}"))?;
        app.set_mitm_trusted(true);
        app.set_page(22);
        frame(&app, &surface, dir, &format!("mitm-capture-{theme}"))?;
        app.set_page(23);
        frame(&app, &surface, dir, &format!("mitm-hosts-{theme}"))?;
        if !dark {
            // ListEditorPage: searching, sorting and a selection.
            app.set_mitm_host_sorting(true);
            frame(&app, &surface, dir, "mitm-hosts-sorting")?;
            app.set_mitm_host_sorting(false);
            app.set_mitm_host_searching(true);
            app.set_mitm_host_query("example".into());
            app.invoke_mitm_host("search".into(), "example".into(), "".into());
            frame(&app, &surface, dir, "mitm-hosts-search")?;
            app.invoke_mitm_host("search".into(), "nothing".into(), "".into());
            app.set_mitm_host_query("nothing".into());
            frame(&app, &surface, dir, "mitm-hosts-no-match")?;
            app.set_mitm_host_query("".into());
            app.set_mitm_host_searching(false);
            app.invoke_mitm_host("search".into(), "".into(), "".into());
            app.invoke_mitm_host("toggle".into(), "1".into(), "".into());
            frame(&app, &surface, dir, "mitm-hosts-selected")?;
            app.invoke_mitm_host("clear".into(), "".into(), "".into());
            surface.set_size(PhysicalSize::new(380, 740));
            frame(&app, &surface, dir, "mitm-hosts-narrow")?;
            app.set_mitm_line_title("视频去广告".into());
            app.set_mitm_line_text("wrong host".into());
            app.set_mitm_line_issue("invalid host \"wrong host\"".into());
            app.invoke_open_mitm_line();
            frame(&app, &surface, dir, "mitm-hosts-line-narrow")?;
            assert!(app.invoke_escape_dialog());
            surface.set_size(PhysicalSize::new(1176, 816));
            let press = |x: f32, y: f32| {
                let position = slint::LogicalPosition::new(x, y);
                let button = slint::platform::PointerEventButton::Left;
                app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
                app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
            };
            press(1142.0, 104.0);
            frame(&app, &surface, dir, "mitm-hosts-add-menu")?;
            press(1088.0, 176.0);
            app.set_mitm_host_edit_value("api.example.com".into());
            press(751.0, 288.0);
            frame(&app, &surface, dir, "mitm-hosts-entry-exists")?;
            press(665.0, 288.0);
            frame(&app, &surface, dir, "mitm-hosts-entry-closed")?;
        }
        if !dark {
            surface.set_size(PhysicalSize::new(380, 740));
            app.set_page(6);
            frame(&app, &surface, dir, "mitm-tools-narrow")?;
            app.set_page(18);
            frame(&app, &surface, dir, "mitm-options-narrow")?;
            app.set_page(22);
            frame(&app, &surface, dir, "mitm-capture-narrow")?;
            surface.set_size(PhysicalSize::new(1176, 816));
            app.set_mitm_fingerprint("".into());
            app.set_page(18);
            frame(&app, &surface, dir, "mitm-options-no-certificate")?;
            app.set_mitm_fingerprint("AB:CD:EF:01".into());
            // The confirmations: turning decryption on, regenerating and the
            // trusted certificate's details.
            let press = |x: f32, y: f32| {
                let position = slint::LogicalPosition::new(x, y);
                let button = slint::platform::PointerEventButton::Left;
                app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
                app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
            };
            app.set_mitm_enabled(false);
            app.set_page(6);
            frame(&app, &surface, dir, "mitm-tools-off")?;
            press(1103.0, 563.0);
            frame(&app, &surface, dir, "mitm-enable-confirm")?;
            press(685.0, 278.0);
            app.set_mitm_enabled(true);
            app.set_page(18);
            frame(&app, &surface, dir, "mitm-options-after-cancel")?;
            // A core that cannot decrypt: the switch goes off, not on.
            let size = app.window().size();
            app.set_mitm_by_core(false);
            app.set_page(6);
            for (width, layout) in [(1176, "wide"), (380, "narrow")] {
                surface.set_size(slint::PhysicalSize::new(width, 1200));
                for on in [true, false] {
                    app.set_mitm_enabled(on);
                    frame(&app, &surface, dir, &format!("mitm-other-core-{layout}-{}", if on { "on" } else { "off" }))?;
                }
            }
            app.set_mitm_enabled(true);
            app.set_mitm_by_core(true);
            surface.set_size(size);
            app.set_page(18);
            press(305.0, 180.0);
            frame(&app, &surface, dir, "mitm-regenerate-confirm")?;
            press(685.0, 278.0);
            press(400.0, 118.0);
            frame(&app, &surface, dir, "mitm-certificate-details")?;
            press(693.0, 318.0);
            frame(&app, &surface, dir, "mitm-options-closed")?;
        }
        app.set_page(18);
        app.set_page(19);
        frame(
            &app,
            &surface,
            dir,
            &format!("mitm-exchanges-{}", if dark { "dark" } else { "light" }),
        )?;
    }
    app.set_mitm_enabled(false);
    app.set_mitm_fingerprint("".into());
    app.set_mitm_trusted(false);
    app.set_mitm_rows(ModelRc::new(VecModel::from(Vec::<crate::MitmRow>::new())));
    app.set_page(9);
    let behavior_calls = Rc::new(std::cell::RefCell::new(
        Vec::<(String, String, String)>::new(),
    ));
    let captured = behavior_calls.clone();
    app.on_tool_action(move |action, a, b, _, _| {
        captured
            .borrow_mut()
            .push((action.into(), a.into(), b.into()))
    });
    frame(&app, &surface, dir, "general-behavior-controls")?;
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        for pressed in [true, false] {
            app.window().dispatch_event(if pressed {
                slint::platform::WindowEvent::PointerPressed {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            } else {
                slint::platform::WindowEvent::PointerReleased {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                }
            });
        }
    };
    // live_status.dart: the bar button and the core's card, each phase.
    let page = app.get_page();
    let dark = app.get_dark();
    app.set_dark(false);
    app.set_page(0);
    for (name, connected, owned, starting) in [("stopped", false, false, false), ("running", true, true, false), ("starting", false, false, true)] {
        app.set_connected(connected);
        app.set_owned_core(owned);
        app.set_core_starting(starting);
        // 8298573: the stopped card says why.
        app.set_core_stop_reason(if name == "stopped" { "内核已退出 (exit code: 1)".into() } else { "".into() });
        frame(&app, &surface, dir, &format!("live-status-button-{name}"))?;
        click(1120.0, 48.0);
        frame(&app, &surface, dir, &format!("live-status-{name}"))?;
        if name == "running" {
            click(1000.0, 352.0);
            frame(&app, &surface, dir, "live-status-asking")?;
            surface.set_size(PhysicalSize::new(380, 740));
            frame(&app, &surface, dir, "live-status-asking-narrow")?;
            surface.set_size(PhysicalSize::new(1176, 816));
            app.set_dark(true);
            frame(&app, &surface, dir, "live-status-asking-dark")?;
            app.set_dark(false);
        }
        click(200.0, 700.0);
    }
    // MitmConsentStatus: modules an update turned off lead a running core.
    let awaiting = |names: &[&str]| ModelRc::new(VecModel::from(names.iter().map(|n| slint::SharedString::from(*n)).collect::<Vec<_>>()));
    app.set_core_starting(false);
    app.set_core_stop_reason("".into());
    app.set_connected(true);
    app.set_owned_core(true);
    app.set_mitm_awaiting(awaiting(&["广告过滤", "网络优化", "脚本合集"]));
    frame(&app, &surface, dir, "live-status-button-consent")?;
    click(1120.0, 48.0);
    frame(&app, &surface, dir, "live-status-consent")?;
    click(1000.0, 70.0);
    frame(&app, &surface, dir, "live-status-consent-behind")?;
    surface.set_size(PhysicalSize::new(380, 740));
    click(450.0, 70.0);
    frame(&app, &surface, dir, "live-status-consent-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    click(200.0, 700.0);
    app.set_connected(false);
    app.set_owned_core(false);
    app.set_mitm_awaiting(awaiting(&["广告过滤"]));
    frame(&app, &surface, dir, "live-status-button-stopped-consent")?;
    app.set_mitm_awaiting(awaiting(&[]));
    app.set_core_starting(false);
    app.set_owned_core(false);
    app.set_connected(true);
    app.set_dark(dark);
    app.set_page(page);
    // general.dart: ConfigToggleItem switches save at once; the connection
    // section sits below the fold.
    let scroll_general = |dy: f32| app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(600.0, 500.0), delta_x: 0.0, delta_y: dy });
    scroll_general(-1200.0);
    // The editor section (external_editor) sits below; back to the log row.
    scroll_general(157.0); // the YAML overrides row adds 63 px above
    frame(&app, &surface, dir, "general-bottom")?;
    click(1089.0, 264.0);
    assert!(
        behavior_calls
            .borrow()
            .iter()
            .any(|(action, a, b)| action == "proxy-behavior" && a == "false" && b == "8000 ms"),
        "auto-close switch must dispatch its updated value"
    );
    click(680.0, TIMEOUT_ROW_Y);
    frame(&app, &surface, dir, "general-timeout-menu")?;
    click(GENERAL_TIMEOUT_X, 46.0);
    frame(&app, &surface, dir, "general-timeout-selected")?;
    assert!(
        behavior_calls
            .borrow()
            .iter()
            .any(|(action, a, b)| action == "proxy-behavior" && a == "false" && b == "500 ms"),
        "timeout picker must dispatch the selected option"
    );
    scroll_general(1200.0);
    surface.set_size(PhysicalSize::new(1000, 740));
    frame(&app, &surface, dir, "general-behavior-narrow-light")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "general-behavior-narrow-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    scroll_general(-1200.0);
    // The editor section (external_editor) sits below; back to the log row.
    scroll_general(94.0);
    frame(&app, &surface, dir, "general-traffic-scope")?;
    frame(&app, &surface, dir, "general-log-output-disabled")?;
    click(1089.0, 686.0);
    assert!(app.get_open_logs(), "log switch must update its state");
    assert!(
        behavior_calls
            .borrow()
            .iter()
            .any(|(action, value, _)| action == "log-output" && value == "true"),
        "log switch must dispatch its updated value"
    );
    frame(&app, &surface, dir, "general-log-output-enabled")?;
    scroll_general(-1200.0);
    frame(&app, &surface, dir, "general-external-editor-default")?;
    app.global::<crate::ExternalEdit>().set_editor(r"C:\Program Files\Editor\editor.exe".into());
    scroll_general(-1200.0);
    frame(&app, &surface, dir, "general-external-editor-chosen")?;
    app.global::<crate::ExternalEdit>().set_editor("".into());
    app.set_nav_has_proxies(true);
    frame(&app, &surface, dir, "general-logs-sidebar")?;
    click(65.0, 255.0);
    assert_eq!(app.get_page(), 5, "enabled log sidebar entry must navigate");
    let log_fixture = vec![
        crate::logs::Entry::new(1,"[info] [TCP] 127.0.0.1:123(chrome.exe) --> example.test:443 match DomainSuffix(test) using Proxy[日本测试]"),
        crate::logs::Entry::new(2,"[warning] [TCP] dial DIRECT (match GeoIP(cn)) concord(app.exe) --> blocked.test:443 error: connection refused\n重试连接失败"),
        crate::logs::Entry::new(3,"[error] [DNS] 示例诊断信息：上游不可用"),
        crate::logs::Entry::new(4,"[debug] 多行消息\n第二行保留原始文本"),
    ];
    log_controller
        .borrow_mut()
        .accept(&app, log_fixture.clone());
    frame(&app, &surface, dir, "logs-enabled-light")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "logs-enabled-dark")?;
    app.set_dark(false);
    // ConditionFilterRow: each status and its count, the shown one narrowing
    // the list.
    let statuses: Vec<_> = app.get_log_statuses().iter().map(|s| (s.key.to_string(), s.count.to_string())).collect();
    assert_eq!(statuses, [("", "4"), ("error", "1"), ("warning", "1"), ("info", "1"), ("debug", "1")].map(|(k, c)| (k.to_string(), c.to_string())));
    app.invoke_log_event("status".into(), "warning".into());
    assert_eq!(app.get_log_rows().row_count(), 1);
    frame(&app, &surface, dir, "logs-warning-status")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "logs-warning-narrow")?;
    app.invoke_log_event("status".into(), "".into());
    frame(&app, &surface, dir, "logs-narrow")?;
    app.set_log_search_open(true);
    frame(&app, &surface, dir, "logs-search-narrow")?;
    app.set_log_search_open(false);
    log_controller.borrow_mut().navigate(&app, 5);
    log_controller.borrow_mut().accept(&app, vec![crate::logs::Entry::new(
        1,
        "[info] [TCP] 127.0.0.1:123(chrome.exe) --> example.test:443 match RuleSet(a-fairly-long-rule-provider-name) using Proxy[香港 IEPL 专线 高速节点 01]",
    )]);
    frame(&app, &surface, dir, "logs-long-rule-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    log_controller.borrow_mut().navigate(&app, 5);
    log_controller.borrow_mut().accept(&app, log_fixture.clone());
    frame(&app, &surface, dir, "logs-after-narrow")?;
    // A row opens its details; the row stays marked while they show.
    click(700.0, LOG_ROW_Y);
    assert_eq!(app.get_log_selected(), "4", "a row must open its details");
    frame(&app, &surface, dir, "logs-detail")?;
    assert!(app.invoke_escape_dialog());
    frame(&app, &surface, dir, "logs-detail-closed")?;
    click(700.0, LOG_ROW_Y + 80.0);
    assert_eq!(app.get_log_selected(), "2");
    let detail = app.get_log_detail();
    assert!(detail.routed);
    assert_eq!(detail.app, "app.exe");
    assert_eq!(detail.destination, "blocked.test:443");
    assert_eq!(detail.rule, "GeoIP(cn)");
    assert!(detail.error.contains("connection refused"));
    frame(&app, &surface, dir, "logs-detail-routed")?;
    assert!(app.invoke_escape_dialog());
    frame(&app, &surface, dir, "logs-detail-routed-closed")?;
    // ContextMenuRegion: 复制.
    for pressed in [true, false] {
        use slint::platform::{PointerEventButton, WindowEvent};
        let (position, button) = (slint::LogicalPosition::new(700.0, LOG_ROW_Y), PointerEventButton::Right);
        app.window().dispatch_event(if pressed {
            WindowEvent::PointerPressed { position, button }
        } else {
            WindowEvent::PointerReleased { position, button }
        });
    }
    frame(&app, &surface, dir, "logs-context-menu")?;
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {
        text: slint::platform::Key::Escape.into(),
    });
    // A restored width must reach an already installed log controller.
    let restored = std::collections::BTreeMap::from([("time".to_owned(), 168.0)]);
    log_controller.borrow_mut().apply_widths(&app, Some(&restored));
    assert_eq!(app.get_log_columns().row_data(0).unwrap().size, 168.0);
    frame(&app, &surface, dir, "logs-columns-restored")?;
    log_controller.borrow_mut().apply_widths(&app, None);
    assert_eq!(app.get_log_columns().row_data(0).unwrap().size, 100.0);
    assert!(log_receive.try_recv().is_err(), "restoring widths must not save them again");
    // _LogTableHeader: a boundary dragged, kept once the drag ends.
    let time_width = app.get_log_columns().row_data(0).unwrap().size;
    app.invoke_log_event("resize-start".into(), "".into());
    app.invoke_log_event("resize-live".into(), "time|40".into());
    log_controller.borrow_mut().apply_widths(&app, Some(&restored));
    assert_eq!(app.get_log_columns().row_data(0).unwrap().size, time_width + 40.0);
    app.invoke_log_event("resize-end".into(), "".into());
    match log_receive.try_recv() {
        Ok(crate::worker::Command::Tool(action, args)) => {
            assert_eq!(action, "log-column-widths");
            assert_eq!(args, ["{\"level\":64.0,\"time\":140.0}"]);
        }
        _ => return Err("a resized column must be saved".into()),
    }
    frame(&app, &surface, dir, "logs-columns-resized")?;
    app.invoke_log_event("resize-reset".into(), "".into());
    assert_eq!(app.get_log_columns().row_data(0).unwrap().size, time_width);
    assert!(matches!(log_receive.try_recv(), Ok(crate::worker::Command::Tool(_, args)) if args == ["{}"]));
    click(1054.0, 44.0);
    assert!(app.get_log_search_open());
    frame(&app, &surface, dir, "logs-search-open")?;
    for ch in "example INFO".chars() {
        app.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed {
                text: ch.to_string().into(),
            });
        app.window()
            .dispatch_event(slint::platform::WindowEvent::KeyReleased {
                text: ch.to_string().into(),
            });
    }
    assert_eq!(
        app.get_log_rows().row_count(),
        1,
        "real keyboard input must search messages and levels"
    );
    frame(&app, &surface, dir, "logs-search-keyboard")?;
    app.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Escape.into(),
        });
    assert!(!app.get_log_search_open());
    assert_eq!(
        app.get_log_rows().row_count(),
        4,
        "closing search must restore the feed"
    );
    app.invoke_log_event("search".into(), "example INFO".into());
    assert_eq!(app.get_log_rows().row_count(), 1);
    app.invoke_log_event("status".into(), "error".into());
    assert_eq!(app.get_log_rows().row_count(), 0);
    frame(&app, &surface, dir, "logs-search-and-level-empty")?;
    app.invoke_log_event("status".into(), "".into());
    app.invoke_log_event("search".into(), "".into());
    app.set_log_query("".into());
    assert_eq!(app.get_log_rows().row_count(), 4);
    log_follow_examples(&app, &surface, dir, &log_controller)?;
    app.set_open_logs(false);
    app.set_auto_close_connections(true);
    app.set_delay_timeout("8000 ms".into());
    app.set_page(16);
    app.set_connected(false);
    app.set_event_source(false);
    let cache_calls = Rc::new(std::cell::Cell::new(0));
    let captured = cache_calls.clone();
    app.on_action(move |action| {
        if action == "clear-dns-cache" {
            captured.set(captured.get() + 1);
        }
    });
    // _buildMenuItems: the DNS segment's page menu clears the cache.
    frame(&app, &surface, dir, "dns-cache-disabled")?;
    assert_eq!(cache_calls.get(), 0);
    app.set_connected(true);
    app.set_event_source(true);
    click(1138.0, 48.0);
    frame(&app, &surface, dir, "dns-cache-ready")?;
    click(998.0, 105.0);
    assert_eq!(
        cache_calls.get(),
        1,
        "the DNS segment menu clears the core's DNS cache"
    );
    app.set_connected(false);
    app.set_event_source(false);
    app.set_page(0);
    app.set_error_message("无法连接控制器 http://127.0.0.1:9090/。该地址没有可用的管理接口；代理端口不能用作控制器。请点击“一键初始化并连接”，或在原版客户端开启外部控制后填写其地址。".into());
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(1176, 816);
    for _ in 0..5 {
        slint::platform::update_timers_and_animations();
        surface.request_redraw();
        surface.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), 1176);
        });
    }
    write_bmp(
        &dir.join("connection-error-light.bmp"),
        pixels.as_slice(),
        1176,
        816,
    )?;
    if let Some(source) = source {
        layout_examples(&app, &surface, dir, source)?;
        configuration_examples(&app, &surface, dir)?;
    }
    Ok(())
}
fn settled_log_frame(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    name: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    timed_log_frame(app, surface, dir, name, 24)
}
fn timed_log_frame(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    name: &str,
    steps: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let size = app.window().size();
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
    for _ in 0..steps {
        std::thread::sleep(std::time::Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
        surface.request_redraw();
        surface.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), size.width as usize);
        });
    }
    frame(app, surface, dir, name)
}
/// The first row of the logs table at 1176 x 816.
const LOG_ROW_Y: f32 = 200.0;
fn log_follow_examples(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    controller: &Rc<std::cell::RefCell<crate::log_ui::Controller>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let make = |first: u64, last: u64| -> Vec<crate::logs::Entry> {
        (first..=last)
            .map(|id| {
                let mut entry = crate::logs::Entry::new(
                    id,
                    &format!(
                        "[info] 阅读记录 {id:02}\n{}",
                        if id % 3 == 0 {
                            "长消息用于验证换行后的列表高度与滚动位置。".repeat(8)
                        } else {
                            "普通消息".into()
                        }
                    ),
                );
                entry.time = format!("2026-11-09 12:{:02}:{:02}", id / 60, id % 60);
                entry
            })
            .collect()
    };
    controller.borrow_mut().navigate(app, 5);
    let mut latest = make(1, 36);
    controller.borrow_mut().accept(app, latest.clone());
    settled_log_frame(app, surface, dir, "logs-follow-initial-tail")?;
    assert!(app.get_log_following());
    assert!(app.get_log_end_y() < -500.0);
    // logs.dart reverse: true: the newest record is on top.
    assert_eq!(app.get_log_rows().row_data(0).unwrap().id, "36");
    assert!(
        app.get_log_scroll_y().abs() <= 1.0,
        "opening logs must show the newest: y={} end={}",
        app.get_log_scroll_y(),
        app.get_log_end_y()
    );
    latest.extend(make(37, 40));
    controller.borrow_mut().accept(app, latest.clone());
    settled_log_frame(app, surface, dir, "logs-follow-appended-tail")?;
    assert!(app.get_log_following());
    assert_eq!(app.get_log_rows().row_data(0).unwrap().id, "40");
    assert!(app.get_log_scroll_y().abs() <= 1.0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(700.0, 400.0),
            delta_x: 0.0,
            delta_y: -250.0,
        });
    settled_log_frame(app, surface, dir, "logs-follow-user-paused")?;
    assert!(
        !app.get_log_following(),
        "real wheel down must pause following"
    );
    let anchor = app.get_log_scroll_y();
    assert!(anchor < -50.0);
    latest = latest.into_iter().skip(5).chain(make(41, 42)).collect();
    controller.borrow_mut().accept(app, latest.clone());
    settled_log_frame(app, surface, dir, "logs-follow-paused-trim-and-append")?;
    assert!(!app.get_log_following());
    // Records arriving above the reader wait until it returns to the top.
    assert_eq!(app.get_log_rows().row_count(), 40);
    assert_eq!(app.get_log_rows().row_data(0).unwrap().id, "40");
    assert_eq!(app.get_log_rows().row_data(39).unwrap().id, "1");
    // The counts follow while the rows wait.
    assert_eq!(app.get_log_statuses().row_data(0).unwrap().count, "42");
    assert!(
        (app.get_log_scroll_y() - anchor).abs() <= 1.0,
        "paused trim must retain reading offset: old={anchor} new={}",
        app.get_log_scroll_y()
    );
    app.set_dark(true);
    frame(app, surface, dir, "logs-follow-paused-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    settled_log_frame(app, surface, dir, "logs-follow-paused-narrow")?;
    assert!(
        !app.get_log_following(),
        "resizing must not resume the paused feed"
    );
    surface.set_size(PhysicalSize::new(1176, 816));
    settled_log_frame(app, surface, dir, "logs-follow-paused-resized")?;
    let before_hide = app.get_log_scroll_y();
    let paused_rows = app.get_log_rows();
    app.hide()?;
    app.show()?;
    controller.borrow_mut().accept(app, latest.clone());
    settled_log_frame(app, surface, dir, "logs-follow-hidden-and-restored")?;
    assert_eq!(
        app.get_log_rows(),
        paused_rows,
        "unchanged log snapshot after hiding must preserve the native model"
    );
    assert!(!app.get_log_following());
    assert!((app.get_log_scroll_y() - before_hide).abs() <= 1.0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(700.0, 400.0),
            delta_x: 0.0,
            delta_y: 100000.0,
        });
    settled_log_frame(app, surface, dir, "logs-follow-user-resumed")?;
    assert!(
        app.get_log_following(),
        "real wheel to the top must resume following"
    );
    assert_eq!(app.get_log_rows().row_count(), latest.len());
    assert_eq!(app.get_log_rows().row_data(0).unwrap().id, "42");
    assert_eq!(app.get_log_rows().row_data(latest.len() - 1).unwrap().id, "6");
    assert!(app.get_log_scroll_y().abs() <= 1.0);
    latest.extend(make(43, 46));
    controller.borrow_mut().accept(app, latest.clone());
    settled_log_frame(app, surface, dir, "logs-follow-resumed-append")?;
    assert!(app.get_log_following());
    assert!(app.get_log_scroll_y().abs() <= 1.0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(700.0, 400.0),
            delta_x: 0.0,
            delta_y: -200.0,
        });
    settled_log_frame(app, surface, dir, "logs-follow-before-clear")?;
    assert!(!app.get_log_following());
    app.invoke_log_event("clear".into(), "".into());
    frame(app, surface, dir, "logs-follow-paused-clear")?;
    assert_eq!(app.get_log_rows().row_count(), 0);
    controller
        .borrow_mut()
        .accept_snapshot(app, 0, latest.clone());
    frame(app, surface, dir, "logs-follow-clear-old-snapshot")?;
    assert_eq!(
        app.get_log_rows().row_count(),
        0,
        "pre-clear snapshots must not restore the paused prefix"
    );
    latest = make(47, 78);
    controller
        .borrow_mut()
        .accept_snapshot(app, 1, latest.clone());
    frame(app, surface, dir, "logs-follow-clear-new-snapshot")?;
    assert_eq!(app.get_log_rows().row_count(), 32);
    assert_eq!(app.get_log_rows().row_data(0).unwrap().id, "78");
    let cleared_model = app.get_log_rows();
    controller.borrow_mut().accept_snapshot(app, 0, make(1, 46));
    assert_eq!(
        app.get_log_rows(),
        cleared_model,
        "a late older reset marker must be ignored"
    );
    assert_eq!(app.get_log_rows().row_count(), 32);
    assert_eq!(app.get_log_rows().row_data(0).unwrap().id, "78");
    controller.borrow_mut().navigate(app, 0);
    controller.borrow_mut().navigate(app, 5);
    controller.borrow_mut().accept_snapshot(app, 1, latest);
    settled_log_frame(app, surface, dir, "logs-follow-reopened")?;
    assert!(app.get_log_following());
    assert!(app.get_log_scroll_y().abs() <= 1.0);
    log_scrollbar_examples(app, surface, dir, controller)?;
    controller.borrow_mut().navigate(app, 0);
    Ok(())
}
fn log_scrollbar_examples(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    controller: &Rc<std::cell::RefCell<crate::log_ui::Controller>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use slint::platform::{PointerEventButton, WindowEvent};
    let pointer = |kind: &str, x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(match kind {
            "down" => WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            },
            "up" => WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            },
            _ => WindowEvent::PointerMoved { position },
        });
    };
    let expected_hint = || {
        let rows = app.get_log_rows();
        let f = app.get_log_scroll_y() / app.get_log_end_y();
        let row = rows.row_data(crate::logs::hint_index(rows.row_count(), f).unwrap()).unwrap();
        format!("2026-11-09 {}", row.time)
    };
    assert!(app.get_log_bar_size() >= 48.0);
    assert!(app.get_log_bar_top() + app.get_log_bar_size() <= app.get_log_viewport_height() + 1.0);
    let x = app.window().size().width as f32 - 23.0;
    let old_page_offset = app.get_log_scroll_y();
    let track_y = app.get_log_viewport_top() + app.get_log_viewport_height() - 4.0;
    pointer("move", x, track_y);
    pointer("down", x, track_y);
    pointer("up", x, track_y);
    settled_log_frame(app, surface, dir, "logs-scrollbar-track-page")?;
    assert!(!app.get_log_bar_held());
    assert!(!app.get_log_hint_visible());
    assert!(!app.get_log_following());
    assert!(
        app.get_log_scroll_y() < old_page_offset - 100.0,
        "track click must page toward the click"
    );
    let grab = app.get_log_viewport_top() + app.get_log_bar_top() + app.get_log_bar_size() / 2.0;
    pointer("move", x, grab);
    pointer("down", x, grab);
    pointer("move", x, grab + 170.0);
    settled_log_frame(app, surface, dir, "logs-scrollbar-drag-light")?;
    assert!(app.get_log_bar_held());
    assert!(!app.get_log_following());
    assert!(app.get_log_hint_visible());
    assert_eq!(app.get_log_hint(), expected_hint());
    assert!(app.get_log_scroll_y() < -100.0);
    app.set_dark(true);
    settled_log_frame(app, surface, dir, "logs-scrollbar-drag-dark")?;
    app.set_dark(false);
    let old = app.get_log_scroll_y();
    pointer("move", x - 120.0, grab + 200.0);
    settled_log_frame(app, surface, dir, "logs-scrollbar-desktop-sideways")?;
    assert!(app.get_log_scroll_y() < old - 5.0);
    assert_eq!(app.get_log_hint(), expected_hint());
    let top = app.get_log_viewport_top() + 2.0;
    pointer("move", x, top);
    settled_log_frame(app, surface, dir, "logs-scrollbar-held-at-end")?;
    assert!(app.get_log_bar_held());
    assert!(
        !app.get_log_following(),
        "holding the thumb at end must not resume early"
    );
    assert!(app.get_log_scroll_y().abs() <= 1.0);
    assert_eq!(app.get_log_hint(), expected_hint());
    pointer("up", x, top);
    assert!(!app.get_log_bar_held());
    assert!(
        app.get_log_hint_visible(),
        "release must retain the hint briefly"
    );
    frame(app, surface, dir, "logs-scrollbar-release")?;
    timed_log_frame(app, surface, dir, "logs-scrollbar-hint-expired", 45)?;
    assert!(!app.get_log_hint_visible());
    assert!(app.get_log_following());
    pointer("move", 700.0, 400.0);
    timed_log_frame(app, surface, dir, "logs-scrollbar-idle", 90)?;
    assert!(
        !app.get_log_bar_visible(),
        "idle scrollbar must fade after hover leaves"
    );
    let grab = app.get_log_viewport_top() + app.get_log_bar_top() + app.get_log_bar_size() / 2.0;
    pointer("move", x, grab);
    pointer("down", x, grab);
    assert!(app.get_log_bar_held());
    app.invoke_log_event("search".into(), "no-matching-log".into());
    settled_log_frame(app, surface, dir, "logs-scrollbar-empty-during-drag")?;
    assert_eq!(app.get_log_rows().row_count(), 0);
    assert!(!app.get_log_bar_held());
    assert!(!app.get_log_hint_visible());
    pointer("up", x, grab);
    app.invoke_log_event("search".into(), "".into());
    surface.set_size(PhysicalSize::new(380, 740));
    settled_log_frame(app, surface, dir, "logs-scrollbar-narrow-ready")?;
    let nx = app.window().size().width as f32 - 23.0;
    let ng = app.get_log_viewport_top() + app.get_log_bar_top() + app.get_log_bar_size() / 2.0;
    pointer("move", nx, ng);
    pointer("down", nx, ng);
    pointer(
        "move",
        nx,
        app.get_log_viewport_top() + app.get_log_viewport_height() * 0.6,
    );
    settled_log_frame(app, surface, dir, "logs-scrollbar-narrow-drag")?;
    assert!(app.get_log_hint_visible());
    assert_eq!(app.get_log_hint(), expected_hint());
    pointer(
        "up",
        nx,
        app.get_log_viewport_top() + app.get_log_viewport_height() * 0.6,
    );
    controller.borrow_mut().accept_snapshot(
        app,
        2,
        vec![crate::logs::Entry::new(200, "[info] single short row")],
    );
    settled_log_frame(app, surface, dir, "logs-scrollbar-no-overflow")?;
    assert_eq!(app.get_log_end_y(), 0.0);
    assert!(!app.get_log_hint_visible());
    assert!(!app.get_log_bar_held());
    assert!(!app.get_log_bar_visible());
    surface.set_size(PhysicalSize::new(1176, 816));
    Ok(())
}
/// The age key prompt in the 1176x816 layout preview window.
const AGE_FIELD: (f32, f32) = (588.0, 404.0);
const AGE_CONFIRM: (f32, f32) = (788.0, 496.0);
const AGE_CANCEL: (f32, f32) = (712.0, 496.0);
/// providers.dart ClashProvidersView in the shared 规则与脚本 view: the
/// list, the add menu, editor / preview, URL import (single and batch),
/// options and the users prompt, at the normal and a narrow width.
/// Sample icon sets for the previews: a remote set whose icons sit in the
/// icon cache, a local one with inline icons, and two recent icons.
fn preview_icon_sets(icon_dir: &Path) -> Result<std::sync::Arc<crate::icon_sets::IconSets>, Box<dyn std::error::Error>> {
    use crate::icon_sets::{Icon, IconSet, IconSets};
    let png = |r: u8, g: u8, b: u8, ring: bool| {
        let img = image::RgbaImage::from_fn(96, 96, |x, y| {
            let (dx, dy) = (x as i32 - 48, y as i32 - 48);
            let d = dx * dx + dy * dy;
            if d > 46 * 46 { image::Rgba([0, 0, 0, 0]) } else if ring && d < 22 * 22 { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([r, g, b, 255]) }
        });
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    };
    let names = ["Hong_Kong", "Japan", "Singapore", "United_States", "Taiwan", "Korea", "Netflix", "YouTube", "Telegram", "Google", "Apple", "Microsoft", "OpenAI", "Spotify", "Bilibili", "Steam", "Twitter", "Disney", "GitHub", "Final", "Proxy", "Auto", "Direct", "Reject"];
    let mut icons = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let url = format!("https://icons.example.invalid/qure/{name}.png");
        let path = crate::group_icons::cache_path(icon_dir, &url);
        std::fs::create_dir_all(path.parent().unwrap())?;
        let hue = (i * 37 % 255) as u8;
        std::fs::write(path, png(hue, 255 - hue, (i * 90 % 255) as u8, i % 3 == 0))?;
        icons.push(Icon { name: format!("{name}.png"), url });
    }
    let svg = |color: &str| {
        let text = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" rx="6" fill="{color}"/><path d="M7 12h10M12 7v10" stroke="white" stroke-width="2.4"/></svg>"#);
        format!("data:image/svg+xml;base64,{}", crate::group_icons::base64_encode(text.as_bytes()))
    };
    let mut sets = IconSets::default();
    sets.sets.push(IconSet { id: "qure".into(), name: "Qure".into(), url: "https://icons.example.invalid/qure.json".into(), icons: std::sync::Arc::new(icons), last_update: crate::subscriptions::unix_now() - 3600 });
    sets.sets.push(IconSet {
        id: "mini".into(),
        name: "我的图标".into(),
        url: String::new(),
        icons: std::sync::Arc::new(["#e5484d", "#30a46c", "#0090ff"].iter().enumerate().map(|(i, c)| Icon { name: format!("Mini_{i}"), url: svg(c) }).collect()),
        last_update: 0,
    });
    sets.record("https://icons.example.invalid/qure/Netflix.png", 2);
    sets.record("https://icons.example.invalid/recent/Netflix_Red.png", 1);
    Ok(std::sync::Arc::new(sets))
}
fn rule_set_examples(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    calls: &Rc<std::cell::RefCell<Vec<Vec<String>>>>,
    click: &dyn Fn(f32, f32),
) -> Result<(), Box<dyn std::error::Error>> {
    let row = |id: &str, label: &str, behavior: &str, url: &str, editable: bool, text: bool, updated: &str, updating: bool| {
        crate::ConfigurationRuleSetRow {
            id: id.into(),
            label: label.into(),
            behavior: behavior.into(),
            url: url.into(),
            remote: !url.is_empty(),
            editable,
            text,
            updated: updated.into(),
            token: format!("token-{id}").into(),
            updating,
        }
    };
    crate::configuration_ui::accept(app, None, &Default::default(), crate::configuration::targets(b"proxies: []"), &[]);
    app.set_configuration_rule_sets(ModelRc::new(VecModel::from(vec![
        row("ads", "广告拦截", "domain", "", true, true, "刚刚", false),
        row("cn", "中国大陆 IP", "ipcidr", "https://example.invalid/cn.mrs", false, false, "3 天前", false),
        row("apple", "Apple 服务", "classical", "https://example.invalid/apple.yaml", false, true, "", true),
    ])));
    app.invoke_show_configuration();
    frame(app, surface, dir, "rule-sets-probe")?;
    click(371.0, 120.0);
    frame(app, surface, dir, "rule-sets-list")?;
    // The sheet's own loading: a slot at the end of its bar.
    app.set_rule_sets_loading(true);
    frame(app, surface, dir, "rule-sets-loading")?;
    app.set_rule_sets_loading(false);
    click(1075.0, 120.0);
    frame(app, surface, dir, "rule-sets-add-menu")?;
    click(960.0, 157.0);
    frame(app, surface, dir, "rule-sets-new-editor")?;
    let last = |kind: &str| calls.borrow().iter().rev().find(|v| v[0] == kind).cloned();
    let reply = |values: &[&str]| {
        let values: Vec<slint::SharedString> = values.iter().map(|v| (*v).into()).collect();
        app.invoke_configuration_rule_set_reply(ModelRc::new(VecModel::from(values)));
    };
    // An unchanged new set closes on cancel.
    click(970.0, 740.0);
    frame(app, surface, dir, "rule-sets-new-cancelled")?;
    // A local set opens editable on the worker's reply to its own ticket.
    click(300.0, 224.0);
    let open = last("rule-set-open").expect("row click asks for the set");
    assert_eq!((open[1].as_str(), open[2].as_str()), ("rs-1", "ads"));
    reply(&["rs-0", "open", "ads", "stale", "", "true", "t"]);
    frame(app, surface, dir, "rule-sets-stale-reply")?;
    reply(&["rs-1", "open", "ads", "广告拦截", "payload:\n  - '+.ads.invalid'\n", "true", "token-ads"]);
    frame(app, surface, dir, "rule-sets-edit")?;
    click(1050.0, 740.0);
    let save = last("rule-set-save").expect("save dispatches");
    assert_eq!(&save[1..5], ["ads", "广告拦截", "payload:\n  - '+.ads.invalid'\n", "token-ads"]);
    app.invoke_configuration_saved();
    frame(app, surface, dir, "rule-sets-edit-saved")?;
    // An mrs set previews read-only.
    click(881.0, 302.0);
    let open = last("rule-set-open").unwrap();
    assert_eq!((open[1].as_str(), open[2].as_str()), ("rs-2", "cn"));
    reply(&["rs-2", "open", "cn", "中国大陆 IP", "1.0.1.0/24\n1.0.2.0/23\n", "false", "token-cn"]);
    frame(app, surface, dir, "rule-sets-preview")?;
    click(1050.0, 740.0);
    frame(app, surface, dir, "rule-sets-preview-closed")?;
    // _ProviderForm: name and url of a remote set.
    click(968.0, 302.0);
    frame(app, surface, dir, "rule-sets-options")?;
    click(761.0, 507.0);
    let options = last("rule-set-options").expect("options save dispatches");
    assert_eq!(&options[1..5], ["cn", "中国大陆 IP", "https://example.invalid/cn.mrs", "token-cn"]);
    app.invoke_configuration_saved();
    // _handleDelete: the prompt waits for the users the worker found.
    click(1013.0, 224.0);
    let preview = last("rule-set-delete-preview").expect("delete asks for users first");
    assert_eq!(preview[2], "ads");
    frame(app, surface, dir, "rule-sets-delete-pending")?;
    reply(&[&preview[1], "delete", "ads", "广告拦截 仍被 示例自定义配置 使用，删除后这些配置会异常。确定删除吗？"]);
    frame(app, surface, dir, "rule-sets-delete")?;
    app.invoke_configuration_saved();
    // showNamedUrlsForm: single, then batch.
    click(1075.0, 120.0);
    click(960.0, 203.0);
    frame(app, surface, dir, "rule-sets-url")?;
    click(1030.0, 132.0);
    frame(app, surface, dir, "rule-sets-url-batch")?;
    app.invoke_configuration_saved();
    // Narrow window: the list, the open menu and a dialog.
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "rule-sets-narrow")?;
    app.set_dark(true);
    frame(app, surface, dir, "rule-sets-narrow-dark")?;
    app.set_dark(false);
    click(334.0, 162.0);
    frame(app, surface, dir, "rule-sets-narrow-add-menu")?;
    click(200.0, 600.0);
    frame(app, surface, dir, "rule-sets-narrow-menu-closed")?;
    click(236.0, 280.0);
    frame(app, surface, dir, "rule-sets-narrow-options")?;
    // An open dialog follows the view to its new width.
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "rule-sets-options-resized")?;
    app.invoke_configuration_saved();
    frame(app, surface, dir, "rule-sets-restored")?;
    // filters.dart FiltersView in the same view.
    app.set_configuration_filters(ModelRc::new(VecModel::from(vec![
        crate::ConfigurationFilterRow { label: "香港".into(), regex: r"(?i)hk|hong\s*kong".into() },
        crate::ConfigurationFilterRow { label: "排除高倍率".into(), regex: r"(?i)\b(x[2-9]|[2-9]x)\b".into() },
    ])));
    click(455.0, 120.0);
    frame(app, surface, dir, "filters-list")?;
    click(1075.0, 120.0);
    frame(app, surface, dir, "filters-new")?;
    click(761.0, 507.0);
    let save = last("filter-save").expect("filter save dispatches");
    assert_eq!(&save[1..4], ["", "", ""]);
    app.invoke_configuration_saved();
    click(300.0, 269.0);
    frame(app, surface, dir, "filters-edit")?;
    app.set_busy(true);
    frame(app, surface, dir, "filters-saving")?;
    app.set_busy(false);
    click(761.0, 507.0);
    let save = last("filter-save").unwrap();
    assert_eq!(&save[1..4], ["香港", "香港", r"(?i)hk|hong\s*kong"]);
    app.invoke_configuration_saved();
    click(1013.0, 269.0);
    frame(app, surface, dir, "filters-delete")?;
    app.invoke_configuration_saved();
    // FiltersView selection: right-click starts it, a click toggles.
    let right_click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Right });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Right });
    };
    right_click(300.0, 269.0);
    frame(app, surface, dir, "filters-picked")?;
    click(300.0, 335.0);
    frame(app, surface, dir, "filters-picked-two")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "filters-narrow-picked")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "filters-picked-restored")?;
    // The bar's delete sends both labels, one per line.
    click(987.0, 170.0);
    frame(app, surface, dir, "filters-picked-delete")?;
    click(1037.0, 294.0);
    let delete = last("filter-delete").expect("bulk filter delete dispatches");
    assert_eq!(delete[1], "香港\n排除高倍率");
    app.invoke_configuration_saved();
    // The worker's shorter list ends the selection.
    let both = app.get_configuration_filters();
    app.set_configuration_filters(ModelRc::new(VecModel::from(Vec::new())));
    frame(app, surface, dir, "filters-picked-gone")?;
    app.set_configuration_filters(both.clone());
    frame(app, surface, dir, "filters-picked-cleared")?;
    // ListEditorPage search over label and regex; select all takes only the
    // rows it shows, and sorting hides while searching.
    right_click(300.0, 335.0);
    click(500.0, 220.0);
    for ch in "hong".chars() {
        let text: slint::SharedString = ch.to_string().into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    frame(app, surface, dir, "filters-search")?;
    click(1031.0, 170.0);
    frame(app, surface, dir, "filters-search-all")?;
    click(987.0, 170.0);
    click(1037.0, 294.0);
    let delete = last("filter-delete").unwrap();
    assert_eq!(delete[1], "香港", "select all keeps to the search");
    app.invoke_configuration_saved();
    app.set_configuration_filters(ModelRc::new(VecModel::from(both.iter().skip(1).collect::<Vec<_>>())));
    frame(app, surface, dir, "filters-search-hidden")?;
    app.set_configuration_filters(both);
    frame(app, surface, dir, "filters-search-deleted")?;
    for _ in 0..4 {
        let text: slint::SharedString = slint::platform::Key::Backspace.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    for ch in "nomatch".chars() {
        let text: slint::SharedString = ch.to_string().into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    frame(app, surface, dir, "filters-search-empty")?;
    for _ in 0..7 {
        let text: slint::SharedString = slint::platform::Key::Backspace.into();
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    }
    frame(app, surface, dir, "filters-search-cleared")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "filters-narrow")?;
    click(236.0, 311.0);
    frame(app, surface, dir, "filters-narrow-edit")?;
    app.invoke_configuration_saved();
    surface.set_size(PhysicalSize::new(1176, 816));
    // icon_sets.dart IconSetsView: rows, the preview, the add menu, options.
    frame(app, surface, dir, "icon-sets-probe")?;
    click(535.0, 120.0);
    frame(app, surface, dir, "icon-sets-list")?;
    click(300.0, 219.0);
    frame(app, surface, dir, "icon-sets-preview")?;
    app.global::<crate::IconPicker>().invoke_search("kong".into());
    frame(app, surface, dir, "icon-sets-preview-search")?;
    app.invoke_configuration_saved();
    click(1075.0, 120.0);
    frame(app, surface, dir, "icon-sets-add-menu")?;
    click(960.0, 143.0);
    frame(app, surface, dir, "icon-sets-url")?;
    app.invoke_configuration_saved();
    click(965.0, 219.0);
    frame(app, surface, dir, "icon-sets-options")?;
    app.invoke_configuration_saved();
    click(1009.0, 219.0);
    frame(app, surface, dir, "icon-sets-delete")?;
    app.invoke_configuration_saved();
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "icon-sets-narrow")?;
    app.set_dark(true);
    frame(app, surface, dir, "icon-sets-narrow-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    // providers.dart CustomProvidersView in a custom profile.
    let raw = "proxies: []\nproxy-groups: [{name: Main, type: select, use: [机场订阅, Gone]}]\nproxy-providers: {机场订阅: {health-check: {enable: true, url: 'https://cp.invalid/generate_204', interval: 300}, filter: '(?i)hk`hong kong', exclude-filter: 'x10'}}\nrules: ['RULE-SET,ads,REJECT', 'RULE-SET,lost,DIRECT', 'MATCH,Main']\n".as_bytes();
    let custom = crate::store::Profile { id: "2".into(), name: "示例自定义配置".into(), custom: true, ..Default::default() };
    let subscription = crate::store::Profile { id: "1".into(), name: "机场订阅".into(), last_update: Some(crate::subscriptions::unix_now() - 7200), ..Default::default() };
    let sets = vec![crate::rule_sets::RuleProvider { label: "ads".into(), ..Default::default() }];
    let rows = crate::custom_profiles::provider_rows(raw, &[subscription], &sets, dir)?;
    crate::configuration_ui::accept(app, Some(&custom), &Default::default(), crate::configuration::targets(raw), &[]);
    app.set_configuration_custom_section("providers".into());
    app.set_configuration_custom_rows(ModelRc::new(VecModel::from(rows)));
    app.invoke_show_configuration();
    frame(app, surface, dir, "providers-list")?;
    click(1053.0, 258.0);
    frame(app, surface, dir, "providers-form")?;
    click(575.0, 489.0);
    frame(app, surface, dir, "providers-add-open")?;
    // SelectionSheet.removeOnSelect: a picked option leaves the open list.
    click(300.0, 180.0);
    frame(app, surface, dir, "providers-option-picked")?;
    assert!(app.get_configuration_provider_rows().iter().any(|r| r.key == "timeout"), "the pick is a row already");
    assert!(app.invoke_escape_dialog(), "Escape leaves the list, not the form");
    frame(app, surface, dir, "providers-option-added")?;
    let code: serde_yaml::Value = serde_yaml::from_str(&app.invoke_configuration_provider_form("text".into(), "timeout".into(), "3000".into())).unwrap();
    assert_eq!(code["health-check"]["timeout"], 3000);
    assert_eq!(code["exclude-filter"], "x10");
    click(1050.0, 740.0);
    let save = last("custom-save").expect("provider options save");
    assert_eq!(save[1], "机场订阅");
    let saved: serde_yaml::Value = serde_yaml::from_str(&save[2]).unwrap();
    assert_eq!(saved["health-check"]["interval"], 300);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "providers-form-narrow")?;
    app.invoke_configuration_saved();
    frame(app, surface, dir, "providers-list-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    Ok(())
}
fn frame(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    name: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    thread_local!(static LAST: std::cell::Cell<(u32, u32, i32)> = const { std::cell::Cell::new((0, 0, 0)) });
    let size = app.window().size();
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
    // The sidebar folds and unfolds across the breakpoints; an optimised
    // build would draw and click while it still moves. So does the bar below,
    // from a destination to a page opened in it.
    let now = (size.width, size.height, if size.width <= 600 { app.get_page() } else { -1 });
    let resized = LAST.replace(now) != now;
    for round in 0..if resized { 7 } else { 5 } {
        if resized && round == 2 {
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
        slint::platform::update_timers_and_animations();
        surface.request_redraw();
        surface.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), size.width as usize);
        });
    }
    write_bmp(
        &dir.join(format!("{name}.bmp")),
        pixels.as_slice(),
        size.width,
        size.height,
    )?;
    Ok(())
}
/// requests.dart's connections segment: filters, rows by minute, the
/// detail beside the list or in a side sheet, and the menus.
/// theme.dart _PrimaryColorItem: the swatches, the menus and the custom
/// colour sheet, at the common and narrow widths, light and dark.
pub fn render_theme(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 1300));
    app.show()?;
    app.set_page(8);
    let edits = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = edits.clone();
    app.on_tool_action(move |action, a, b, _, _| sink.borrow_mut().push(format!("{action} {a} {b}")));
    crate::install_theme_picker(&app);
    let pointer = |x: f32, y: f32, button: slint::platform::PointerEventButton| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    let click = |x: f32, y: f32| pointer(x, y, slint::platform::PointerEventButton::Left);
    let mut appearance = crate::appearance::Appearance::default();
    crate::apply_appearance(&app, &appearance);
    app.set_page(6);
    // No footnote under MITM, which would push the settings down.
    app.set_mitm_by_core(true);
    app.set_open_logs(true);
    frame(&app, &surface, dir, "tools-outline")?;
    // ListItem.options: the title and the trailing value both open the menu.
    // The menu is anchored to the row, independently of the pointer's x.
    app.set_locale("en".into());
    // The core and MITM sections (v0.9.7) stand above the settings.
    for x in [340.0, 1100.0] {
        click(x, 924.0);
        frame(&app, &surface, dir, "tools-language-menu")?;
        click(985.0, 794.0);
        assert_eq!(&*edits.borrow(), &["locale en "]);
        edits.borrow_mut().clear();
        frame(&app, &surface, dir, "tools-language-closed")?;
    }
    app.set_locale("".into());
    let filled = appearance.edit("filled-prefix-icons", "true")?;
    crate::apply_appearance(&app, &filled);
    for (width, height) in [(1176, 1040), (380, 740)] {
        surface.set_size(PhysicalSize::new(width, height));
        for dark in [false, true] {
            app.set_dark(dark);
            frame(&app, &surface, dir, &format!("tools-filled-{width}-{dark}"))?;
        }
    }
    app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(160.0, 175.0),
    });
    frame(&app, &surface, dir, "tools-hover")?;
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(190.0, 400.0),
        delta_x: 0.0,
        delta_y: -589.0,
    });
    click(160.0, 506.0);
    frame(&app, &surface, dir, "tools-language-narrow")?;
    click(190.0, 417.0);
    assert_eq!(&*edits.borrow(), &["locale es "]);
    edits.borrow_mut().clear();
    // Even the final language must remain selectable in the shortest window.
    surface.set_size(PhysicalSize::new(380, 400));
    app.invoke_show_update_dialog("locale".into());
    frame(&app, &surface, dir, "tools-language-short")?;
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(180.0, 210.0),
        delta_x: 0.0,
        delta_y: -1000.0,
    });
    frame(&app, &surface, dir, "tools-language-scrolled")?;
    click(190.0, 340.0);
    assert_eq!(&*edits.borrow(), &["locale zh "]);
    edits.borrow_mut().clear();
    surface.set_size(PhysicalSize::new(380, 740));
    app.global::<crate::Appearance>().set_text_scale(1.4);
    frame(&app, &surface, dir, "tools-scale-140")?;
    app.set_dark(false);
    app.set_page(8);
    surface.set_size(PhysicalSize::new(1176, 1960));
    crate::apply_appearance(&app, &appearance.edit("text-scale-enable", "true")?);
    frame(&app, &surface, dir, "theme-list-icons")?;
    click(1090.0, 1323.67);
    assert_eq!(&*edits.borrow(), &["appearance filled-prefix-icons true"]);
    edits.borrow_mut().clear();
    {
        use slint::platform::{PointerEventButton::Left, WindowEvent};
        let at = |x| slint::LogicalPosition::new(x, 1657.67);
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(550.0) });
        app.window().dispatch_event(WindowEvent::PointerPressed { position: at(550.0), button: Left });
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(900.0) });
        frame(&app, &surface, dir, "theme-scale-draft")?;
        assert!(edits.borrow().is_empty());
        assert_eq!(app.global::<crate::Appearance>().get_text_scale(), 1.0);
        app.window().dispatch_event(WindowEvent::PointerReleased { position: at(900.0), button: Left });
        let saved = edits.borrow();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0], "appearance text-scale 1.25");
    }
    edits.borrow_mut().clear();
    surface.set_size(PhysicalSize::new(1176, 2160));
    crate::apply_appearance(&app, &appearance.edit("sidebar-blur", "true")?);
    assert!(app.get_sidebar_blur());
    app.set_backdrop_active(true);
    frame(&app, &surface, dir, "theme-sidebar-blur")?;
    app.set_backdrop_active(false);
    // Drop the focused slider and its scroll position before testing the top.
    app.set_page(6);
    frame(&app, &surface, dir, "tools-after-scale")?;
    app.set_page(8);
    surface.set_size(PhysicalSize::new(1176, 1300));
    crate::apply_appearance(&app, &appearance);
    frame(&app, &surface, dir, "theme-colors")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "theme-colors-dark")?;
    app.set_dark(false);
    // A chosen custom colour in the soft style: the reset button shows.
    appearance = appearance.edit("primary-color-add", "8E44AD")?.edit("color-style", "soft")?;
    crate::apply_appearance(&app, &appearance);
    frame(&app, &surface, dir, "theme-colors-custom")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "theme-colors-custom-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "theme-colors-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 1300));
    std::fs::write(dir.join("theme-colors.txt"), "")?;
    // The live preview's destinations, then a mode and a pure black choice.
    for (index, name) in [(1, "proxies"), (2, "profiles"), (3, "tools")] {
        // theme_summary.dart: the 120 px phone at the page's start.
        click(257.75 + 25.5 * index as f32, 291.67);
        if index == 2 {
            std::thread::sleep(std::time::Duration::from_millis(90));
            frame(&app, &surface, dir, "theme-live-sliding")?;
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
        frame(&app, &surface, dir, &format!("theme-live-{name}"))?;
    }
    click(680.0, 505.67);
    click(680.0, 676.67);
    let picked = edits.borrow().clone();
    assert_eq!(picked, ["theme-mode 深色 ", "appearance pure-black true"]);
    edits.borrow_mut().clear();
    // Clicks: a swatch, the style row, a swatch's menu, the add sheet.
    click(SWATCH_X + 52.0 * 2.0, SWATCH_Y);
    pointer(SWATCH_X + 52.0 * 3.0, SWATCH_Y, slint::platform::PointerEventButton::Right);
    frame(&app, &surface, dir, "theme-swatch-menu")?;
    click(20.0, 20.0);
    click(STYLE_X, STYLE_Y);
    frame(&app, &surface, dir, "theme-style-menu")?;
    click(20.0, 20.0);
    click(SWATCH_X + 52.0 * 10.0, SWATCH_Y);
    frame(&app, &surface, dir, "theme-color-sheet")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "theme-color-sheet-dark")?;
    app.set_dark(false);
    // palette.dart: a grid cell, the spectrum and the sliders.
    click(GRID_X, GRID_Y);
    frame(&app, &surface, dir, "theme-palette-grid-picked")?;
    click(SEGMENT_X + SEGMENT_STEP, SEGMENT_Y);
    click(PAD_X, PAD_Y);
    frame(&app, &surface, dir, "theme-palette-spectrum")?;
    click(SEGMENT_X + SEGMENT_STEP * 2.0, SEGMENT_Y);
    frame(&app, &surface, dir, "theme-palette-sliders")?;
    click(SLIDER_X, SLIDER_Y);
    frame(&app, &surface, dir, "theme-palette-slid")?;
    assert_eq!(edits.borrow().len(), 1, "palette clicks must stay inside the sheet");
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "theme-palette-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 1300));
    app.set_dark(true);
    frame(&app, &surface, dir, "theme-palette-sliders-dark")?;
    app.set_dark(false);
    std::fs::write(dir.join("theme-colors.txt"), edits.borrow().join("\n"))?;
    Ok(())
}
/// prism_ui's sheets: the stops, the drag and the ways out on a narrow
/// window, the side sheet and the card on a wide one; then the pages
/// scrolled to their end under the floating bar.
pub fn render_sheets(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use slint::platform::{PointerEventButton::Left, WindowEvent};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(400, 740));
    app.show()?;
    app.global::<crate::Sheets>().on_animated(|| true);
    crate::apply_appearance(&app, &crate::appearance::Appearance::default());
    app.set_profiles(ModelRc::new(VecModel::from(
        (0..14).map(|n| crate::ProfileRow { id: n.to_string().into(), name: format!("配置 {n}").into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    let at = |x: f32, y: f32| slint::LogicalPosition::new(x, y);
    let send = |event: WindowEvent| app.window().dispatch_event(event);
    let click = |x: f32, y: f32| {
        send(WindowEvent::PointerMoved { position: at(x, y) });
        send(WindowEvent::PointerPressed { position: at(x, y), button: Left });
        send(WindowEvent::PointerReleased { position: at(x, y), button: Left });
    };
    let look = |name: &str| frame(&app, &surface, dir, name);
    let wait = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    let settled = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        look(name)?;
        wait(700);
        look(name)?;
        look(name)
    };
    // Held 40 ms a step, then still or thrown.
    let drag = |from: f32, to: f32, still: bool, name: &str| -> Result<(), Box<dyn std::error::Error>> {
        send(WindowEvent::PointerMoved { position: at(200.0, from) });
        send(WindowEvent::PointerPressed { position: at(200.0, from), button: Left });
        for n in 1..=6 {
            wait(40);
            look(name)?;
            send(WindowEvent::PointerMoved { position: at(200.0, from + (to - from) * n as f32 / 6.0) });
        }
        if still { wait(150); }
        look(name)?;
        send(WindowEvent::PointerReleased { position: at(200.0, to), button: Left });
        settled(&format!("{name}-after"))
    };
    let wheel = |delta: f32| send(WindowEvent::PointerScrolled { position: at(200.0, 345.0), delta_x: 0.0, delta_y: delta });
    let open = || app.global::<crate::Dash>().get_sheet() != "";
    let dash = app.global::<crate::Dash>();

    // The short sheet keeps its one stop; a drag past the foot or a press
    // above it closes it, and a small one is taken back.
    dash.set_sheet("memory".into());
    look("sheet-start")?;
    wait(60);
    look("sheet-rising")?;
    settled("sheet-short")?;
    app.set_dark(true);
    settled("sheet-short-dark")?;
    app.set_dark(false);
    drag(345.0, 150.0, true, "sheet-to-tall")?;
    assert!(open());
    drag(90.0, 330.0, true, "sheet-to-short")?;
    assert!(open());
    wheel(-120.0);
    settled("sheet-wheel-up")?;
    wheel(120.0);
    settled("sheet-wheel-down")?;
    drag(345.0, 640.0, true, "sheet-away")?;
    assert!(!open(), "dragged away");
    dash.set_sheet("memory".into());
    settled("sheet-again")?;
    click(200.0, 100.0);
    look("sheet-leaving-start")?;
    wait(60);
    look("sheet-leaving")?;
    assert!(open(), "still on its way out");
    settled("sheet-left")?;
    assert!(!open(), "closed by the press outside");

    for width in [400, 900] {
        surface.set_size(PhysicalSize::new(width, 740));
        dash.set_sheet("services".into());
        settled(&format!("services-{width}"))?;
        assert!(app.invoke_escape_dialog());
        settled("gone")?;
        assert!(!open(), "closed by Escape");
        app.set_page(2);
        app.invoke_open_port_form();
        settled(&format!("ports-{width}"))?;
        assert!(app.invoke_escape_dialog());
        settled("gone")?;
        app.invoke_open_dav_form();
        settled(&format!("dav-{width}"))?;
        assert!(app.invoke_escape_dialog());
        settled("gone")?;
        app.invoke_open_hosts_entry();
        settled(&format!("hosts-{width}"))?;
        assert!(app.invoke_escape_dialog());
        settled("gone")?;
        app.invoke_open_profile_add();
        settled(&format!("profile-add-{width}"))?;
        wheel(-200.0);
        settled(&format!("profile-add-{width}-end"))?;
        assert!(app.invoke_escape_dialog());
        settled("gone")?;
        app.global::<crate::Banners>().set_failures(ModelRc::new(VecModel::from(vec![crate::FailureGroup { message: "dial tcp 203.0.113.7:443: i/o timeout".into(), labels: ModelRc::new(VecModel::from(vec!["机场 A".into(), "机场 B".into()])) }])));
        app.invoke_open_failure_details();
        settled(&format!("failures-{width}"))?;
        assert!(app.invoke_escape_dialog());
        settled("gone")?;
        app.invoke_open_configuration_popup();
        settled(&format!("configuration-{width}"))?;
        app.global::<crate::Sheets>().invoke_leave("configuration-popup".into());
        settled(&format!("after-all-{width}"))?;
        app.set_page(0);
    }

    // BottomInsetScope: the start and the end of each page.
    surface.set_size(PhysicalSize::new(400, 740));
    app.set_hosts_rows(ModelRc::new(VecModel::from(
        (0..16).map(|n| crate::HostsRow { index: n, key: format!("host-{n}.example").into(), detail: "203.0.113.7".into(), ..Default::default() }).collect::<Vec<_>>(),
    )));
    for page in [0, 2, 8, 9, 10, 12, 13, 14, 17, 18, 22, 26, 28] {
        app.set_page(page);
        settled(&format!("page-{page}"))?;
        send(WindowEvent::PointerScrolled { position: at(200.0, 400.0), delta_x: 0.0, delta_y: -9000.0 });
        settled(&format!("page-{page}-end"))?;
    }
    // motion.rs: the lens on its way, pressed, dragged past the end and at
    // rest.
    crate::motion::install(&app, true);
    crate::dashboard_cards::install(&app, |_, _| {});
    surface.set_size(PhysicalSize::new(400, 740));
    app.set_nav_has_proxies(true);
    // A page left open in the tools would come back with them.
    app.set_page(6);
    settled("dock-tools")?;
    app.set_page(0);
    settled("dock-rest")?;
    let moved = |x: f32| send(WindowEvent::PointerMoved { position: at(x, 690.0) });
    let steps = |name: &str, count: u32, ms: u64| -> Result<(), Box<dyn std::error::Error>> {
        for n in 0..count {
            wait(ms);
            look(&format!("{name}-{n}"))?;
        }
        Ok(())
    };
    // Four mobile tabs: the proxy cell is centred near x=158 at 400px.
    let proxy_x = 158.0;
    moved(proxy_x);
    steps("dock-hover", 3, 60)?;
    click(330.0, 690.0);
    send(WindowEvent::PointerExited);
    steps("dock-travel", 10, 40)?;
    settled("dock-arrived")?;
    assert_eq!(app.get_page(), 6, "a press on the last destination opens it");
    moved(330.0);
    send(WindowEvent::PointerPressed { position: at(330.0, 690.0), button: Left });
    for n in 1..=8 {
        wait(16);
        look("dock-drag")?;
        moved(330.0 + (proxy_x - 330.0) * n as f32 / 8.0);
    }
    steps("dock-drag", 3, 40)?;
    wait(120);
    send(WindowEvent::PointerReleased { position: at(proxy_x, 690.0), button: Left });
    send(WindowEvent::PointerExited);
    settled("dock-dragged")?;
    assert_eq!(app.get_page(), 1, "a drag ends on the destination under it");

    // ElasticPress on a button: hovered, pressed, pulled and let go.
    const ADD_BUTTON: (f32, f32) = (861.0, 48.0);
    app.set_page(2);
    surface.set_size(PhysicalSize::new(900, 700));
    settled("button-rest")?;
    let moved = |x: f32, y: f32| send(WindowEvent::PointerMoved { position: at(x, y) });
    let run = |steps: u32| {
        for _ in 0..steps {
            wait(16);
            slint::platform::update_timers_and_animations();
        }
    };
    moved(ADD_BUTTON.0, ADD_BUTTON.1);
    run(30);
    look("button-hover")?;
    send(WindowEvent::PointerPressed { position: at(ADD_BUTTON.0, ADD_BUTTON.1), button: Left });
    run(20);
    look("button-pressed")?;
    moved(ADD_BUTTON.0 + 40.0, ADD_BUTTON.1 + 20.0);
    run(20);
    look("button-pulled")?;
    let held = |app: &AppWindow| app.global::<crate::Motion>().get_elastic().iter().filter(|e| e.ticket > 0).count();
    assert_eq!(held(&app), 1);
    send(WindowEvent::PointerReleased { position: at(ADD_BUTTON.0 + 40.0, ADD_BUTTON.1 + 20.0), button: Left });
    send(WindowEvent::PointerExited);
    run(80);
    settled("button-released")?;
    assert_eq!(held(&app), 0, "it lies still again");

    // Titles too long for even cells, as the narrow window first shows them.
    crate::apply_locale(&app, Some("ru"));
    for width in [380, 560] {
        surface.set_size(PhysicalSize::new(width, 740));
        settled(&format!("dock-titles-{width}"))?;
    }
    crate::apply_locale(&app, Some("zh_CN"));

    // ThemeCrossFade: half way from the light window to the dark one.
    let mut appearance = crate::appearance::Appearance::default();
    assert!(crate::old_colours(&app, false, &appearance).is_none(), "nothing to fade from yet");
    assert!(crate::old_colours(&app, false, &appearance).is_none(), "the same colours");
    appearance.primary_color = Some(0xFF2E_7D32);
    let picture = crate::old_colours(&app, true, &appearance).expect("new colours");
    app.set_dark(true);
    crate::apply_appearance(&app, &appearance);
    PACE.set(40);
    crate::fade_colours(&app, picture);
    for n in 0..4 {
        wait(1500);
        look(&format!("theme-fade-{n}"))?;
    }
    PACE.set(1);
    settled("theme-faded")?;
    Ok(())
}



/// The banners: every level, stacked or one at a time, over the dialogs,
/// dragged away, and what a tap on several failures opens.
pub fn render_banners(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::banners::{self, Failure, Level, Notices};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    dashboard_cards(&app);
    banners::install(&app);
    app.set_connected(true);
    app.set_needs_setup(false);
    let ui = app.global::<crate::Banners>();
    let texts = || ui.get_rows().iter().filter(|r| r.shown).map(|r| r.text.to_string()).collect::<Vec<_>>();
    let run = |ms: u64| {
        let until = Instant::now() + std::time::Duration::from_millis(ms);
        while Instant::now() < until {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let event = |kind: &str, x: f32, y: f32| {
        use slint::platform::{PointerEventButton::Left as button, WindowEvent as E};
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(match kind {
            "move" => E::PointerMoved { position },
            "down" => E::PointerPressed { position, button },
            _ => E::PointerReleased { position, button },
        });
    };
    // Four at once: three stack, the fourth waits its turn.
    let mut notices = Notices::default();
    let test = |notices: &mut Notices| {
        for level in Level::ALL {
            notices.say(level, format!("{}: 这是一条消息。", level.name()));
        }
    };
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    app.set_page(2);
    frame(&app, &surface, dir, "banners-none")?;
    test(&mut notices);
    banners::accept(&notices.latest(), || false);
    run(60);
    frame(&app, &surface, dir, "banners-dropping")?;
    run(700);
    frame(&app, &surface, dir, "banners")?;
    assert_eq!(texts().len(), 3);
    app.set_dark(true);
    frame(&app, &surface, dir, "banners-dark")?;
    run(2700);
    frame(&app, &surface, dir, "banners-next")?;
    assert!(texts().iter().any(|t| t.starts_with("warning")) && texts().iter().any(|t| t.starts_with("error")), "{:?}", texts());
    run(7000);
    assert!(ui.get_rows().row_count() == 0);
    app.set_dark(false);

    // The dialogs: the same banner over each, and the error it answers itself.
    let long = "无法连接到 https://example.invalid/subscription/profile/configuration.yaml：连接在收到完整的响应之前被对方关闭，请检查网络或稍后重试。";
    app.invoke_show_configuration();
    run(60);
    frame(&app, &surface, dir, "banners-configuration")?;
    assert!(app.invoke_error_answered());
    notices.error(long);
    notices.success(banners::COPIED);
    notices.answer("只在对话框里显示");
    banners::accept(&notices.latest(), || app.invoke_error_answered());
    run(700);
    frame(&app, &surface, dir, "banners-configuration")?;
    assert_eq!(texts(), [banners::COPIED, long]);
    // Dragged up past half its way, it leaves; the dialog stays.
    event("move", 588.0, 100.0);
    event("down", 588.0, 100.0);
    for y in [80.0, 45.0, 10.0] {
        run(30);
        event("move", 588.0, y);
    }
    frame(&app, &surface, dir, "banners-dragged")?;
    event("up", 588.0, 10.0);
    run(400);
    assert_eq!(texts(), [long]);
    // What lies beside the banner still takes the click.
    assert!(app.invoke_escape_dialog());
    run(300);
    notices.info("再来一条");
    banners::accept(&notices.latest(), || app.invoke_error_answered());
    for (page, name) in [(0, "dashboard"), (1, "proxies"), (9, "general")] {
        app.set_page(page);
        run(120);
        frame(&app, &surface, dir, &format!("banners-{name}"))?;
    }
    app.set_live_preview(true);
    app.invoke_open_live_status();
    run(50);
    frame(&app, &surface, dir, "banners-live-status")?;
    assert!(app.invoke_escape_dialog());
    run(6500);
    assert_eq!(ui.get_rows().row_count(), 0);

    // Several failures: one banner, and a tap opens them by cause.
    let failure = |label: &str, message: &str| Failure { label: label.into(), message: message.into() };
    notices.failures(vec![failure("工作", "连接超时"), failure("家庭", "HTTP 404：找不到订阅"), failure("备用", "连接超时")]);
    banners::accept(&notices.latest(), || false);
    run(700);
    assert_eq!(texts(), ["3 项失败，点击查看"]);
    for kind in ["move", "down", "up"] {
        event(kind, 588.0, 100.0);
    }
    run(400);
    frame(&app, &surface, dir, "banners-failures")?;
    assert_eq!(texts().len(), 0);
    assert_eq!(ui.get_failures().row_count(), 2);
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    run(50);

    // Narrow: one at a time, an error first.
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "banners-narrow-none")?;
    assert!(!ui.get_stacked());
    test(&mut notices);
    banners::accept(&notices.latest(), || false);
    run(80);
    frame(&app, &surface, dir, "banners-narrow-dropping")?;
    run(600);
    frame(&app, &surface, dir, "banners-narrow")?;
    assert_eq!(texts().len(), 1);
    run(2900);
    frame(&app, &surface, dir, "banners-narrow-next")?;
    assert!(texts()[0].starts_with("error"), "{:?}", texts());
    app.global::<crate::Appearance>().set_text_scale(1.2);
    app.set_locale("ru".into());
    crate::i18n::select("ru");
    slint::select_bundled_translation("ru")?;
    app.global::<crate::I18n>().set_revision(1);
    ui.set_dark(true);
    notices.error(long);
    banners::accept(&notices.latest(), || false);
    run(6600);
    frame(&app, &surface, dir, "banners-narrow-ru")?;
    Ok(())
}

/// The narrow window's single column of cards, and their editor.
pub fn render_cards(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::{dashboard_cards as cards, dashboard_list as list, CardSort};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    dashboard_cards(&app);
    let calls = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = calls.clone();
    cards::install(&app, move |action, args| sink.borrow_mut().push(format!("{action} {}", args.join(" "))));
    let saved = Rc::new(std::cell::RefCell::new(list::Cards::default()));
    let keep = saved.clone();
    let mut everything = list::Cards::default().shown();
    everything.push("memoryInfo".into());
    list::install(&app, &list::Cards::read(&Some(everything)), move |shown| {
        let next = keep.borrow().keeping_others(&shown);
        *keep.borrow_mut() = next;
    });
    let sink = calls.clone();
    app.on_action(move |action| sink.borrow_mut().push(action.into()));
    let sink = calls.clone();
    app.on_set_mode(move |mode| sink.borrow_mut().push(format!("mode {mode}")));
    app.set_connected(true);
    app.set_needs_setup(false);
    app.set_mode("rule".into());
    app.set_system_proxy(true);
    app.set_connection_count("38".into());
    app.set_recent_count("1,204".into());
    app.set_dns_count("562".into());
    let groups: Vec<_> = ["节点选择", "自动选择", "流媒体", "Apple", "游戏"]
        .iter()
        .map(|name| crate::SummaryGroup { name: (*name).into(), now: "香港 01".into(), initial: name.chars().next().unwrap().to_string().into(), ..Default::default() })
        .collect();
    app.set_group_summary(ModelRc::new(VecModel::from(groups)));
    app.set_group_timeouts(1);
    let sort = app.global::<CardSort>();
    let shown = || sort.get_cards().iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let event = |kind: &str, x: f32, y: f32| {
        use slint::platform::{PointerEventButton::Left as button, WindowEvent as E};
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(match kind {
            "move" => E::PointerMoved { position },
            "down" => E::PointerPressed { position, button },
            _ => E::PointerReleased { position, button },
        });
    };
    let click = |x: f32, y: f32| {
        for kind in ["move", "down", "up"] {
            event(kind, x, y);
        }
    };
    let wait = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    let settled = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        for _ in 0..6 {
            frame(&app, &surface, dir, name)?;
            wait(110);
        }
        frame(&app, &surface, dir, name)
    };
    // Tall enough for the whole column, in both tones.
    surface.set_size(PhysicalSize::new(380, 2000));
    app.show()?;
    settled("cards")?;
    assert!(app.get_dashboard_mobile());
    assert!(!app.get_dashboard_tables());
    assert_eq!(app.global::<crate::Dash>().get_shown_count(), 2);
    app.set_dark(true);
    settled("cards-dark")?;
    app.set_dark(false);
    app.global::<crate::Appearance>().set_text_scale(1.2);
    settled("cards-large-text")?;
    app.global::<crate::Appearance>().set_text_scale(1.0);
    // The threshold counts the sidebar and the page's margins.
    surface.set_size(PhysicalSize::new(691, 740));
    settled("cards-691")?;
    assert!(app.get_dashboard_mobile());
    surface.set_size(PhysicalSize::new(692, 740));
    settled("cards-692")?;
    assert!(!app.get_dashboard_mobile());
    surface.set_size(PhysicalSize::new(380, 740));
    settled("cards-window")?;

    // Editing: the pencil, a drag past the next two cards, a badge, an add.
    click(342.0, 62.0);
    assert!(sort.get_editing());
    settled("cards-editing")?;
    let top = |card: &str| {
        let at = shown().iter().position(|c| c == card).unwrap();
        90.0 + sort.get_tops().row_data(at).unwrap() + sort.get_viewport()
    };
    let size = |card: &str| sort.get_sizes().row_data(shown().iter().position(|c| c == card).unwrap()).unwrap();
    assert_eq!(top("networkSpeed") - top("currentOutbound"), size("currentOutbound"));
    calls.borrow_mut().clear();
    let y = top("currentOutbound") + 20.0;
    event("move", 120.0, y);
    event("down", 120.0, y);
    let far = size("networkSpeed") + size("outboundMode") * 0.6;
    for step in 1..=6 {
        event("move", 120.0, y + far * step as f32 / 6.0);
    }
    settled("cards-dragging")?;
    event("up", 120.0, y + far);
    settled("cards-dropped")?;
    assert_eq!(shown()[..3], ["networkSpeed", "outboundMode", "currentOutbound"]);
    assert_eq!(saved.borrow().names()[..4], ["networkSpeed", "outboundMode", "vpnButton", "currentOutbound"]);
    assert!(calls.borrow().is_empty(), "a drag presses nothing: {:?}", calls.borrow());
    // Escape puts a held card back, and then leaves the editor.
    let y = top("networkSpeed") + 40.0;
    event("move", 120.0, y);
    event("down", 120.0, y);
    event("move", 120.0, y + 260.0);
    settled("cards-held")?;
    assert!(app.invoke_escape_back());
    event("up", 120.0, y + 260.0);
    settled("cards-put-back")?;
    assert_eq!(shown()[0], "networkSpeed");
    assert!(sort.get_editing());

    // A held card at the edge scrolls the rest under it.
    let y = top("networkSpeed") + 40.0;
    event("move", 120.0, y);
    event("down", 120.0, y);
    event("move", 120.0, 640.0);
    event("move", 120.0, 650.0);
    for _ in 0..70 {
        frame(&app, &surface, dir, "cards-edge")?;
        wait(22);
    }
    assert!(sort.get_viewport() < -300.0, "{}", sort.get_viewport());
    event("up", 120.0, 650.0);
    settled("cards-edge-dropped")?;
    assert!(shown().iter().position(|c| c == "networkSpeed").unwrap() > 3, "{:?}", shown());

    // Removing, down to the card that stays; then adding one back.
    surface.set_size(PhysicalSize::new(380, 2000));
    settled("cards-tall")?;
    click(362.0, top("outboundMode") + 14.0);
    frame(&app, &surface, dir, "cards-removing-start")?;
    wait(120);
    frame(&app, &surface, dir, "cards-removing")?;
    settled("cards-removed")?;
    assert!(!shown().contains(&"outboundMode".to_string()));
    assert_eq!(sort.get_addable().iter().collect::<Vec<_>>(), ["outboundMode", "usageToday"]);
    calls.borrow_mut().clear();
    for card in shown() {
        if card != list::OUTBOUND {
            click(362.0, top(&card) + 14.0);
            settled("cards-emptying")?;
        }
    }
    assert_eq!(shown(), [list::OUTBOUND]);
    assert!(!sort.get_services());
    // The status card wears its settings where the others are removed.
    click(362.0, top(list::OUTBOUND) + 14.0);
    settled("cards-status-settings")?;
    assert!(app.invoke_escape_dialog());
    settled("cards-only-outbound")?;
    assert_eq!(shown(), [list::OUTBOUND]);
    surface.set_size(PhysicalSize::new(380, 740));
    settled("cards-addable")?;
    let first = 90.0 + size(list::OUTBOUND) + 14.0 + 31.0 + 32.0;
    click(42.0, first);
    frame(&app, &surface, dir, "cards-adding-start")?;
    settled("cards-added")?;
    assert_eq!(shown(), [list::OUTBOUND, "networkSpeed"]);
    assert_eq!(saved.borrow().shown(), shown());
    assert!(app.invoke_escape_back());
    settled("cards-done")?;
    assert!(!sort.get_editing());

    // Out of the editor the cards work: a mode, a switch, the whole card.
    let all = list::Cards::default();
    *saved.borrow_mut() = all.clone();
    list::apply(&app, &all);
    surface.set_size(PhysicalSize::new(380, 2000));
    settled("cards-restored")?;
    calls.borrow_mut().clear();
    click(300.0, top("outboundMode") + 80.0);
    click(320.0, top("networkTakeover") + 18.0 + 26.0 + 12.0 + 29.0);
    click(320.0, top("intranetIp") + size("intranetIp") - 8.0 - 18.0 - 29.0);
    assert_eq!(*calls.borrow(), ["mode direct", "system-proxy", "save-general {\"allow-lan\":true}"], "{:?}", calls.borrow());
    click(120.0, top("serviceStatus") + 80.0);
    assert_eq!(app.global::<crate::Dash>().get_sheet(), "services");
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    frame(&app, &surface, dir, "cards-sheet-closed")?;
    click(120.0, top("profiles") + 110.0);
    assert_eq!(app.global::<crate::Dash>().get_sheet(), "profile");
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    frame(&app, &surface, dir, "cards-sheet-closed")?;
    click(60.0, top("connectionStats") + 40.0);
    assert_eq!(app.get_page(), 3);
    app.set_page(0);

    // Nothing running, no profile, no groups; and longer words.
    let mut none = crate::worker::Snapshot::default();
    none.settings.dashboard_view.cards = all;
    app.set_connected(false);
    app.set_local_ip("—".into());
    app.set_proxy_port("—".into());
    app.set_group_summary(ModelRc::new(VecModel::default()));
    app.set_group_timeouts(0);
    cards::apply(&app, &none);
    settled("cards-stopped")?;
    app.set_connected(true);
    cards::apply(&app, &dashboard_sample());
    for code in ["en", "ru"] {
        app.set_locale(code.into());
        crate::i18n::select(code);
        slint::select_bundled_translation(code).unwrap();
        let global = app.global::<crate::I18n>();
        global.set_revision(global.get_revision() + 1);
        settled(&format!("cards-{code}"))?;
        sort.set_editing(true);
        settled(&format!("cards-editing-{code}"))?;
        sort.set_editing(false);
    }
    // _FlowDashboard: the same cards in two columns, and their editor.
    app.set_locale("zh".into());
    crate::i18n::select("zh");
    slint::select_bundled_translation("").unwrap();
    let global = app.global::<crate::I18n>();
    global.set_revision(global.get_revision() + 1);
    let mut every = list::Cards::default().shown();
    every.push("memoryInfo".into());
    let every = list::Cards::read(&Some(every));
    *saved.borrow_mut() = every.clone();
    list::apply(&app, &every);
    surface.set_size(PhysicalSize::new(1000, 1400));
    settled("flow")?;
    assert_eq!(app.get_dashboard_columns(), 2);
    assert!(!app.get_dashboard_mobile());
    sort.set_editing(true);
    settled("flow-editing")?;
    // The memory card, held over the LAN card's place, takes it once it has
    // hung there; the cards make way, and the order the rows read in is saved.
    let (x, y) = (236.0 + 375.0 + 120.0, 85.0 + 980.0 + 60.0);
    // The badges answer while editing.
    click(236.0 + 736.0 - 7.0 - 44.0, 85.0 + 980.0);
    settled("flow-memory-settings")?;
    let opened = app.invoke_escape_dialog();
    settled("flow-memory-settings-closed")?;
    assert!(opened, "the memory card's settings open from its badge");
    event("move", x, y);
    event("down", x, y);
    frame(&app, &surface, dir, "flow-pressed")?;
    let pressed = sort.get_lifted();
    wait(300);
    frame(&app, &surface, dir, "flow-pressed")?;
    assert_eq!(sort.get_lifted(), "memoryInfo", "at once {pressed:?}");
    for step in 1..=8 {
        event("move", x - 375.0 * step as f32 / 8.0, y - 380.0 * step as f32 / 8.0);
    }
    wait(60);
    frame(&app, &surface, dir, "flow-held")?;
    settled("flow-made-way")?;
    assert_eq!(shown()[4], "intranetIp", "the order waits for the drop");
    event("up", x - 375.0, y - 380.0);
    settled("flow-dropped")?;
    assert_eq!(shown()[4..], ["memoryInfo", "intranetIp", "serviceStatus", "profiles", "proxyGroups", "connectionStats"]);
    assert_eq!(saved.borrow().shown(), shown());
    // A wide card above the first row goes first; Escape puts one back.
    let y = 85.0 + 222.0 + 100.0;
    event("move", 500.0, y);
    event("down", 500.0, y);
    event("move", 500.0, y - 200.0);
    event("move", 500.0, y - 222.0);
    settled("flow-wide-held")?;
    event("up", 500.0, y - 222.0);
    settled("flow-wide-dropped")?;
    assert_eq!(shown()[..2], ["networkSpeed", "currentOutbound"]);
    event("move", 500.0, y);
    event("down", 500.0, y);
    event("move", 500.0, y + 400.0);
    settled("flow-escape-held")?;
    assert!(app.invoke_escape_back());
    event("up", 500.0, y + 400.0);
    settled("flow-put-back")?;
    assert_eq!(shown()[..2], ["networkSpeed", "currentOutbound"]);
    assert!(sort.get_editing());
    // Removing the LAN card, now beside the memory card, closes its gap; the
    // addable ones sit two to a row.
    click(236.0 + 736.0 - 7.0, 85.0 + 600.0 - 0.0);
    frame(&app, &surface, dir, "flow-removing")?;
    settled("flow-removed")?;
    assert!(!shown().contains(&"intranetIp".to_string()), "{:?}", shown());
    assert_eq!(sort.get_addable().iter().collect::<Vec<_>>(), ["intranetIp", "usageToday"]);
    app.set_dark(true);
    settled("flow-editing-dark")?;
    app.set_dark(false);
    sort.set_editing(false);
    surface.set_size(PhysicalSize::new(1000, 740));
    settled("flow-window")?;

    // A wider window has no editor.
    sort.set_editing(true);
    surface.set_size(PhysicalSize::new(1176, 816));
    settled("cards-desktop")?;
    assert!(!sort.get_editing());
    Ok(())
}

/// home.dart, navigation_bar.dart, navigation_dock.dart and sidebar.dart: the
/// destinations beside, over and below the page as the window narrows.
pub fn render_navigation(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    let edits = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = edits.clone();
    app.on_tool_action(move |action, a, b, _, _| sink.borrow_mut().push(format!("{action} {a} {b}")));
    crate::install_theme_picker(&app);
    let mut appearance = crate::appearance::Appearance::default();
    crate::apply_appearance(&app, &appearance);
    let press = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Left });
    };
    let release = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Left });
    };
    let click = |x: f32, y: f32| {
        press(x, y);
        release(x, y);
    };
    let wait = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    // Settles what is moving before looking.
    let settled = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        frame(&app, &surface, dir, name)?;
        wait(450);
        frame(&app, &surface, dir, name)
    };
    // views/navigation.dart: cover every combination of the four gates.
    let targets = || app.get_entries().iter().map(|entry| entry.target).collect::<Vec<_>>();
    for width in [601, 600] {
        surface.set_size(PhysicalSize::new(width, 740));
        settled(&format!("nav-breakpoint-{width}"))?;
        for mask in 0..16 {
            let proxies = mask & 1 != 0;
            let capture = mask & 2 != 0;
            let logs = mask & 4 != 0;
            let usage = mask & 8 != 0;
            app.set_nav_has_proxies(proxies);
            app.set_mitm_enabled(capture);
            app.set_mitm_capture(true);
            app.set_open_logs(logs);
            app.set_traffic_statistics(usage);
            let mut expected = vec![0];
            if capture { expected.push(3); }
            if proxies { expected.push(1); }
            expected.push(2);
            if width > 600 {
                if !capture { expected.push(3); }
                if logs { expected.push(5); }
                if usage { expected.push(31); }
            }
            expected.push(6);
            assert_eq!(targets(), expected, "width={width}, mask={mask}");
        }
    }
    app.set_mitm_capture(false);
    app.set_open_logs(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    settled("sidebar-expanded")?;
    assert_eq!(app.get_side_width(), 220.0);
    click(24.0, 26.0);
    assert_eq!(edits.borrow().last().unwrap(), "appearance sidebar-expanded false");
    frame(&app, &surface, dir, "sidebar-collapsing-start")?;
    wait(60);
    frame(&app, &surface, dir, "sidebar-collapsing")?;
    settled("sidebar-collapsed")?;
    assert_eq!(app.get_side_width(), 48.0);
    click(24.0, 123.0);
    assert_eq!(app.get_page(), 1);
    app.set_dark(true);
    settled("sidebar-collapsed-dark")?;
    app.set_dark(false);
    click(24.0, 26.0);
    assert_eq!(edits.borrow().last().unwrap(), "appearance sidebar-expanded true");
    settled("sidebar-expanded-again")?;
    // Each destination keeps the page opened in it; the one shown stays put.
    app.set_page(8);
    settled("kept-theme")?;
    click(100.0, 123.0);
    settled("kept-away")?;
    assert_eq!(app.get_page(), 1);
    for _ in 0..2 {
        click(100.0, 300.0);
        settled("kept-back")?;
        assert_eq!(app.get_page(), 8);
    }
    app.set_app_override_page("tun".into());
    app.set_page(11);
    settled("kept-tun")?;
    click(100.0, 167.0);
    settled("kept-profiles")?;
    assert_eq!(app.get_page(), 2);
    app.set_app_override_page("custom".into());
    app.set_page(11);
    settled("kept-custom")?;
    click(100.0, 300.0);
    settled("kept-tun-again")?;
    assert_eq!((app.get_page(), app.get_app_override_page().as_str()), (11, "tun"));
    click(100.0, 167.0);
    settled("kept-custom-again")?;
    assert_eq!((app.get_page(), app.get_app_override_page().as_str()), (11, "custom"));
    assert!(app.invoke_escape_back());
    assert_eq!(app.get_page(), 2);
    app.set_page(1);
    settled("kept-done")?;

    // 601 to 840: the labels come over the page, and go with a choice, a
    // press beside them or Escape; the setting is not touched.
    let told = edits.borrow().len();
    surface.set_size(PhysicalSize::new(700, 740));
    settled("laptop")?;
    assert_eq!(app.get_side_width(), 48.0);
    click(24.0, 26.0);
    settled("laptop-open")?;
    click(100.0, 167.0);
    settled("laptop-chosen")?;
    assert_eq!(app.get_page(), 2);
    click(24.0, 26.0);
    settled("laptop-open-again")?;
    assert!(app.invoke_escape_back());
    settled("laptop-escaped")?;
    assert!(app.invoke_escape_back() || app.get_page() == 2);
    click(24.0, 26.0);
    settled("laptop-open-outside")?;
    click(500.0, 400.0);
    settled("laptop-dismissed")?;
    assert_eq!(app.get_page(), 2);
    assert_eq!(edits.borrow().len(), told);

    // A page opened from another covers the bar and has the arrow back.
    surface.set_size(PhysicalSize::new(380, 740));
    app.set_page(6);
    settled("narrow-root")?;
    app.set_page(8);
    settled("narrow-pushed")?;
    for x in [60.0, 190.0, 320.0] {
        click(x, 690.0);
        assert_eq!(app.get_page(), 8, "the bar is gone");
    }
    click(34.0, 58.0);
    settled("narrow-popped")?;
    assert_eq!(app.get_page(), 6);
    app.set_dark(true);
    app.set_page(29);
    settled("narrow-pushed-dark")?;
    app.set_dark(false);
    app.set_page(6);
    settled("narrow-root-again")?;
    app.set_page(2);

    // Up to 600: the bar below, and the pages change places.
    surface.set_size(PhysicalSize::new(601, 740));
    settled("width-601")?;
    assert!(!app.get_narrow());
    surface.set_size(PhysicalSize::new(600, 740));
    settled("width-600")?;
    assert!(app.get_narrow());
    surface.set_size(PhysicalSize::new(380, 740));
    settled("dock-profiles")?;
    click(80.0, 690.0);
    assert_eq!(app.get_page(), 0);
    frame(&app, &surface, dir, "tab-fading-start")?;
    wait(100);
    frame(&app, &surface, dir, "tab-fading")?;
    settled("tab-faded")?;
    appearance = appearance.edit("tab-animation", "slide")?;
    crate::apply_appearance(&app, &appearance);
    click(310.0, 690.0);
    assert_eq!(app.get_page(), 6);
    wait(80);
    frame(&app, &surface, dir, "tab-sliding")?;
    settled("tab-slid")?;
    // Dragging the lens: it lands on the nearest destination.
    press(310.0, 690.0);
    for x in [300.0, 260.0, 200.0, 150.0, 130.0] {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, 690.0) });
    }
    settled("dock-dragging")?;
    release(130.0, 690.0);
    settled("dock-dragged")?;
    assert_eq!(app.get_page(), 1);
    app.set_open_logs(true);
    click(190.0, 20.0);
    settled("dock-logs")?;
    assert_eq!(targets(), [0, 1, 2, 6]);
    app.set_page(6);
    settled("tools-narrow")?;
    click(120.0, 126.0);
    assert_eq!(app.get_page(), 3);
    settled("tools-requests")?;
    assert!(app.invoke_escape_back());
    assert_eq!(app.get_page(), 6);
    settled("tools-returned")?;
    click(120.0, 238.0);
    assert_eq!(app.get_page(), 5);
    settled("tools-logs")?;
    assert!(app.invoke_escape_back());
    settled("tools-after-logs")?;
    click(120.0, 294.0);
    assert_eq!(app.get_page(), 31);
    assert!(app.invoke_escape_back());
    app.set_mitm_capture(true);
    settled("dock-capturing")?;
    assert_eq!(targets(), [0, 3, 1, 2, 6]);
    click(124.0, 690.0);
    assert_eq!(app.get_page(), 3);
    assert!(!app.invoke_escape_back());
    settled("dock-request-selected")?;
    app.set_nav_has_proxies(false);
    settled("dock-no-groups")?;
    assert_eq!(targets(), [0, 3, 2, 6]);
    app.set_nav_has_proxies(true);
    app.set_mitm_enabled(false);
    app.set_mitm_capture(false);
    app.set_page(2);
    appearance = appearance.edit("floating-bar", "false")?;
    crate::apply_appearance(&app, &appearance);
    settled("docked")?;
    click(30.0, 700.0);
    assert_eq!(app.get_page(), 0);
    app.set_dark(true);
    settled("docked-dark")?;
    app.global::<crate::Appearance>().set_text_scale(1.4);
    settled("docked-scale-140")?;
    appearance = appearance.edit("floating-bar", "true")?;
    crate::apply_appearance(&app, &appearance);
    app.global::<crate::Appearance>().set_text_scale(1.4);
    settled("dock-scale-140")?;
    crate::apply_appearance(&app, &appearance);
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 400));
    settled("smallest")?;
    // theme.dart's two settings and what the live preview makes of them.
    for (width, name) in [(1176, "theme"), (380, "theme-narrow")] {
        surface.set_size(PhysicalSize::new(width, 2100));
        app.set_page(8);
        settled(name)?;
        appearance = appearance.edit("floating-bar", "false")?;
        crate::apply_appearance(&app, &appearance);
        settled(&format!("{name}-docked"))?;
        appearance = appearance.edit("floating-bar", "true")?;
        crate::apply_appearance(&app, &appearance);
    }
    Ok(())
}

/// general.dart (v0.9.5): the six sections, the 用户代理 list and the logs
/// page's menu with 日志级别.
/// disclaimerNoServiceStatement.
const STATEMENT: &str = "本软件自身不提供任何代理服务器、节点、订阅、机场或网络接入服务，也不与任何此类服务的提供者存在合作、代理或担保关系。";

/// tailscale.dart: the entry, the page in each phase, its dialogs.
/// views/usage: 流量统计 over a week of made-up traffic, wide and narrow,
/// with an hour picked, the detail sheet and the full list.
pub fn render_usage(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::usage::{Db, Dimension, Period, Sample};
    use chrono::{Duration, Local, TimeZone};
    std::fs::create_dir_all(dir)?;
    let path = dir.join("usage.sqlite");
    let _ = std::fs::remove_file(&path);
    let mut db = Db::open(&path)?;
    let today = Local::now().date_naive();
    let apps = ["chrome.exe", "Code.exe", "Telegram.exe", "steam.exe", "", "WeChat.exe", "git.exe"];
    let domains = ["youtube.com", "github.com", "telegram.org", "steamcontent.com", "", "qq.com", "googlevideo.com"];
    let nodes = ["香港 01", "日本 02", "新加坡 01", "美国 03"];
    let mut samples = Vec::new();
    for back in 0..9i64 {
        let date = today - Duration::days(back);
        for hour in 0..24u32 {
            if back == 0 && hour > 15 {
                break;
            }
            for (i, app) in apps.iter().enumerate() {
                let weight = ((hour as i64 * 7 + i as i64 * 13 + back * 5) % 17 + 1) * (if (8..23).contains(&hour) { 6 } else { 1 });
                let time = Local.from_local_datetime(&date.and_hms_opt(hour, 30, 0).unwrap()).single().unwrap();
                samples.push(Sample {
                    slot: time.timestamp_millis(),
                    app: app.to_string(),
                    domain: domains[i].into(),
                    host: format!("www.{}", domains[i]),
                    node: nodes[i % nodes.len()].into(),
                    direct: i == 5 || i == 6,
                    up: weight * 90_000 / (i as i64 + 1),
                    down: weight * 2_400_000 / (i as i64 + 1),
                });
            }
        }
    }
    db.ingest_all(&[(1, samples)])?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    app.global::<crate::Usage>().on_ring(crate::update_ui::percent_ring);
    crate::usage_bars::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    app.set_traffic_statistics(true);
    app.set_page(31);
    let mut state = crate::usage_ui::State::default();
    let show = |state: &crate::usage_ui::State, period: Period, recording: bool| {
        let view = crate::usage_ui::read(&db, state, period, recording, today);
        crate::usage_ui::apply(&app, Some(&view), true);
    };
    show(&state, Period::Day, true);
    frame(&app, &surface, dir, "wide-day")?;
    state.selected = Some(10);
    show(&state, Period::Day, true);
    frame(&app, &surface, dir, "wide-day-hour")?;
    state.selected = None;
    show(&state, Period::Week, true);
    frame(&app, &surface, dir, "wide-week")?;
    // usage_bars_motion.dart: the week's bars part way into the month's,
    // and the ring on its way, with the clock held still.
    crate::usage_bars::preview_hold(&app, Some(100.0));
    show(&state, Period::Month, true);
    for (name, at) in [("wide-morph-early", 100.06), ("wide-morph-mid", 100.16), ("wide-morph-late", 100.4)] {
        crate::usage_bars::preview_hold(&app, Some(at));
        frame(&app, &surface, dir, name)?;
    }
    crate::usage_bars::preview_hold(&app, Some(105.0));
    frame(&app, &surface, dir, "wide-month")?;
    crate::usage_bars::preview_hold(&app, None);
    show(&state, Period::Week, true);
    state.detail = Some((Dimension::App, "chrome.exe".into()));
    show(&state, Period::Week, true);
    app.invoke_open_usage_detail();
    frame(&app, &surface, dir, "wide-detail")?;
    app.invoke_escape_dialog();
    state.detail = None;
    surface.set_size(PhysicalSize::new(560, 900));
    show(&state, Period::Month, false);
    frame(&app, &surface, dir, "narrow-month-off")?;
    state.offset = 3;
    show(&state, Period::Day, true);
    frame(&app, &surface, dir, "narrow-day-old")?;
    state.offset = 0;
    state.all = Some((Dimension::Domain, String::new()));
    show(&state, Period::Week, true);
    app.set_page(32);
    frame(&app, &surface, dir, "narrow-all")?;
    state.all = None;
    app.set_page(31);
    // usage_today.dart on the dashboard: a slot of the wide grid, its edit
    // and slot sheet, and the narrow window's card, on and off.
    dashboard_cards(&app);
    let recent = crate::usage_ui::Recent { today, days: crate::usage::recent(&db, today)?, error: false };
    crate::usage_ui::apply_recent(&app, Some(&recent));
    let slots = crate::dashboard_list::Slots::default().replacing(3, "usageToday").unwrap();
    crate::dashboard_list::apply_slots(&app, &slots);
    app.set_connected(true);
    app.set_page(0);
    surface.set_size(PhysicalSize::new(1440, 960));
    frame(&app, &surface, dir, "dash-wide")?;
    app.global::<crate::CardSort>().set_editing(true);
    frame(&app, &surface, dir, "dash-wide-editing")?;
    app.invoke_open_slot_sheet(3);
    frame(&app, &surface, dir, "dash-slot-sheet")?;
    app.invoke_escape_dialog();
    app.global::<crate::CardSort>().set_editing(false);
    app.set_traffic_statistics(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(&app, &surface, dir, "dash-compact-off")?;
    let names = ["currentOutbound", "usageToday", "networkSpeed"].map(String::from).to_vec();
    crate::dashboard_list::apply(&app, &crate::dashboard_list::Cards::read(&Some(names)));
    surface.set_size(PhysicalSize::new(560, 900));
    frame(&app, &surface, dir, "dash-narrow-off")?;
    app.set_traffic_statistics(true);
    frame(&app, &surface, dir, "dash-narrow")?;
    app.set_page(31);
    drop(db);
    let empty = dir.join("usage-empty.sqlite");
    let _ = std::fs::remove_file(&empty);
    let blank = Db::open(&empty)?;
    let view = crate::usage_ui::read(&blank, &state, Period::Day, false, today);
    crate::usage_ui::apply(&app, Some(&view), false);
    app.set_dark(true);
    frame(&app, &surface, dir, "narrow-empty-dark")?;
    drop(blank);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&empty);
    Ok(())
}

pub fn render_tailscale(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    app.on_tool_action(|_, _, _, _, _| {});
    app.set_tailnet_phase_label("未开启".into());
    app.set_page(6);
    frame(&app, &surface, dir, "entry")?;
    app.set_page(29);
    app.set_tailnet_default_hostname("desktop-pc".into());
    app.set_tailnet_profile("示例配置".into());
    frame(&app, &surface, dir, "off")?;
    app.set_tailnet_enable(true);
    app.set_tun(true);
    app.set_tailnet_phase("needsLogin".into());
    app.set_tailnet_phase_label("需要登录".into());
    app.set_tailnet_login_url("https://login.example/a/1".into());
    app.set_tailnet_control_url("https://headscale.example.com".into());
    app.set_tailnet_auth_set(true);
    app.set_tailnet_inbound_tcp("22, 3389".into());
    frame(&app, &surface, dir, "needs-login")?;
    app.set_tailnet_phase("connected".into());
    app.set_tailnet_phase_label("已连接".into());
    app.set_tailnet_login_url("".into());
    app.set_tailnet_name("example.ts.net".into());
    app.set_tailnet_own_name("desktop-pc".into());
    app.set_tailnet_own_addrs(ModelRc::new(VecModel::from(
        [("100.64.0.7", "IPv4"), ("fd7a:115c:a1e0::7", "IPv6")]
            .iter()
            .map(|(a, k)| crate::ItemRow { id: (*a).into(), title: (*a).into(), detail: (*k).into(), tail: Default::default() })
            .collect::<Vec<_>>(),
    )));
    app.set_tailnet_online(3);
    app.set_tailnet_peers(5);
    app.set_tailnet_proxy("香港".into());
    app.set_tailnet_accept_routes(true);
    frame(&app, &surface, dir, "connected")?;
    let rows = [("group", "节点选择", "select"), ("group", "香港", "url-test"), ("node", "HK 01", "ss"), ("node", "JP 01", "trojan")];
    app.set_tailnet_targets(ModelRc::new(VecModel::from(
        rows.iter().map(|(s, n, t)| crate::ItemRow { id: (*n).into(), title: (*n).into(), detail: (*t).into(), tail: (*s).into() }).collect::<Vec<_>>(),
    )));
    app.invoke_open_tailnet_proxy();
    frame(&app, &surface, dir, "proxy-picker")?;
    app.invoke_escape_dialog();
    app.invoke_tailnet_change("enable".into(), "false".into(), true, false);
    frame(&app, &surface, dir, "confirm-off")?;
    app.invoke_escape_dialog();
    app.invoke_tailnet_change("control-url".into(), "https://c".into(), false, true);
    frame(&app, &surface, dir, "confirm-change")?;
    app.invoke_escape_dialog();
    // tailscale_status.dart TailnetView, filled as the worker fills it.
    let settings = crate::tailscale::Tailscale { enable: true, exit_node: "100.64.0.2".into(), ..Default::default() };
    let status = crate::tailscale::Status::from_json(&serde_json::json!({
        "state": "running", "name": "example.ts.net", "exitNode": "n2",
        "own": {"id": "me", "name": "desktop-pc", "addrs": ["100.64.0.7", "fd7a:115c:a1e0::7"]},
        "peers": [
            {"id": "n1", "name": "nas", "dnsName": "nas.example.ts.net.", "addrs": ["100.64.0.3", "fd7a:115c:a1e0::3"], "os": "linux", "online": true, "exitOption": false, "routes": ["192.168.1.0/24"], "rx": 52_428_800u64, "tx": 1_048_576u64},
            {"id": "n2", "name": "router", "dnsName": "", "addrs": ["100.64.0.2"], "os": "linux", "online": true, "exitOption": true, "rx": 7_340_032u64, "tx": 2_097_152u64},
            {"id": "n3", "name": "phone", "dnsName": "", "addrs": ["100.64.0.4"], "os": "android", "online": true, "exitOption": true},
            {"id": "n4", "name": "laptop", "dnsName": "", "addrs": ["100.64.0.5"], "os": "windows", "online": false, "lastSeen": 1_700_000_000_000i64, "keyExpiry": 1_800_000_000_000i64}
        ]
    }));
    let mut view = crate::worker::Tailnet { phase: crate::tailscale::Phase::Connected, status: Some(status.clone()), concord: true, ..Default::default() };
    crate::set_tailnet(&app, &settings, &view);
    app.set_page(30);
    frame(&app, &surface, dir, "view-connected")?;
    app.invoke_open_tailnet_exit();
    frame(&app, &surface, dir, "view-exit-picker")?;
    app.invoke_escape_dialog();
    view.exit_pending = Some("phone".into());
    crate::set_tailnet(&app, &settings, &view);
    frame(&app, &surface, dir, "view-exit-switching")?;
    view.exit_pending = None;
    view.peer = Some("n1".into());
    view.ping = Some(("100.64.0.3".into(), Some("直连 12 ms".into())));
    crate::set_tailnet(&app, &settings, &view);
    app.invoke_open_tailnet_peer();
    frame(&app, &surface, dir, "view-peer")?;
    app.invoke_escape_dialog();
    for (phase, name) in [
        (crate::tailscale::Phase::Off, "view-off"),
        (crate::tailscale::Phase::NeedsLogin, "view-needs-login"),
        (crate::tailscale::Phase::NeedsApproval, "view-approval"),
        (crate::tailscale::Phase::Failed, "view-failed"),
        (crate::tailscale::Phase::Connecting, "view-connecting"),
        (crate::tailscale::Phase::Suspended, "view-suspended"),
    ] {
        let mut s = status.clone();
        s.state = match phase {
            crate::tailscale::Phase::NeedsLogin => "needsLogin",
            crate::tailscale::Phase::NeedsApproval => "needsApproval",
            crate::tailscale::Phase::Failed => "failed",
            _ => "starting",
        }
        .into();
        s.login_url = if phase == crate::tailscale::Phase::NeedsLogin { "https://login.example/a/1".into() } else { String::new() };
        let v = crate::worker::Tailnet { phase, status: Some(s), concord: true, ..Default::default() };
        crate::set_tailnet(&app, &settings, &v);
        app.set_tailnet_phase(phase.id().into());
        frame(&app, &surface, dir, name)?;
    }
    // tailnet_status.dart TailnetLiveStatus: the dashboard's status button
    // and its card, ahead of the running core's.
    crate::set_tailnet(&app, &settings, &view);
    app.set_tailnet_phase("connected".into());
    app.set_connected(true);
    app.set_page(0);
    frame(&app, &surface, dir, "live-pill-connected")?;
    app.invoke_open_live_status();
    frame(&app, &surface, dir, "live-connected")?;
    app.invoke_escape_dialog();
    for (phase, name) in [(crate::tailscale::Phase::NeedsLogin, "needs-login"), (crate::tailscale::Phase::Failed, "failed")] {
        let mut s = status.clone();
        s.state = if phase == crate::tailscale::Phase::Failed { "failed".into() } else { "needsLogin".into() };
        s.error = if phase == crate::tailscale::Phase::Failed { "control server unreachable".into() } else { String::new() };
        let v = crate::worker::Tailnet { phase, status: Some(s), concord: true, ..Default::default() };
        crate::set_tailnet(&app, &settings, &v);
        frame(&app, &surface, dir, &format!("live-pill-{name}"))?;
        app.invoke_open_live_status();
        frame(&app, &surface, dir, &format!("live-{name}"))?;
        app.invoke_escape_dialog();
    }
    // A stopped core leaves only its own card (tailnetLive).
    app.set_connected(false);
    frame(&app, &surface, dir, "live-pill-core-stopped")?;
    app.set_connected(true);
    crate::set_tailnet(&app, &settings, &view);
    app.set_tailnet_phase("connected".into());
    surface.set_size(PhysicalSize::new(380, 740));
    app.set_dark(true);
    frame(&app, &surface, dir, "view-connected-narrow-dark")?;
    app.set_page(29);
    frame(&app, &surface, dir, "connected-narrow-dark")?;
    Ok(())
}

pub fn render_general(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    // The first start's consent, and the statement to restate.
    crate::disclaimer::install(&app);
    app.set_consent_open(true);
    frame(&app, &surface, dir, "consent")?;
    for (typed, name) in [("", "consent-restate"), ("别的内容", "consent-mismatch"), (STATEMENT, "consent-restated")] {
        app.set_consent_restating(true);
        app.set_consent_typed(typed.into());
        frame(&app, &surface, dir, name)?;
    }
    app.set_dark(true);
    frame(&app, &surface, dir, "consent-restated-dark")?;
    app.set_consent_restating(false);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "consent-narrow-dark")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_dark(false);
    app.set_consent_open(false);
    let calls = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = calls.clone();
    app.on_tool_action(move |action, a, b, _, _| sink.borrow_mut().push(format!("{action} {a} {b}")));
    let sink = calls.clone();
    app.on_save_general(move |lan, level, process| sink.borrow_mut().push(format!("save-general {lan} {level} {process}")));
    let pointer = |x: f32, y: f32, button: slint::platform::PointerEventButton| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    let click = |x: f32, y: f32| pointer(x, y, slint::platform::PointerEventButton::Left);
    let scroll = |dy: f32| app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(680.0, 500.0), delta_x: 0.0, delta_y: dy });
    let requests = crate::http_prefs::Requests::default()
        .edit("add", "mihomo/1.19.0 (Windows NT 10.0; Win64; x64) a rather long agent string that wraps onto a second line")?
        .edit("select", "clash-verge/v2.4.2")?;
    app.set_ua_entries(ModelRc::new(VecModel::from(requests.entries().into_iter().map(slint::SharedString::from).collect::<Vec<_>>())));
    app.set_ua_selected("clash-verge/v2.4.2".into());
    crate::install_ua_check(&app);
    crate::hosts_ui::install(&app);
    crate::install_general_input_check(&app);
    crate::install_port_check(&app);
    crate::on_demand_ui::install(&app);
    app.set_port_mixed(17890);
    app.set_port_controller(19090);
    let hosts = vec![
        ("api.example.com".to_string(), "1.1.1.1".to_string()),
        ("cdn.example.com".to_string(), "2.2.2.2, 2001:db8::2".to_string()),
        ("ads.example.net".to_string(), "0.0.0.0".to_string()),
    ];
    crate::hosts_ui::set_entries(&app, &hosts, &[("ads.example.net".to_string(), "广告过滤".to_string())]);
    app.set_open_logs(true);
    app.set_page(9);
    frame(&app, &surface, dir, "general")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "general-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    app.global::<crate::Appearance>().set_text_scale(1.4);
    frame(&app, &surface, dir, "general-narrow-large")?;
    app.global::<crate::Appearance>().set_text_scale(1.0);
    surface.set_size(PhysicalSize::new(1176, 816));
    // Switches save at once, as ConfigToggleItem does.
    click(330.0, 565.0);
    assert!(!app.get_check_certificate());
    scroll(-300.0);
    click(1089.0, 455.0);
    assert!(app.get_allow_lan());
    scroll(300.0);
    scroll(-1200.0);
    // Above the editor section (external_editor), which ends the page;
    // the YAML overrides row stands in between.
    scroll(157.0);
    frame(&app, &surface, dir, "general-scrolled")?;
    click(680.0, TIMEOUT_ROW_Y);
    frame(&app, &surface, dir, "general-timeout-menu")?;
    click(GENERAL_TIMEOUT_X, GENERAL_TIMEOUT_Y);
    frame(&app, &surface, dir, "general-timeout-after")?;
    assert_eq!(app.get_delay_timeout(), "2000 ms");
    scroll(1200.0);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "general-narrow")?;
    scroll(-1200.0);
    frame(&app, &surface, dir, "general-narrow-scrolled")?;
    scroll(1200.0);
    surface.set_size(PhysicalSize::new(1176, 816));
    click(680.0, 508.0);
    assert_eq!(app.get_page(), 25, "用户代理 opens its list");
    frame(&app, &surface, dir, "general-user-agents")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "general-user-agents-dark")?;
    app.set_dark(false);
    click(600.0, 165.0);
    pointer(600.0, 277.0, slint::platform::PointerEventButton::Right);
    frame(&app, &surface, dir, "general-user-agents-menu")?;
    click(UA_MENU_X, UA_MENU_Y);
    frame(&app, &surface, dir, "general-user-agents-edit")?;
    // 确定 on another listed agent's text is refused by the validator.
    app.set_ua_edit_value("clash-verge/v2.4.2".into());
    click(UA_OK_X, UA_OK_Y);
    assert_eq!(app.get_ua_error(), "用户代理当前已存在");
    frame(&app, &surface, dir, "general-user-agents-exists")?;
    app.set_ua_edit_value("mihomo/1.19.1".into());
    click(UA_OK_X, UA_OK_Y);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "general-user-agents-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // AuthenticationItem: account and password rows, ListItem.input.
    app.set_page(9);
    app.set_auth_enabled(true);
    app.set_auth_username("Zq8mKp2a".into());
    app.set_auth_password("h7Gx2LmQ9vRt4BnW".into());
    scroll(-300.0);
    frame(&app, &surface, dir, "general-inbound-auth")?;
    // PortItem: the form, a field at fault, then a save.
    click(680.0, PORT_ROW_Y);
    frame(&app, &surface, dir, "general-port-form")?;
    assert_eq!(app.invoke_port_check("17890".into(), "19090".into(), "0".into(), "0".into(), "0".into()), "请输入不同的端口");
    assert_eq!(app.invoke_port_check_index("17890".into(), "80".into(), "0".into(), "0".into(), "0".into()), 1);
    app.set_port_edit(ModelRc::new(VecModel::from(["17890", "80", "0", "0", "0"].map(slint::SharedString::from).to_vec())));
    app.set_port_issue("端口 必须在 1024 到 49151 之间".into());
    app.set_port_issue_index(1);
    frame(&app, &surface, dir, "general-port-form-issue")?;
    app.set_port_edit(ModelRc::new(VecModel::from(["17891", "17892", "0", "0", "0"].map(slint::SharedString::from).to_vec())));
    app.set_port_issue("".into());
    app.set_port_issue_index(-1);
    click(PORT_SAVE_X, PORT_SAVE_Y);
    surface.set_size(PhysicalSize::new(380, 740));
    click(180.0, PORT_ROW_Y);
    frame(&app, &surface, dir, "general-port-form-narrow")?;
    // 取消 at this width.
    click(210.0, 365.0);
    surface.set_size(PhysicalSize::new(1176, 816));
    click(680.0, AUTH_ACCOUNT_Y);
    assert!(!app.get_sensitive_input());
    frame(&app, &surface, dir, "general-auth-input")?;
    app.set_general_input_value(" : ".into());
    click(AUTH_OK_X, AUTH_OK_Y);
    assert_eq!(app.get_general_input_error(), "账号不能为空");
    frame(&app, &surface, dir, "general-auth-input-empty")?;
    app.set_general_input_value("alice".into());
    click(AUTH_OK_X, AUTH_OK_Y + AUTH_ERROR_SHIFT);
    // general.dart externalController and its secret item.
    app.set_external_controller(true);
    app.set_controller_secret("Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4z".into());
    app.set_controller_cors_supported(true);
    frame(&app, &surface, dir, "general-inbound-controller")?;
    let before = calls.borrow().len();
    click(350.0, 638.0);
    assert_eq!(calls.borrow().len(), before + 1);
    assert_eq!(calls.borrow().last().unwrap(), "controller cors true");
    app.set_controller_cors(true);
    frame(&app, &surface, dir, "general-cors-enabled")?;
    click(1090.0, 638.0);
    assert_eq!(calls.borrow().last().unwrap(), "controller cors false");
    app.set_controller_cors(false);
    click(680.0, AUTH_ACCOUNT_Y - 56.0);
    assert_eq!(app.get_general_input_key(), "controller-secret");
    assert!(app.get_sensitive_input());
    app.set_general_input_value("sample-value".into());
    frame(&app, &surface, dir, "general-controller-secret")?;
    app.set_general_input_value("x".repeat(513).into());
    click(AUTH_OK_X, AUTH_OK_Y);
    assert_eq!(app.get_general_input_error(), "外部控制器密钥最多 512 个字符");
    app.set_general_input_value(" chosen ".into());
    click(AUTH_OK_X, AUTH_OK_Y + AUTH_ERROR_SHIFT);
    assert_eq!(calls.borrow().last().unwrap(), "controller secret  chosen ");
    for key in ["auth-password", "tailscale-auth-key"] {
        app.set_general_input_key(key.into());
        app.set_general_input_title("认证密钥".into());
        app.set_general_input_value("sample-value".into());
        assert!(app.get_sensitive_input());
        app.invoke_open_general_input();
        frame(&app, &surface, dir, &format!("general-masked-{key}"))?;
        assert!(app.invoke_escape_dialog());
    }
    app.set_external_controller(false);
    scroll(300.0);
    // HostsItem: the list, an entry, the quick edit and selection.
    app.set_page(9);
    scroll(-1200.0);
    // Above the editor section (external_editor), which ends the page.
    scroll(94.0);
    frame(&app, &surface, dir, "general-core-hosts")?;
    click(680.0, HOSTS_ROW_Y);
    assert_eq!(app.get_page(), 26, "Hosts opens its list");
    frame(&app, &surface, dir, "general-hosts")?;
    // SortModeScope: in sort mode the whole row drags and no tap opens it.
    app.set_hosts_sorting(true);
    frame(&app, &surface, dir, "general-hosts-sorting")?;
    let keys = || app.get_hosts_rows().iter().map(|r| r.key.to_string()).collect::<Vec<_>>();
    let before = keys();
    let top = 151.0;
    let drag = |kind: &str, y: f32| {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(500.0, y);
        app.window().dispatch_event(match kind {
            "down" => WindowEvent::PointerPressed { position, button: PointerEventButton::Left },
            "up" => WindowEvent::PointerReleased { position, button: PointerEventButton::Left },
            _ => WindowEvent::PointerMoved { position },
        });
    };
    drag("move", top);
    drag("down", top);
    drag("move", top + 60.0);
    frame(&app, &surface, dir, "general-hosts-dragging")?;
    drag("up", top + 60.0);
    frame(&app, &surface, dir, "general-hosts-dragged")?;
    let dragged = keys();
    assert_eq!((&dragged[0], &dragged[1]), (&before[1], &before[0]));
    assert!(!app.invoke_escape_dialog(), "dragging opened no editor");
    app.invoke_hosts("move".into(), "1".into(), "0".into());
    app.set_hosts_sorting(false);
    app.set_dark(true);
    frame(&app, &surface, dir, "general-hosts-dark")?;
    app.set_dark(false);
    click(600.0, HOSTS_FIRST_Y);
    frame(&app, &surface, dir, "general-hosts-edit")?;
    app.set_hosts_edit_key("cdn.example.com".into());
    app.set_hosts_error(app.invoke_hosts("save".into(), "0".into(), "cdn.example.com
1.1.1.1".into()));
    assert_eq!(app.get_hosts_error(), "键当前已存在");
    frame(&app, &surface, dir, "general-hosts-exists")?;
    app.set_hosts_error(app.invoke_hosts("save".into(), "0".into(), "api.example.com
1.1.1.2".into()));
    assert_eq!(app.get_hosts_error(), "");
    // 取消 closes the form.
    click(657.0, 363.0);
    app.set_hosts_quick_text(app.invoke_hosts("text".into(), "".into(), "".into()));
    app.set_hosts_quick_error(app.invoke_hosts("quick".into(), "a.com 1.1.1.1
broken".into(), "".into()));
    assert_eq!(app.get_hosts_quick_error(), "第 2 行：值不能为空");
    // showQuickEdit: Escape asks about a changed text, and keeps it on a second.
    app.invoke_open_hosts_quick();
    frame(&app, &surface, dir, "general-hosts-quick")?;
    app.set_hosts_quick_text("a.com 1.1.1.1".into());
    assert!(app.invoke_escape_dialog());
    frame(&app, &surface, dir, "general-hosts-quick-asked")?;
    assert!(app.invoke_escape_dialog(), "back to editing");
    assert!(app.invoke_escape_dialog(), "asked again");
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "general-hosts-quick-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    assert!(app.invoke_escape_dialog());
    app.invoke_open_hosts_quick();
    assert!(app.invoke_escape_dialog(), "an unchanged text closes");
    assert!(!app.invoke_escape_dialog());
    app.invoke_open_close_all_confirm();
    frame(&app, &surface, dir, "general-close-all")?;
    assert!(app.invoke_escape_dialog() && !app.invoke_escape_dialog());
    pointer(600.0, HOSTS_FIRST_Y, slint::platform::PointerEventButton::Right);
    frame(&app, &surface, dir, "general-hosts-selected")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "general-hosts-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.invoke_hosts("clear".into(), "".into(), "".into());
    app.set_page(5);
    frame(&app, &surface, dir, "logs-menu-closed")?;
    // on_demand.dart: the consent row, the excluded SSIDs and the dialogs.
    app.set_page(9);
    frame(&app, &surface, dir, "general-on-demand-row")?;
    click(680.0, ON_DEMAND_ROW_Y);
    assert_eq!(app.get_page(), 27, "按需运行 opens its page");
    let status = crate::on_demand::Status { permission: crate::on_demand::Permission::Denied, ..Default::default() };
    crate::on_demand_ui::set(&app, &[], &status);
    frame(&app, &surface, dir, "on-demand-empty")?;
    let ssids = ["Office-5G".to_string(), "家里的 Wi-Fi".to_string(), "Cafe".to_string()];
    let status = crate::on_demand::Status { permission: crate::on_demand::Permission::Granted, ..Default::default() };
    crate::on_demand_ui::set(&app, &ssids, &status);
    frame(&app, &surface, dir, "on-demand")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "on-demand-dark")?;
    app.set_dark(false);
    click(600.0, ON_DEMAND_FIRST_Y);
    frame(&app, &surface, dir, "on-demand-edit")?;
    assert_eq!(app.invoke_on_demand("save".into(), "Office-5G".into(), "Cafe".into()), "SSID当前已存在");
    assert_eq!(app.invoke_on_demand("save".into(), "".into(), "".into()), "SSID不能为空");
    app.set_on_demand_error("SSID当前已存在".into());
    frame(&app, &surface, dir, "on-demand-edit-exists")?;
    app.set_on_demand_error("".into());
    app.set_on_demand_edit_value("Office-2.4G".into());
    click(ON_DEMAND_OK_X, ON_DEMAND_OK_Y);
    pointer(600.0, ON_DEMAND_FIRST_Y + 58.0, slint::platform::PointerEventButton::Right);
    frame(&app, &surface, dir, "on-demand-selected")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "on-demand-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.invoke_on_demand("delete".into(), "".into(), "".into());
    // A request that ended without consent offers the settings.
    let status = crate::on_demand::Status { permission: crate::on_demand::Permission::PermanentlyDenied, prompt: 1, ..Default::default() };
    crate::on_demand_ui::set(&app, &ssids, &status);
    frame(&app, &surface, dir, "on-demand-settings-prompt")?;
    click(20.0, 20.0);
    // current_outbound.dart: 挂起中… on the dashboard while suspended.
    app.set_connected(true);
    let status = crate::on_demand::Status { suspended: true, ..Default::default() };
    crate::on_demand_ui::set(&app, &ssids, &status);
    app.set_page(0);
    frame(&app, &surface, dir, "dashboard-suspended")?;
    app.set_connected(false);
    app.set_page(5);
    click(1098.0, 44.0);
    frame(&app, &surface, dir, "logs-menu")?;
    click(LOG_LEVEL_X, LOG_LEVEL_Y);
    frame(&app, &surface, dir, "logs-level-menu")?;
    click(LOG_LEVEL_X, LOG_ERROR_Y);
    assert_eq!(app.get_log_level(), "error");
    let calls = calls.borrow();
    for expected in ["requests select ", "requests check-certificate false", "save-general true info strict",
        "proxy-behavior true 2000 ms", "save-general true error strict"] {
        assert!(calls.iter().any(|c| c.starts_with(expected)), "missing {expected}: {calls:?}");
    }
    assert!(calls.iter().any(|c| c == "requests edit ClashforWindows/0.19.23\nmihomo/1.19.1"), "{calls:?}");
    assert!(calls.iter().any(|c| c.starts_with("core-hosts ") && c.contains("1.1.1.2")), "{calls:?}");
    assert!(calls.iter().any(|c| c == "network auth-username alice"), "{calls:?}");
    assert!(calls.iter().any(|c| c == "ports 17891 17892 0 0 0 "), "{calls:?}");
    assert!(calls.iter().any(|c| c == "on-demand edit Office-5G\nOffice-2.4G"), "{calls:?}");
    assert!(calls.iter().any(|c| c == "on-demand delete 家里的 Wi-Fi"), "{calls:?}");
    std::fs::write(dir.join("general.txt"), calls.join("
"))?;
    Ok(())
}
/// The list keeps its place while the wheel turns and snapshots keep coming:
/// `scroll-quiet` (no snapshots) and `scroll-live` must stand at the same rows.
pub fn render_connections_scroll(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    app.set_page(3);
    app.set_connected(true);
    let start = chrono::Utc::now() - chrono::Duration::minutes(40);
    let trackers = |tick: u64| {
        std::sync::Arc::new(
            (0..271u64)
                .map(|i| {
                    let at = start + chrono::Duration::seconds(i as i64 * 7);
                    let mut data = serde_json::json!({
                        "id": format!("t{i}"), "start": at.to_rfc3339(), "upload": 0, "download": 1000 + if i % 5 == 0 { tick } else { 0 },
                        "metadata": {"host": format!("host-{i}.example.com"), "process": "svchost.exe"}, "chains": ["DIRECT"],
                    });
                    if i % 5 != 0 {
                        data["closedAt"] = serde_json::json!((at + chrono::Duration::seconds(3)).to_rfc3339());
                    }
                    crate::connection_log::Tracker::from_json(&data).unwrap()
                })
                .collect::<Vec<_>>(),
        )
    };
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(String, String, String)>::new()));
    let queue = events.clone();
    app.on_conn_event(move |kind, a, b| queue.borrow_mut().push((kind.into(), a.into(), b.into())));
    let mut controller = crate::connections_ui::Controller::new();
    let wheel = |delta_y: f32| {
        let position = slint::LogicalPosition::new(500.0, 500.0);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
    };
    for live in [false, true] {
        controller.accept(&app, Some(trackers(0)), None);
        let mut tick = 0;
        let handled = std::cell::Cell::new(0);
        let mut turn = |controller: &mut crate::connections_ui::Controller, frames: usize| {
            for _ in 0..frames {
                slint::platform::update_timers_and_animations();
                surface.request_redraw();
                let size = app.window().size();
                let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
                surface.draw_if_needed(|renderer| {
                    renderer.render(pixels.make_mut_slice(), size.width as usize);
                });
                let batch: Vec<_> = events.borrow_mut().drain(..).collect();
                handled.set(handled.get() + batch.len());
                for (kind, a, b) in batch {
                    controller.event(&app, &kind, &a, &b, &|_| {});
                }
                tick += 1;
                if live && tick % 4 == 0 {
                    controller.accept(&app, Some(trackers(tick)), None);
                }
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        };
        for _ in 0..10 {
            wheel(-60.0);
            turn(&mut controller, 12);
        }
        turn(&mut controller, 30);
        println!("live={live}: {} events", handled.get());
        frame(&app, &surface, dir, if live { "scroll-live" } else { "scroll-quiet" })?;
        for _ in 0..12 {
            wheel(60.0);
            turn(&mut controller, 12);
        }
        turn(&mut controller, 30);
        frame(&app, &surface, dir, if live { "scroll-live-back" } else { "scroll-quiet-back" })?;
    }
    Ok(())
}

const TIMEOUT_ROW_Y: f32 = 104.0;
const GENERAL_TIMEOUT_X: f32 = 1000.0;
const GENERAL_TIMEOUT_Y: f32 = 152.0;
const UA_MENU_X: f32 = 1000.0;
const UA_MENU_Y: f32 = 300.0;
const UA_OK_X: f32 = 755.0;
const UA_OK_Y: f32 = 475.0;
const LOG_LEVEL_X: f32 = 1000.0;
const LOG_LEVEL_Y: f32 = 160.0;
const LOG_ERROR_Y: f32 = 261.0;
const HOSTS_ROW_Y: f32 = 500.0;
const HOSTS_FIRST_Y: f32 = 170.0;
const AUTH_ACCOUNT_Y: f32 = 623.0;
const PORT_ROW_Y: f32 = 399.0;
const ON_DEMAND_ROW_Y: f32 = 318.0;
const ON_DEMAND_FIRST_Y: f32 = 300.0;
const ON_DEMAND_OK_X: f32 = 750.0;
const ON_DEMAND_OK_Y: f32 = 240.0;
const PORT_SAVE_X: f32 = 760.0;
const PORT_SAVE_Y: f32 = 210.0;
const AUTH_OK_X: f32 = 750.0;
const AUTH_OK_Y: f32 = 245.0;
const AUTH_ERROR_SHIFT: f32 = 30.0;
const SWATCH_X: f32 = 268.0;
const SWATCH_Y: f32 = 800.67;
const STYLE_X: f32 = 680.0;
const STYLE_Y: f32 = 874.67;
const GRID_X: f32 = 780.0;
const GRID_Y: f32 = 380.0;
const SEGMENT_X: f32 = 798.0;
const SEGMENT_Y: f32 = 216.0;
const SEGMENT_STEP: f32 = 144.0;
const PAD_X: f32 = 960.0;
const PAD_Y: f32 = 380.0;
const SLIDER_X: f32 = 850.0;
const SLIDER_Y: f32 = 310.0;

pub fn render_connections(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::connection_log::Tracker;
    use serde_json::json;
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_connected(true);
    app.show()?;
    app.set_page(3);
    let now = chrono::Utc::now();
    let at = |seconds: i64| (now - chrono::Duration::seconds(seconds)).to_rfc3339();
    let tracker = |id: &str, host: &str, process: &str, chains: &[&str], start: i64, closed: Option<i64>, failure: Option<&str>, up: u64, down: u64| {
        let mut data = json!({
            "id": id, "start": at(start), "upload": up, "download": down,
            "metadata": {"host": host, "process": process, "processPath": format!(r"C:\Program Files\{process}"), "network": "tcp",
                         "destinationIP": "203.0.113.7", "destinationPort": "443", "sourceIP": "192.168.1.20", "sourcePort": "52011"},
            "chains": chains, "rule": "DOMAIN-SUFFIX", "rulePayload": "example.com",
        });
        if let Some(c) = closed { data["closedAt"] = json!(at(c)); }
        if let Some(kind) = failure { data["failure"] = json!({"kind": kind, "message": "dial tcp 203.0.113.7:443: i/o timeout"}); }
        let mut t = Tracker::from_json(&data).unwrap();
        if closed.is_none() { t.download_speed = Some(down / 10); t.upload_speed = Some(up / 10); }
        t
    };
    let mut trackers = vec![
        tracker("a", "", "svchost.exe", &["DIRECT"], 400, Some(395), None, 1200, 3400),
        tracker("b", "telemetry.example.net", "app.exe", &["日本 02", "Proxy"], 200, Some(200), Some("timeout"), 0, 0),
        tracker("c", "telemetry.example.net", "app.exe", &["日本 02", "Proxy"], 190, Some(190), Some("timeout"), 0, 0),
        tracker("d", "api.github.com", "Code.exe", &["香港 01", "Proxy"], 150, Some(30), None, 48_000, 1_200_000),
        tracker("e", "www.example.com", "chrome.exe", &["香港 01", "Proxy"], 75, None, None, 52_000, 8_400_000),
        tracker("f", "a-very-long-host-name-for-the-narrow-window.cdn.example.org", "msedge.exe", &["DIRECT"], 20, None, None, 900, 12_000),
    ];
    // Concord times each step of the GitHub one.
    trackers[3].timing = Some(crate::connection_log::Timing {
        accepted: now - chrono::Duration::seconds(150) - chrono::Duration::milliseconds(40),
        dns_start: Some(300),
        dns_end: Some(12_800),
        routed: Some(13_200),
        dial_start: Some(14_000),
        connected: Some(52_000),
        tls: Some(96_000),
        dial_end: Some(1_101_000),
        decrypted: None,
    });
    let trackers_for_dns = trackers.clone();
    let mut controller = crate::connections_ui::Controller::new();
    // CaptureOverview beside the list while nothing is picked.
    crate::dashboard_cards::install(&app, |_, _| {});
    let dash = app.global::<crate::Dash>();
    dash.set_connected(true);
    dash.set_download("2.7".into());
    dash.set_download_unit("MB/s".into());
    dash.set_download_peak("6.0 MB/s".into());
    dash.set_download_total("3.0 GB".into());
    dash.set_upload("38.4".into());
    dash.set_upload_unit("KB/s".into());
    let wave = |scale: f32| (0..60).map(|i| scale * (1.2 + (i as f32 / 5.0).sin()).max(0.1)).collect::<Vec<f32>>();
    crate::dashboard_cards::set_samples(&dash, &wave(40_000.0), &wave(2_000_000.0));
    crate::capture_overview::accept(Some(std::sync::Arc::new(crate::capture_overview::Overview {
        connected: true,
        count: 1204,
        logged: trackers.len(),
        active: 3,
        failures: 2,
        enabled: false,
        http: None,
        rewritten: 0,
        dns: crate::capture_overview::Quality { count: 562, mean_ms: Some(18), fraction: Some(0.62) },
        recent: crate::capture_overview::Recent::of(trackers.iter().rev()),
    })));
    let sink = |_effect: crate::connections_ui::Effect| {};
    let mut context = crate::connection_log::Context::default();
    context.hops.insert("Proxy".into(), crate::connection_log::Hop { group: true, kind: "Selector".into(), delay: None });
    context.hops.insert("香港 01".into(), crate::connection_log::Hop { group: false, kind: "Trojan".into(), delay: Some(86) });
    context.hops.insert("日本 02".into(), crate::connection_log::Hop { group: false, kind: "Hysteria2".into(), delay: Some(142) });
    // TrackerAppWell: real icons for two apps, letters for the rest.
    let icon_dir = dir.join("app-icons");
    for (process, source) in [("chrome.exe", r"C:\Windows\explorer.exe"), ("Code.exe", r"C:\Windows\System32\cmd.exe")] {
        if let Ok(Some(file)) = crate::app_icon::icon_file(source, 80, &icon_dir) {
            context.icons.insert(format!(r"C:\Program Files\{process}"), file.to_string_lossy().into_owned());
        }
    }
    let context = std::sync::Arc::new(context);
    controller.accept(&app, Some(std::sync::Arc::new(trackers)), Some(context.clone()));
    crate::capture_overview::render(&app, &|h| controller.host_picked(h));
    frame(&app, &surface, dir, "connections-wide")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "connections-wide-dark")?;
    app.set_dark(false);
    // HostFilter.toggle from the hosts' table, and the sort by traffic.
    controller.event(&app, "overview-host", "telemetry.example.net", "", &sink);
    crate::capture_overview::rank_by_traffic(true);
    crate::capture_overview::render(&app, &|h| controller.host_picked(h));
    assert!(controller.host_picked("telemetry.example.net"));
    frame(&app, &surface, dir, "connections-overview-host")?;
    controller.event(&app, "overview-host", "telemetry.example.net", "", &sink);
    crate::capture_overview::rank_by_traffic(false);
    crate::capture_overview::render(&app, &|h| controller.host_picked(h));
    assert!(!controller.host_picked("telemetry.example.net"));
    surface.set_size(PhysicalSize::new(1176, 600));
    frame(&app, &surface, dir, "connections-overview-short")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    controller.event(&app, "select", "d", "", &sink);
    frame(&app, &surface, dir, "connections-wide-selected")?;
    let press = |x: f32, y: f32, button: slint::platform::PointerEventButton| {
        let position = slint::LogicalPosition::new(x, y);
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    use slint::platform::PointerEventButton::{Left, Right};
    const ORDER_X: f32 = 360.0;
    press(862.0, 192.0, Left);
    app.set_conn_host_change("解密此主机".into());
    frame(&app, &surface, dir, "connections-detail-info")?;
    // The whole of it, and in the two columns a wide pane has room for.
    surface.set_size(PhysicalSize::new(1176, 1300));
    frame(&app, &surface, dir, "connections-detail-info-tall")?;
    surface.set_size(PhysicalSize::new(1700, 816));
    frame(&app, &surface, dir, "connections-detail-info-wide")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // trackerDetailMenuItems behind the head's ⋯.
    press(1106.0, 134.0, Left);
    frame(&app, &surface, dir, "connections-detail-menu")?;
    press(700.0, 700.0, Left);
    // Each item acts, though its click takes the menu down.
    let chosen = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let note = chosen.clone();
    app.on_conn_event(move |kind, _, _| {
        if kind != "hover" {
            note.borrow_mut().push(kind.into());
        }
    });
    let note = chosen.clone();
    app.on_tool_action(move |kind, value, _, _, _| note.borrow_mut().push(format!("{kind}={value}")));
    for y in [180.0, 220.0, 260.0, 300.0] {
        press(1106.0, 134.0, Left);
        frame(&app, &surface, dir, "connections-menu-click")?;
        press(1020.0, y, Left);
        frame(&app, &surface, dir, "connections-menu-click")?;
    }
    assert_eq!(chosen.take(), ["copy", "copy-destination", "copy-summary", "mitm-host"]);
    press(450.0, 330.0, Right);
    frame(&app, &surface, dir, "connections-menu-click")?;
    press(500.0, 358.0, Left);
    frame(&app, &surface, dir, "connections-menu-click")?;
    assert_eq!(chosen.take(), ["close"]);
    app.set_mitm_enabled(true);
    app.set_mitm_capture_entries("2000".into());
    app.set_mitm_capture_options(ModelRc::new(VecModel::from(vec!["500".into(), "1000".into(), "2000".into()])));
    app.set_conn_active_count(2);
    for (capture, y) in [(false, 136.0), (true, 184.0)] {
        app.set_mitm_capture(capture);
        press(1138.0, 48.0, Left);
        frame(&app, &surface, dir, "connections-menu-click")?;
        press(1020.0, y, Left);
        frame(&app, &surface, dir, "connections-menu-click")?;
    }
    press(1138.0, 48.0, Left);
    frame(&app, &surface, dir, "connections-request-menu")?;
    press(1020.0, 228.0, Left);
    frame(&app, &surface, dir, "connections-request-menu-limit")?;
    press(1020.0, 146.0, Left);
    frame(&app, &surface, dir, "connections-menu-click")?;
    assert_eq!(chosen.take(), ["mitm-capture=true", "mitm-capture=false", "mitm-capture-entries=500"]);
    press(1138.0, 48.0, Left);
    frame(&app, &surface, dir, "connections-menu-click")?;
    press(1020.0, 273.0, Left);
    frame(&app, &surface, dir, "connections-close-all")?;
    assert!(app.invoke_escape_dialog(), "the menu did not ask before closing every connection");
    // A pick the program did not take leaves the saved limit showing, and one
    // made elsewhere shows after it.
    crate::configuration_ui::install_rule_search(&app);
    app.set_page(22);
    app.set_mitm_capture(true);
    frame(&app, &surface, dir, "connections-choice-saved")?;
    press(1050.0, 220.0, Left);
    frame(&app, &surface, dir, "connections-choice-open")?;
    for text in [slint::platform::Key::UpArrow, slint::platform::Key::Escape] {
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.into() });
        app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: text.into() });
    }
    frame(&app, &surface, dir, "connections-choice-refused")?;
    assert_eq!(chosen.take(), ["mitm-capture-entries=1000"]);
    app.set_mitm_capture_entries("500".into());
    frame(&app, &surface, dir, "connections-choice-elsewhere")?;
    app.set_page(3);
    app.set_mitm_enabled(false);
    app.set_mitm_capture(false);
    press(722.0, 192.0, Left);
    press(275.0, 154.0, Left);
    frame(&app, &surface, dir, "connections-status-menu")?;
    press(900.0, 600.0, Left);
    press(450.0, 330.0, Right);
    frame(&app, &surface, dir, "connections-row-menu")?;
    press(900.0, 600.0, Left);
    press(610.0, 154.0, Left);
    controller.event(&app, "draft", "host:contains", "example", &sink);
    frame(&app, &surface, dir, "connections-condition-form")?;
    press(770.0, 500.0, Left);
    controller.event(&app, "condition-add", "exit:contains", "香港", &sink);
    controller.event(&app, "condition-add", "host:not-contains", "github", &sink);
    frame(&app, &surface, dir, "connections-conditions")?;
    controller.event(&app, "conditions-clear", "", "", &sink);
    controller.event(&app, "status", "failed", "", &sink);
    frame(&app, &surface, dir, "connections-failed")?;
    controller.event(&app, "select", "c", "", &sink);
    frame(&app, &surface, dir, "connections-failed-timeline")?;
    press(862.0, 192.0, Left);
    frame(&app, &surface, dir, "connections-failed-info")?;
    press(722.0, 192.0, Left);
    controller.event(&app, "select", "d", "", &sink);
    controller.event(&app, "status", "active", "", &sink);
    controller.event(&app, "search", "host:nothing", "", &sink);
    frame(&app, &surface, dir, "connections-no-match")?;
    controller.event(&app, "search", "", "", &sink);
    controller.event(&app, "status", "all", "", &sink);
    // connectionOrderButton: All ranks by time or total, Active by speed too.
    controller.event(&app, "order", "total", "", &sink);
    frame(&app, &surface, dir, "connections-ranked-total")?;
    controller.event(&app, "status", "active", "", &sink);
    controller.event(&app, "order", "speed", "", &sink);
    frame(&app, &surface, dir, "connections-ranked-speed")?;
    press(ORDER_X, 154.0, Left);
    frame(&app, &surface, dir, "connections-order-menu")?;
    press(900.0, 700.0, Left);
    surface.set_size(PhysicalSize::new(380, 740));
    controller.event(&app, "select", "", "", &sink);
    frame(&app, &surface, dir, "connections-narrow-ranked")?;
    controller.event(&app, "status", "all", "", &sink);
    controller.event(&app, "order", "time", "", &sink);
    frame(&app, &surface, dir, "connections-narrow")?;
    controller.event(&app, "select", "e", "", &sink);
    frame(&app, &surface, dir, "connections-narrow-sheet")?;
    app.set_mitm_host_change_title("解密此主机".into());
    app.set_mitm_host_change_tip("要把 api.example.net 加入主机名列表吗？之后 FlClash 能读取发往它的内容，包括 Cookie 和密码。".into());
    app.invoke_open_mitm_host_change();
    frame(&app, &surface, dir, "connections-host-change-narrow")?;
    assert!(app.invoke_escape_dialog());
    std::thread::sleep(std::time::Duration::from_millis(5));
    frame(&app, &surface, dir, "connections-host-change-returned")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "connections-narrow-sheet-dark")?;
    app.set_dark(false);
    controller.event(&app, "select", "", "", &sink);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_page(16);
    // dns_queries.dart: the DNS segment with its own statuses, rows and detail.
    let query = |id: u64, domain: &str, kind: &str, initiator: &str, rcode: &str, error: &str, cached: bool, ago: i64| crate::dns_ui::DnsQuery {
        id,
        domain: domain.into(),
        kind: kind.into(),
        initiator: initiator.into(),
        upstream: "https://dns.example.invalid/dns-query".into(),
        answers: if (rcode.is_empty() || rcode == "NOERROR") && error.is_empty() { vec!["203.0.113.7".into(), "203.0.113.8".into()] } else { Vec::new() },
        error: error.into(),
        rcode: rcode.into(),
        cached,
        delay: 18,
        time: Some(now - chrono::Duration::seconds(ago)),
    };
    let queries = vec![
        query(1, "api.github.com", "A", "app", "NOERROR", "", false, 160),
        query(2, "telemetry.example.net", "AAAA", "rule", "NXDOMAIN", "", false, 120),
        query(3, "www.example.com", "HTTPS", "proxy", "NOERROR", "", true, 70),
        query(4, "slow.example.org", "A", "direct", "", "dial udp 192.0.2.53:53: i/o timeout", false, 10),
    ];
    let mut dns = crate::dns_ui::Controller::new();
    let dns_sink = |_effect: crate::dns_ui::Effect| {};
    let mut linked = trackers_for_dns;
    linked[3].dns_queries = vec![1];
    dns.accept(&app, Some(std::sync::Arc::new(queries)), Some(std::sync::Arc::new(linked)), Some(context.clone()));
    frame(&app, &surface, dir, "connections-dns-segment")?;
    dns.event(&app, "select", "1", "", &dns_sink);
    frame(&app, &surface, dir, "connections-dns-detail")?;
    press(1086.0, 134.0, Left);
    frame(&app, &surface, dir, "connections-dns-detail-menu")?;
    press(700.0, 700.0, Left);
    dns.event(&app, "status", "failed", "", &dns_sink);
    dns.event(&app, "select", "4", "", &dns_sink);
    frame(&app, &surface, dir, "connections-dns-failed")?;
    dns.event(&app, "status", "all", "", &dns_sink);
    press(450.0, 330.0, Right);
    frame(&app, &surface, dir, "connections-dns-row-menu")?;
    press(900.0, 700.0, Left);
    surface.set_size(PhysicalSize::new(380, 740));
    dns.event(&app, "select", "3", "", &dns_sink);
    frame(&app, &surface, dir, "connections-dns-narrow-sheet")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // http_requests.dart: the HTTP segment while decryption and capture are on.
    app.set_mitm_enabled(true);
    app.set_mitm_capture(true);
    app.set_page(24);
    let exchange = |id: i64, method: &str, url: &str, status: i64, pending: bool, ago: i64, kinds: &[&str]| crate::mitm::MitmExchangeSummary {
        id,
        start: (now - chrono::Duration::seconds(ago)).to_rfc3339(),
        pending,
        duration: 40 + id * 37,
        method: method.into(),
        url: url.into(),
        status,
        response_size: 1200 * id,
        host: crate::http_ui::host_of(url),
        path: crate::http_ui::path_of(url),
        kind: if url.ends_with(".js") { "script" } else { "json" }.into(),
        rewritten: !kinds.is_empty(),
        action_kinds: kinds.iter().map(|k| k.to_string()).collect(),
        ..Default::default()
    };
    let mut http = crate::http_ui::Controller::new();
    http.accept(
        &app,
        Some(std::sync::Arc::new(vec![
            exchange(1, "GET", "https://api.example.invalid/v1/items?page=2", 200, false, 150, &[]),
            exchange(2, "POST", "https://api.example.invalid/v1/login", 401, false, 90, &["header-rewrite", "script"]),
            exchange(3, "GET", "https://ads.example.invalid/banner", 0, false, 60, &["url-rewrite"]),
            exchange(4, "GET", "https://cdn.example.invalid/app.js", 0, true, 5, &[]),
        ])),
    );
    frame(&app, &surface, dir, "connections-http")?;
    app.set_mitm_capture_options(ModelRc::new(VecModel::from(
        ["500", "1000", "2000", "5000", "10000", "20000"].iter().map(|s| slint::SharedString::from(*s)).collect::<Vec<_>>(),
    )));
    app.set_mitm_capture_entries("2000".into());
    press(1138.0, 48.0, Left);
    frame(&app, &surface, dir, "connections-http-menu")?;
    press(1020.0, 228.0, Left);
    frame(&app, &surface, dir, "connections-http-menu-limit")?;
    press(600.0, 600.0, Left);
    press(1138.0, 154.0, Left);
    http.event(&app, "draft", "kind:contains", "");
    frame(&app, &surface, dir, "connections-http-condition-form")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "connections-http-condition-form-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    http.event(&app, "status", "rewritten", "");
    frame(&app, &surface, dir, "connections-http-rewritten")?;
    {
        let mut empty = crate::http_ui::Controller::new();
        empty.no_host = true;
        empty.accept(&app, Some(Default::default()));
        frame(&app, &surface, dir, "connections-http-no-host")?;
        surface.set_size(PhysicalSize::new(380, 740));
        frame(&app, &surface, dir, "connections-http-no-host-narrow")?;
        surface.set_size(PhysicalSize::new(1176, 816));
    }
    http.event(&app, "status", "all", "");
    // RequestsDetailPane over the HTTP segment: beside the list, then in the
    // sheet as the page narrows, and back.
    {
        let weak = app.as_weak();
        app.on_http_event(move |kind, a, _| {
            if kind == "select" {
                weak.unwrap().invoke_mitm_detail_open(a, "https://api.example.invalid/v1/login".into());
            }
        });
        app.set_mitm_detail_id("2".into());
        app.set_mitm_detail_exists(true);
        app.set_mitm_detail(sample_exchange(serde_json::json!({}), b"{\"fixture\":true}", b"{\"result\":\"ok\"}"));
        app.invoke_http_event("select".into(), "2".into(), "".into());
        assert!(app.get_http_pane_shown() && !app.get_mitm_detail_opened(), "a wide page shows the request beside the list");
        frame(&app, &surface, dir, "connections-http-pane")?;
        press(1086.0, 134.0, Left);
        frame(&app, &surface, dir, "connections-http-pane-menu")?;
        press(700.0, 760.0, Left);
        app.set_mitm_detail_tab(1);
        frame(&app, &surface, dir, "connections-http-pane-request")?;
        app.set_dark(true);
        frame(&app, &surface, dir, "connections-http-pane-dark")?;
        app.set_dark(false);
        surface.set_size(PhysicalSize::new(1000, 740));
        frame(&app, &surface, dir, "connections-http-pane-to-sheet")?;
        assert!(app.get_mitm_detail_opened() && app.get_mitm_sheet_id() == "2" && app.get_mitm_detail_tab() == 1);
        surface.set_size(PhysicalSize::new(1176, 816));
        frame(&app, &surface, dir, "connections-http-pane-back")?;
        assert!(app.get_http_pane_shown() && !app.get_mitm_detail_opened() && app.get_mitm_detail_tab() == 1);
        // The text page and back, then another segment and back.
        app.invoke_mitm_body_enter();
        app.set_page(21);
        frame(&app, &surface, dir, "connections-http-pane-body")?;
        app.set_page(24);
        frame(&app, &surface, dir, "connections-http-pane-body-back")?;
        assert!(app.get_http_pane_shown() && !app.get_mitm_detail_opened() && app.get_mitm_detail_tab() == 1);
        app.set_page(3);
        frame(&app, &surface, dir, "connections-http-pane-left")?;
        assert!(app.get_mitm_sheet_id() == "" && app.get_http_pick() == "2");
        app.set_page(24);
        frame(&app, &surface, dir, "connections-http-pane-returned")?;
        assert!(app.get_http_pane_shown());
        app.invoke_http_event("select".into(), "2".into(), "".into());
        assert!(!app.get_http_pane_shown() && app.get_http_pick() == "", "a second click drops the selection");
        crate::capture_overview::accept(Some(std::sync::Arc::new(crate::capture_overview::Overview {
            connected: true,
            count: 4,
            logged: 4,
            enabled: true,
            http: Some(Default::default()),
            ..Default::default()
        })));
        crate::capture_overview::render(&app, &|_| false);
        frame(&app, &surface, dir, "connections-http-overview")?;
    }
    surface.set_size(PhysicalSize::new(380, 740));
    frame(&app, &surface, dir, "connections-http-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_page(3);
    frame(&app, &surface, dir, "connections-three-segments")?;
    // TrackerInfoDetailView over a decrypted connection: the MITM proxy's
    // connection to mihomo, marked by the worker (proxy::Link).
    {
        let mut decrypted = tracker("g", "api.example.invalid", "flclash-rs.exe", &["香港 01", "Proxy"], 40, None, None, 4_000, 96_000);
        decrypted.metadata["mitm"] = true.into();
        decrypted.metadata["sourceIP"] = "127.0.0.1".into();
        let mut with_mitm: Vec<Tracker> = vec![
            tracker("d", "api.github.com", "Code.exe", &["香港 01", "Proxy"], 150, Some(30), None, 48_000, 1_200_000),
            decrypted,
        ];
        let mut context = crate::connection_log::Context::default();
        context.hops.insert("Proxy".into(), crate::connection_log::Hop { group: true, kind: "Selector".into(), delay: None });
        context.hops.insert("香港 01".into(), crate::connection_log::Hop { group: false, kind: "Trojan".into(), delay: Some(86) });
        let summary = |id: i64, url: &str, status: i64, pending: bool, error: &str, ago: i64| crate::mitm::MitmExchangeSummary {
            id,
            start: (now - chrono::Duration::seconds(ago)).to_rfc3339(),
            pending,
            duration: 120 * id,
            method: "GET".into(),
            url: url.into(),
            status,
            response_size: 3_000 * id,
            error: error.into(),
            ..Default::default()
        };
        let list = |exchanges: Vec<crate::mitm::MitmExchangeSummary>, since: Option<i64>, capturing: bool| crate::mitm::MitmExchangeList {
            capturing,
            since: since.map(|s| (now - chrono::Duration::seconds(s)).to_rfc3339()),
            exchanges,
            closed: false,
        };
        context.mitm.insert("g".into(), list(vec![
            summary(7, "https://api.example.invalid/v2/profile?fields=name", 200, false, "", 38),
            summary(8, "https://api.example.invalid/v2/upload", 0, false, "MITM 转发失败：上游 TLS 握手失败", 30),
            summary(9, "https://api.example.invalid/v2/stream", 0, true, "", 4),
        ], None, true));
        let opened = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let log = opened.clone();
        app.on_tool_action(move |kind, a, b, _, _| log.borrow_mut().push(format!("{kind}:{a}:{b}")));
        controller.accept(&app, Some(std::sync::Arc::new(with_mitm.clone())), Some(std::sync::Arc::new(context.clone())));
        controller.event(&app, "select", "g", "", &sink);
        assert!(app.get_conn_http(), "a decrypted connection gets the requests tab while capture is on");
        assert_eq!(app.get_conn_http_label().as_str(), "HTTP 请求 3");
        frame(&app, &surface, dir, "connections-mitm-timeline")?;
        // The timeline's HTTP step opens the requests tab.
        press(700.0, MITM_HTTP_STEP_Y, Left);
        frame(&app, &surface, dir, "connections-mitm-requests")?;
        press(700.0, MITM_FIRST_REQUEST_Y, Left);
        assert_eq!(opened.borrow().last().map(String::as_str), Some("mitm-exchange:7:https://api.example.invalid/v2/profile?fields=name"));
        frame(&app, &surface, dir, "connections-mitm-request-sheet")?;
        app.invoke_mitm_detail_close();
        app.set_dark(true);
        frame(&app, &surface, dir, "connections-mitm-requests-dark")?;
        app.set_dark(false);
        // Capture opened after the connection did: the footer says so.
        context.mitm.insert("g".into(), list(vec![summary(9, "https://api.example.invalid/v2/stream", 204, false, "", 4)], Some(10), true));
        controller.accept(&app, None, Some(std::sync::Arc::new(context.clone())));
        frame(&app, &surface, dir, "connections-mitm-requests-missing")?;
        context.mitm.insert("g".into(), list(Vec::new(), None, true));
        controller.accept(&app, None, Some(std::sync::Arc::new(context.clone())));
        assert_eq!(app.get_conn_http_label().as_str(), "HTTP 请求");
        frame(&app, &surface, dir, "connections-mitm-requests-empty")?;
        // Capture off: no tab, so the detail falls back to the timeline.
        context.mitm.insert("g".into(), list(Vec::new(), None, false));
        controller.accept(&app, None, Some(std::sync::Arc::new(context.clone())));
        assert!(!app.get_conn_http());
        frame(&app, &surface, dir, "connections-mitm-capture-off")?;
        context.mitm.insert("g".into(), list(vec![summary(7, "https://api.example.invalid/v2/profile?fields=name", 200, false, "", 38)], None, true));
        surface.set_size(PhysicalSize::new(380, 740));
        controller.accept(&app, Some(std::sync::Arc::new(std::mem::take(&mut with_mitm))), Some(std::sync::Arc::new(context)));
        frame(&app, &surface, dir, "connections-mitm-narrow-sheet")?;
        controller.event(&app, "select", "", "", &sink);
        surface.set_size(PhysicalSize::new(1176, 816));
    }
    // RecordFeedView's FloatingScrollbar: dragging shows the record's time.
    let many: Vec<Tracker> = (0..150)
        .map(|i| tracker(&format!("m{i}"), &format!("host{i}.example.invalid"), "app.exe", &["DIRECT"], 3600 - i * 20, Some(3590 - i * 20), None, 100, 200))
        .collect();
    controller.accept(&app, Some(std::sync::Arc::new(many)), None);
    controller.event(&app, "select", "", "", &sink);
    frame(&app, &surface, dir, "connections-scrollbar-top")?;
    {
        use slint::platform::WindowEvent;
        let at = |x: f32, y: f32| slint::LogicalPosition::new(x, y);
        let seen = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let log = seen.clone();
        app.on_conn_event(move |kind, _, _| log.borrow_mut().push(kind.to_string()));
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(623.0, 205.0) });
        app.window().dispatch_event(WindowEvent::PointerPressed { position: at(623.0, 205.0), button: Left });
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(623.0, 330.0) });
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(623.0, 455.0) });
        frame(&app, &surface, dir, "connections-scrollbar-drag")?;
        assert_eq!(seen.borrow().last().map(String::as_str), Some("unfollow"), "dragging the thumb leaves the newest rows");
        app.set_dark(true);
        frame(&app, &surface, dir, "connections-scrollbar-drag-dark")?;
        app.set_dark(false);
        app.window().dispatch_event(WindowEvent::PointerReleased { position: at(623.0, 455.0), button: Left });
        app.window().dispatch_event(WindowEvent::PointerMoved { position: at(900.0, 600.0) });
        std::thread::sleep(std::time::Duration::from_millis(1400));
        frame(&app, &surface, dir, "connections-scrollbar-idle")?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        frame(&app, &surface, dir, "connections-scrollbar-faded")?;
    }
    // The page's style switch (user-authorised): v0.9.4's running / recent
    // table under the segment bar, then back to the list.
    let effects = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = effects.clone();
    let requests = crate::request_ui::install(&app, Default::default(), move |effect| {
        sink.borrow_mut().push(match effect {
            crate::request_ui::Effect::Navigate(page) => format!("navigate {page}"),
            crate::request_ui::Effect::Save(prefs) => format!("save {}", prefs.style),
            _ => String::new(),
        })
    });
    let fixture = |count: usize| {
        (0..count).map(|i| crate::requests::Record { data: json!({"id": format!("example-{i}"), "start": "2026-11-01T12:34:56Z", "upload": 1024 * i, "download": 4096 * i,
            "rule": if i % 3 == 0 { "GeoIP" } else { "DomainSuffix" }, "rulePayload": "example.invalid",
            "chains": [if i % 3 == 0 { "DIRECT" } else { "🇯🇵 日本 01 | 1x JP" }, "🧲 海外 AI", "🙂 示例策略组"],
            "metadata": {"network": if i % 2 == 0 { "tcp" } else { "udp" }, "host": format!("sample{i}.example.invalid"), "destinationIP": "192.0.2.1", "destinationPort": 443,
                "process": if i % 2 == 0 { "example.exe" } else { "sample.exe" }, "processPath": "C:\\Example\\example.exe", "sourceIP": "127.0.0.1", "sourcePort": 12345}}),
            up: i as u64 * 37, down: i as u64 * 400 }).collect::<Vec<_>>()
    };
    app.set_event_source(true);
    // The page menu's 样式 section.
    press(1138.0, 48.0, Left);
    frame(&app, &surface, dir, "requests-style-menu")?;
    app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(REQUEST_TABLE_X, REQUEST_TABLE_Y) });
    press(REQUEST_TABLE_X, REQUEST_TABLE_Y, Left);
    frame(&app, &surface, dir, "requests-style-picked")?;
    assert!(app.get_request_table_style(), "表格 switches the style");
    assert_eq!(effects.borrow().last().map(String::as_str), Some("save 表格"));
    requests.borrow_mut().accept(&app, 3, fixture(40));
    frame(&app, &surface, dir, "requests-table-style")?;
    assert_eq!(app.get_request_display().row_count(), 40);
    // The rule and exit cells are stops after their row, and answer Enter.
    let mut heights = Vec::new();
    for _ in 0..40 {
        assert!(crate::key_focus::step(app.window(), true));
        heights.push(crate::key_focus::place(app.window()).map_or(0.0, |spot| spot.3));
        if heights.ends_with(&[36.0, 28.0]) { break; }
    }
    assert!(heights.ends_with(&[36.0, 28.0]), "{heights:?}");
    frame(&app, &surface, dir, "requests-table-cell-focus")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "requests-table-style-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    requests.borrow_mut().accept(&app, 3, fixture(40));
    frame(&app, &surface, dir, "requests-table-style-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // The feed menu, then the recent feed.
    press(FEED_X, FEED_Y, Left);
    frame(&app, &surface, dir, "requests-table-feed-menu")?;
    app.invoke_request_event("feed".into(), "recent".into(), "".into(), 0.0);
    assert_eq!(app.get_page(), 15);
    requests.borrow_mut().accept(&app, 15, fixture(12));
    frame(&app, &surface, dir, "requests-table-recent")?;
    // Back to the list: the recent feed folds into page 3.
    app.invoke_request_event("style".into(), "列表".into(), "".into(), 0.0);
    assert!(!app.get_request_table_style());
    assert_eq!(app.get_page(), 3);
    frame(&app, &surface, dir, "requests-list-style-again")?;
    app.set_mitm_capture(false);
    app.hide()?;
    Ok(())
}

/// The decrypted connection's HTTP step on its timeline, and its first request
/// on the requests tab, in the wide connections layout.
const MITM_HTTP_STEP_Y: f32 = 519.0;
const MITM_FIRST_REQUEST_Y: f32 = 255.0;
const REQUEST_TABLE_X: f32 = 1000.0;
const REQUEST_TABLE_Y: f32 = 390.0;
const FEED_X: f32 = 280.0;
const FEED_Y: f32 = 150.0;
/// The requests page is the connections segment now (v0.9.5).
pub fn render_requests(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    render_connections(dir)
}
pub fn render_proxy_regression(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;
    use slint::platform::{PointerEventButton, WindowEvent};
    use slint::{ModelRc, VecModel};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen {
        window: surface.clone(),
        started: Instant::now(),
    }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_connected(true);
    app.set_page(1);
    app.show()?;
    let names: Vec<String> = (0..1103).map(|n| format!("Node {n:04}")).collect();
    let mut all = serde_json::Map::new();
    all.insert(
        "Large".into(),
        json!({"type":"Selector","all":names,"now":"Node 1102"}),
    );
    for n in &names {
        all.insert(n.clone(), json!({"type":"Shadowsocks"}));
    }
    let all = serde_json::Value::Object(all);
    let nodes = crate::proxies::nodes(&all, "Large", &Default::default(), "");
    assert_eq!(nodes.len(), 1103, "node projection must not truncate");
    app.set_proxy_layout("标签页".into());
    app.set_proxy_search_open(true);
    app.set_search("not-found".into());
    crate::apply_proxy_groups(&app, vec![]);
    frame(&app, &surface, dir, "proxy-search-empty")?;
    surface.set_size(PhysicalSize::new(780, 680));
    app.set_search("SHADOW   1102".into());
    let found = crate::proxies::nodes(&all, "Large", &Default::default(), "SHADOW   1102");
    assert_eq!(found.len(), 1);
    app.set_nodes(ModelRc::new(VecModel::from(found.clone())));
    app.set_selected_group("Large".into());
    crate::apply_proxy_groups(&app, vec![crate::proxies::Group {
        icon: String::new(),
        name: "Large".into(),
        kind: "Selector".into(),
        now: "Node 1102".into(),
        count: 1,
        expanded: true,
        selectable: true,
        initial: "L".into(),
        nodes: found,
    }]);
    frame(&app, &surface, dir, "proxy-search-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_search("".into());
    app.set_proxy_search_open(false);
    let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let capture = actions.clone();
    app.on_tool_action(move |kind, _, name, _, _| {
        if kind == "group-choose" {
            capture.borrow_mut().push(name.to_string());
        }
    });
    for style in ["标签页", "列表", "折叠分组"] {
        app.set_proxy_layout(style.into());
        app.set_nodes(ModelRc::new(VecModel::from(nodes.clone())));
        app.set_selected_group("Large".into());
        crate::apply_proxy_groups(
            &app,
            vec![crate::proxies::Group {
                icon: String::new(),
                name: "Large".into(),
                kind: "Selector".into(),
                now: "Node 1102".into(),
                count: 1103,
                expanded: true,
                selectable: true,
                initial: "L".into(),
                nodes: nodes.clone(),
            }],
        );
        app.set_proxy_scroll_y(0.0);
        frame(&app, &surface, dir, &format!("proxy-large-{style}-top"))?;
        assert!(app.get_proxy_scroll_range() > 20000.0);
        app.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(500.0, 400.0),
            delta_x: 0.0,
            delta_y: -1000000.0,
        });
        frame(&app, &surface, dir, &format!("proxy-large-{style}-bottom"))?;
        assert!(
            app.get_proxy_scroll_y() < -10000.0,
            "scroll range must cover all rows"
        );
        actions.borrow_mut().clear();
        for x in [260.0, 480.0, 710.0, 940.0] {
            for y in (590..815).step_by(8) {
                let position = slint::LogicalPosition::new(x, y as f32);
                app.window().dispatch_event(WindowEvent::PointerPressed {
                    position,
                    button: PointerEventButton::Left,
                });
                app.window().dispatch_event(WindowEvent::PointerReleased {
                    position,
                    button: PointerEventButton::Left,
                });
            }
        }
        assert!(
            actions.borrow().iter().any(|s| s == "Node 1102"),
            "last node must be reachable in {style}"
        );
    }
    app.set_proxy_layout("标签页".into());
    let mut phase_nodes = nodes.clone();
    phase_nodes[0].phase = "queued".into();
    phase_nodes[1].phase = "running".into();
    app.set_nodes(ModelRc::new(VecModel::from(phase_nodes)));
    crate::rebuild_proxy_view(&app);
    app.set_proxy_scroll_y(0.0);
    app.set_group_testing(true);
    std::thread::sleep(std::time::Duration::from_millis(120));
    frame(&app, &surface, dir, "proxy-probe-phases")?;
    Ok(())
}
fn picker_fixture_render(app: &AppWindow) {
    use slint::{ModelRc, VecModel};
    let query = app.get_search().to_lowercase();
    let nodes: Vec<_> = [
        "🇯🇵 日本 01",
        "🇭🇰 香港 01",
        "🇸🇬 新加坡 01",
        "🇺🇸 美国 01",
        "DIRECT",
        "REJECT",
    ]
    .into_iter()
    .filter(|name| name.to_lowercase().contains(&query))
    .map(|name| crate::NodeRow {
        name: name.into(),
        kind: "Shadowsocks".into(),
        delay: "42 ms".into(),
        selected: name == "🇯🇵 日本 01",
        ..Default::default()
    })
    .collect();
    let rows = app
        .get_group_summary()
        .iter()
        .map(|group| crate::GroupRow {
            name: group.name,
            now: "🇯🇵 日本 01".into(),
            initial: group.initial,
            kind: "Selector".into(),
            count: 6,
            expanded: true,
            selectable: true,
            nodes: ModelRc::new(VecModel::from(nodes.clone())),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    app.set_nodes(crate::ui_models::sync(&app.get_nodes(), nodes));
    app.set_proxy_groups(ModelRc::new(VecModel::from(rows)));
    crate::rebuild_proxy_view(app);
}
fn layout_examples(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    source: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{json, Value};
    use slint::{ModelRc, VecModel};
    app.set_connected(true);
    let source: serde_yaml::Value = serde_yaml::from_slice(&std::fs::read(source)?)?;
    // Copy names/types only. Never put node credentials, server URLs or keys into preview models.
    let mut all = serde_json::Map::new();
    for proxy in source["proxies"].as_sequence().into_iter().flatten() {
        if let Some(name) = proxy["name"].as_str() {
            all.insert(
                name.into(),
                json!({"type": match proxy["type"].as_str().unwrap_or("") { "ss" => "Shadowsocks", other => other }}),
            );
        }
    }
    all.insert("DIRECT".into(), json!({"type":"Direct"}));
    all.insert("REJECT".into(), json!({"type":"Reject"}));
    let mut names = Vec::new();
    for group in source["proxy-groups"].as_sequence().into_iter().flatten() {
        if let Some(name) = group["name"].as_str() {
            let members: Vec<String> = group["proxies"]
                .as_sequence()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            let kind = match group["type"].as_str().unwrap_or("") {
                "select" => "Selector",
                "url-test" => "URLTest",
                "fallback" => "Fallback",
                "load-balance" => "LoadBalance",
                other => other,
            };
            all.insert(name.into(),json!({"type":kind,"all":members,"now":members.first().cloned().unwrap_or_default()}));
            names.push(name.to_owned());
        }
    }
    let all = Value::Object(all);
    let settings = crate::store::Settings::default();
    let selected = names.first().cloned().unwrap_or_default();
    app.set_page(1);
    app.set_dark(false);
    app.set_error_message("".into());
    app.set_selected_group(selected.clone().into());
    app.set_groups(ModelRc::new(VecModel::from(
        names
            .iter()
            .map(|s| s.clone().into())
            .collect::<Vec<slint::SharedString>>(),
    )));
    app.set_nodes(ModelRc::new(VecModel::from(crate::proxies::nodes(
        &all, &selected, &settings, "",
    ))));
    let make_groups = |expand: bool| {
        names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let kind = all[name]["type"].as_str().unwrap_or("");
                crate::GroupRow {
                    icon: "".into(),
                    name: name.clone().into(),
                    kind: kind.into(),
                    now: all[name]["now"].as_str().unwrap_or("").into(),
                    initial: name
                        .chars()
                        .find(|c| c.is_alphanumeric())
                        .map(|c| c.to_string())
                        .unwrap_or_default()
                        .into(),
                    count: all[name]["all"]
                        .as_array()
                        .map(|a| a.len() as i32)
                        .unwrap_or(0),
                    expanded: expand && index < 2,
                    selectable: crate::proxies::selectable(kind),
                    nodes: ModelRc::new(VecModel::from(if expand && index < 2 {
                        crate::proxies::nodes(&all, name, &settings, "")
                    } else {
                        Vec::new()
                    })),
                    column: 0,
                    top: 0.0,
                    height: 64.0,
                    columns: 1,
                }
            })
            .collect::<Vec<_>>()
    };
    // The same snapshot application path used by the running UI, without networking.
    app.set_proxy_layout("列表".into());
    app.set_proxy_groups(ModelRc::new(VecModel::from(make_groups(true))));
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-benchmark-warmup")?;
    let raw = || {
        make_groups(true)
            .into_iter()
            .map(|g| crate::proxies::Group {
                icon: g.icon.to_string(),
                name: g.name.into(),
                kind: g.kind.into(),
                now: g.now.into(),
                initial: g.initial.into(),
                count: g.count,
                expanded: g.expanded,
                selectable: g.selectable,
                nodes: g.nodes.iter().collect(),
            })
            .collect::<Vec<_>>()
    };
    let mut timings = serde_json::Map::new();
    for toggle in [false, true] {
        let mut samples = Vec::new();
        for index in 0..8 {
            let mut groups = raw();
            if toggle && index % 2 == 0 {
                if let Some(first) = groups.first_mut() {
                    first.expanded = false;
                    first.nodes.clear();
                }
            }
            let started = Instant::now();
            crate::apply_proxy_groups(app, groups);
            slint::platform::update_timers_and_animations();
            surface.request_redraw();
            let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(1176, 816);
            surface.draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), 1176);
            });
            samples.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        timings.insert(
            if toggle {
                "toggle_median_ms"
            } else {
                "unchanged_refresh_median_ms"
            }
            .into(),
            json!(samples[samples.len() / 2]),
        );
    }
    std::fs::write(
        dir.join("proxy-benchmark.json"),
        serde_json::to_vec_pretty(&timings)?,
    )?;
    let actions = Rc::new(std::cell::RefCell::new(
        Vec::<(String, String, String)>::new(),
    ));
    let captured = actions.clone();
    app.on_tool_action(move |action, a, b, _, _| {
        captured
            .borrow_mut()
            .push((action.into(), a.into(), b.into()))
    });
    for (style, name, expand) in [
        ("列表", "proxy-list-layout", false),
        ("列表", "proxy-list-expanded", true),
        ("标签页", "proxy-tab-layout", false),
        ("折叠分组", "proxy-fold-layout", true),
    ] {
        app.set_proxy_layout(style.into());
        app.set_proxy_groups(ModelRc::new(VecModel::from(make_groups(expand))));
        crate::rebuild_proxy_view(app);
        frame(app, surface, dir, name)?;
        let position = slint::LogicalPosition::new(
            275.0,
            if style == "标签页" {
                160.0
            } else if expand {
                170.0
            } else {
                110.0
            },
        );
        for pressed in [true, false] {
            let button = slint::platform::PointerEventButton::Left;
            app.window().dispatch_event(if pressed {
                slint::platform::WindowEvent::PointerPressed { position, button }
            } else {
                slint::platform::WindowEvent::PointerReleased { position, button }
            });
        }
        let action = actions
            .borrow_mut()
            .pop()
            .ok_or("proxy layout did not dispatch click")?;
        let expected = if expand || style == "标签页" {
            "group-choose"
        } else {
            "proxy-toggle"
        };
        if action.0 != expected || action.1 != selected {
            return Err(format!("proxy layout {style}: unexpected callback").into());
        }
    }
    app.set_proxy_layout("标签页".into());
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tab-layout")?;
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(1138.0, 38.0);
    app.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    app.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    frame(app, surface, dir, "proxy-menu-layout")?;
    // Exercise the actual popup hit testing, not just its rendering.
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        app.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        app.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        // Pump a subsequent UI turn for context-menu -> dialog deferrals.
        std::thread::sleep(std::time::Duration::from_millis(2));
        slint::platform::update_timers_and_animations();
        // A real event loop lays out a submenu before the next independent click.
        let size = app.window().size();
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
        surface.request_redraw();
        surface.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), size.width as usize);
        });
    };
    click(500.0, 48.0);
    app.set_proxy_layout("列表".into());
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-menu-list")?;
    for (index, section, values) in [
        (0, "风格", ["列表", "标签页", "折叠分组"]),
        (1, "排序", ["默认", "延迟", "名称"]),
        (2, "布局", ["宽松", "标准", "紧凑"]),
        (3, "尺寸", ["宽松", "标准", "紧凑"]),
        (4, "图标样式", ["色块", "纯图标", "隐藏"]),
    ] {
        for (option_index, value) in values.into_iter().enumerate() {
            actions.borrow_mut().clear();
            click(1138.0, 38.0);
            frame(app, surface, dir, "proxy-menu-list")?;
            // Alternate between the row label and the arrow hit targets.
            click(
                if option_index == 1 { 1140.0 } else { 920.0 },
                94.0 + index as f32 * 44.0,
            );
            frame(app, surface, dir, &format!("proxy-submenu-{index}"))?;
            if option_index == 0 {
                click(960.0, 92.0); // Back must keep the popup open.
                frame(app, surface, dir, "proxy-menu-back")?;
                click(920.0, 94.0 + index as f32 * 44.0);
                frame(app, surface, dir, &format!("proxy-submenu-{index}"))?;
            }
            click(920.0, 134.0 + option_index as f32 * 44.0);
            frame(app, surface, dir, "proxy-menu-after-selection")?;
            let expected = (
                "proxy-option".to_owned(),
                section.to_owned(),
                value.to_owned(),
            );
            if !actions.borrow().contains(&expected) {
                return Err(format!(
                    "menu {section}: selection click did not dispatch {value}; actual {:?}",
                    actions.borrow()
                )
                .into());
            }
        }
    }
    for (checked, value) in [(false, "true"), (true, "false")] {
        app.set_hide_timeouts(checked);
        actions.borrow_mut().clear();
        click(1138.0, 38.0);
        frame(app, surface, dir, "proxy-menu-list")?;
        click(960.0, 315.0);
        if !actions
            .borrow()
            .contains(&("proxy-option".into(), "隐藏超时代理".into(), value.into()))
        {
            return Err("timeout menu click did not dispatch toggle".into());
        }
    }
    app.set_proxy_layout("标签页".into());
    crate::rebuild_proxy_view(app);
    actions.borrow_mut().clear();
    frame(app, surface, dir, "proxy-tab-layout")?;
    click(1138.0, 38.0);
    frame(app, surface, dir, "proxy-menu-layout")?;
    click(960.0, 94.0);
    if !actions.borrow().iter().any(|a| a.0 == "proxy-locate") {
        return Err("locate menu click did not dispatch".into());
    }
    // The compact round picker must replace the old wide ComboBox.
    let picked = Rc::new(std::cell::RefCell::new(String::new()));
    let capture = picked.clone();
    app.on_group_changed(move |name| *capture.borrow_mut() = name.into());
    click(1142.0, 104.0);
    frame(app, surface, dir, "proxy-group-picker")?;
    let second = app.get_proxy_groups().row_data(1).unwrap_or_default().name;
    click(1000.0, 204.0);
    if app.get_selected_group() != second || picked.borrow().as_str() != second.as_str() {
        return Err("round group picker did not choose group".into());
    }
    frame(app, surface, dir, "proxy-picker-selected")?;
    click(1142.0, 104.0);
    frame(app, surface, dir, "proxy-group-picker")?;
    app.window().dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(1000.0, 300.0),
        delta_x: 0.0,
        delta_y: -1200.0,
    });
    frame(app, surface, dir, "proxy-group-picker-end")?;
    let count = app.get_proxy_groups().row_count();
    let last = app
        .get_proxy_groups()
        .row_data(count - 1)
        .unwrap_or_default()
        .name;
    click(1000.0, 424.0);
    if app.get_selected_group() != last {
        return Err("group picker could not reach final group".into());
    }
    frame(app, surface, dir, "proxy-tabs-overflow")?;
    app.set_selected_group(selected.clone().into());
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tab-layout")?;
    click(1142.0, 104.0);
    frame(app, surface, dir, "proxy-picker-keyboard")?;
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::DownArrow.into(),
    });
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Return.into(),
    });
    if app.get_selected_group() != second {
        return Err("group picker keyboard navigation failed".into());
    }
    app.set_selected_group(selected.clone().into());
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tab-layout")?;
    click(1040.0, 38.0);
    if !app.get_proxy_search_open() {
        return Err("search icon did not open input".into());
    }
    frame(app, surface, dir, "proxy-search-layout")?;
    let query = Rc::new(std::cell::RefCell::new(String::new()));
    let capture = query.clone();
    app.on_search_changed(move |value| *capture.borrow_mut() = value.into());
    app.window()
        .dispatch_event(WindowEvent::KeyPressed { text: "香".into() });
    app.window()
        .dispatch_event(WindowEvent::KeyReleased { text: "香".into() });
    if app.get_search() != "香" || query.borrow().as_str() != "香" {
        return Err("search text input did not accept and dispatch text".into());
    }
    app.set_search("香港".into());
    click(1040.0, 38.0);
    if app.get_proxy_search_open() || !app.get_search().is_empty() {
        return Err("closing search did not reset input".into());
    }
    app.set_connected(true);
    actions.borrow_mut().clear();
    click(1084.0, 38.0);
    if !actions.borrow().iter().any(|a| a.0 == "group-test") {
        return Err("group test icon did not dispatch".into());
    }
    app.set_connected(false);
    let tested = Rc::new(std::cell::RefCell::new(String::new()));
    let capture = tested.clone();
    app.on_test_node(move |_, name| *capture.borrow_mut() = name.into());
    frame(app, surface, dir, "proxy-tab-layout")?;
    click(441.0, 201.0);
    assert!(
        tested.borrow().is_empty(),
        "disconnected probe controls must not dispatch"
    );
    app.set_connected(true);
    frame(app, surface, dir, "proxy-online-test-control")?;
    click(441.0, 201.0);
    if *tested.borrow()
        != app
            .get_nodes()
            .row_data(0)
            .unwrap_or_default()
            .name
            .as_str()
    {
        return Err("node test icon did not dispatch original node name".into());
    }
    app.set_proxy_card("宽松".into());
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tab-loose-layout")?;
    surface.set_size(PhysicalSize::new(1000, 740));
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tabs-compact-window")?;
    surface.set_size(PhysicalSize::new(380, 740));
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tabs-narrow")?;
    surface.set_size(PhysicalSize::new(1400, 900));
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-tabs-wide-window")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_proxy_card("标准".into());
    app.set_page(2);
    app.set_error_message("".into());
    app.set_profiles(ModelRc::new(VecModel::from(vec![
        crate::ProfileRow {
            id: "1".into(),
            name: "示例订阅".into(),
            source: "https://example.invalid/subscription".into(),
            age_key: "preview-age-key".into(),
            subtitle: "远程".into(),
            expiry: "2027-01-18".into(),
            detail: "example.invalid".into(),
            last: "刚刚更新".into(),
            active: true,
            remote: true,
            auto_update: true,
            interval: "1440".into(),
            ..Default::default()
        },
        crate::ProfileRow {
            id: "2".into(),
            name: "本地配置".into(),
            subtitle: "本地".into(),
            detail: "本地文件".into(),
            last: "尚未更新".into(),
            interval: "1440".into(),
            ..Default::default()
        },
    ])));
    let mut demo_profiles: Vec<_> = app.get_profiles().iter().collect();
    demo_profiles.extend([
        crate::ProfileRow {
            id: "3".into(),
            name: "示例：已到期订阅".into(),
            subtitle: "远程".into(),
            expiry: "2026-07-28".into(),
            expired: true,
            last: "3 个月前".into(),
            ..Default::default()
        },
        crate::ProfileRow {
            id: "4".into(),
            name: "示例：很长的配置名称在卡片中应当省略而不会挤压日期.yaml".into(),
            subtitle: "远程".into(),
            expiry: "2027-11-18".into(),
            last: "22 小时前".into(),
            ..Default::default()
        },
        crate::ProfileRow {
            id: "5".into(),
            name: "示例：更新状态".into(),
            subtitle: "远程".into(),
            updating: true,
            state: "等待更新".into(),
            ..Default::default()
        },
    ]);
    app.set_profiles(ModelRc::new(VecModel::from(demo_profiles)));
    frame(app, surface, dir, "profiles-populated-layout")?;
    let saved = Rc::new(std::cell::RefCell::new(None));
    let capture = saved.clone();
    app.on_save_profile(move |id, name, source, auto, minutes, age_key, has_file, file, _trust| {
        *capture.borrow_mut() = Some((
            id.to_string(),
            name.to_string(),
            source.to_string(),
            auto,
            minutes.to_string(),
            age_key.to_string(),
            has_file.then(|| file.to_string()),
        ));
    });
    // Right-click opens the real per-card context menu.
    let pos = slint::LogicalPosition::new(440.0, 116.0);
    app.window().dispatch_event(WindowEvent::PointerPressed {
        position: pos,
        button: PointerEventButton::Right,
    });
    app.window().dispatch_event(WindowEvent::PointerReleased {
        position: pos,
        button: PointerEventButton::Right,
    });
    frame(app, surface, dir, "profile-context-layout")?;
    click(550.0, 160.0);
    frame(app, surface, dir, "profile-editor-layout")?;
    // edit.dart trustSubscription below the auto-update rows.
    let form = slint::LogicalPosition::new(580.0, 400.0);
    app.window().dispatch_event(WindowEvent::PointerMoved { position: form });
    app.window().dispatch_event(WindowEvent::PointerScrolled { position: form, delta_x: 0.0, delta_y: -400.0 });
    frame(app, surface, dir, "profile-editor-trust")?;
    app.window().dispatch_event(WindowEvent::PointerScrolled { position: form, delta_x: 0.0, delta_y: 400.0 });
    click(815.0, 637.0);
    if saved
        .borrow()
        .as_ref()
        .is_none_or(|v| {
            v.0 != "1" || v.4 != "1440" || !v.3 || v.5 != "preview-age-key" || v.6.is_some()
        })
    {
        return Err("profile editor did not dispatch current settings".into());
    }
    app.set_error_message("自动更新间隔必须为正整数分钟".into());
    frame(app, surface, dir, "profile-editor-validation-layout")?;
    app.invoke_profile_editor_done();
    app.set_error_message("".into());
    frame(app, surface, dir, "profile-editor-saved-layout")?;
    // dialogs.showAgeSecretKeyInput: an encrypted import asks for the key.
    let age_calls = Rc::new(std::cell::RefCell::new(Vec::<(String, String)>::new()));
    let calls = age_calls.clone();
    app.on_submit_age_key(move |id, key| calls.borrow_mut().push((id.to_string(), key.to_string())));
    app.set_age_request_id("42".into());
    app.set_age_request_name("示例加密订阅".into());
    app.invoke_show_profile_age_key();
    frame(app, surface, dir, "profile-age-key-layout")?;
    click(AGE_CONFIRM.0, AGE_CONFIRM.1);
    if !age_calls.borrow().is_empty() {
        return Err("an empty age key must not submit".into());
    }
    click(AGE_FIELD.0, AGE_FIELD.1);
    for ch in "AGE-SECRET-KEY-1PREVIEW".chars() {
        let text: slint::SharedString = ch.to_string().into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text });
    }
    frame(app, surface, dir, "profile-age-key-filled-layout")?;
    click(AGE_CONFIRM.0, AGE_CONFIRM.1);
    frame(app, surface, dir, "profile-age-key-submitted-layout")?;
    app.invoke_show_profile_age_key();
    frame(app, surface, dir, "profile-age-key-reopened-layout")?;
    click(AGE_CANCEL.0, AGE_CANCEL.1);
    frame(app, surface, dir, "profile-age-key-cancelled-layout")?;
    if *age_calls.borrow()
        != [
            ("42".to_string(), "AGE-SECRET-KEY-1PREVIEW".to_string()),
            ("42".to_string(), String::new()),
        ]
    {
        return Err(format!("age key prompt dispatched {:?}", age_calls.borrow()).into());
    }
    let applied = Rc::new(std::cell::RefCell::new(String::new()));
    let profile_calls = Rc::new(std::cell::RefCell::new(Vec::<(String, String)>::new()));
    let calls = profile_calls.clone();
    let popup_weak = app.as_weak();
    let capture = applied.clone();
    app.on_profile_action(move |id, action| {
        calls
            .borrow_mut()
            .push((id.to_string(), action.to_string()));
        if action == "apply" {
            *capture.borrow_mut() = id.to_string();
        }
        if let Some(w) = popup_weak.upgrade() {
            if action == "preview" {
                w.set_profile_document_title("示例订阅".into());
                w.set_profile_document(
                    "# 示例运行配置，非真实配置\nproxies: []\nrules: [\"MATCH,DIRECT\"]\n".into(),
                );
                w.invoke_show_profile_document();
            }
            if action == "edit-file" {
                let text = "# 示例原始配置，非真实订阅\nproxies: []\nrules: ['MATCH,DIRECT']\n";
                w.set_file_edit_id(id);
                w.set_profile_document_title("示例订阅".into());
                w.set_file_edit_text(text.into());
                w.set_file_edit_original(text.into());
                w.invoke_show_profile_file();
            }
            if action == "qr" {
                w.set_profile_document_title("示例订阅".into());
                w.set_profile_qr(
                    crate::profile_ops::qr_image("https://example.invalid/subscription").unwrap(),
                );
                w.set_profile_qr_error("".into());
                w.invoke_show_profile_qr();
            }
        }
    });
    click(800.0, 116.0);
    if applied.borrow().as_str() != "2" {
        return Err("profile card click did not select profile".into());
    }
    frame(app, surface, dir, "profiles-compact-layout")?;
    let move_capture = Rc::new(std::cell::RefCell::new(None));
    let moved = move_capture.clone();
    let weak = app.as_weak();
    app.on_profile_order_move(move |from, to| {
        *moved.borrow_mut() = Some((from, to));
        if let Some(w) = weak.upgrade() {
            let mut rows: Vec<_> = w.get_reorder_profiles().iter().collect();
            let row = rows.remove(from as usize);
            rows.insert(to as usize, row);
            w.set_reorder_profiles(ModelRc::new(VecModel::from(rows)));
        }
    });
    click(1040.0, 48.0);
    frame(app, surface, dir, "profile-sort-layout")?;
    let position = slint::LogicalPosition::new(1120.0, 116.0);
    app.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    app.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    let position = slint::LogicalPosition::new(1120.0, 168.0);
    app.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    app.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    if *move_capture.borrow() != Some((0, 1)) {
        return Err("profile sort handle did not move the first row".into());
    }
    frame(app, surface, dir, "profile-sort-moved-layout")?;

    let saved_order = Rc::new(std::cell::RefCell::new(String::new()));
    let capture = saved_order.clone();
    let weak = app.as_weak();
    app.on_profile_order_save(move || {
        if let Some(w) = weak.upgrade() {
            *capture.borrow_mut() = w
                .get_reorder_profiles()
                .iter()
                .map(|p| p.id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            w.invoke_profile_editor_done();
        }
    });
    click(1112.0, 778.0);
    if saved_order.borrow().as_str() != "2,1,3,4,5" {
        return Err("profile sort save did not dispatch the dragged order".into());
    }

    // AddProfileMenu: a picture or a file goes to its picker, a link to the form.
    let sources = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let capture = sources.clone();
    app.on_add_profile_from(move |source| capture.borrow_mut().push(source.into()));
    let settle = |name: &str| -> Result<(), Box<dyn std::error::Error>> {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frame(app, surface, dir, name)?;
        frame(app, surface, dir, name)
    };
    click(1138.0, 48.0);
    frame(app, surface, dir, "profile-add-menu-layout")?;
    click(1040.0, 107.0);
    settle("profile-add-menu-closed-layout")?;
    click(1138.0, 48.0);
    click(1040.0, 153.0);
    settle("profile-add-menu-closed-layout")?;
    assert_eq!(*sources.borrow(), ["qr", "file"]);
    app.on_import_link_issue(|link| crate::link_import::link_issue(&link).into());
    let imported = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let capture = imported.clone();
    app.on_import_profile(move |_, link, _| capture.borrow_mut().push(link.into()));
    click(1138.0, 48.0);
    click(1040.0, 199.0);
    settle("profile-add-layout")?;
    let enter: slint::SharedString = slint::platform::Key::Return.into();
    app.window().dispatch_event(WindowEvent::KeyPressed { text: enter.clone() });
    app.window().dispatch_event(WindowEvent::KeyReleased { text: enter.clone() });
    frame(app, surface, dir, "profile-add-empty-layout")?;
    assert!(imported.borrow().is_empty(), "an empty link stays in the form");
    app.set_profile_source("https://sub.example.invalid/one".into());
    app.window().dispatch_event(WindowEvent::KeyPressed { text: enter.clone() });
    app.window().dispatch_event(WindowEvent::KeyReleased { text: enter });
    frame(app, surface, dir, "profile-add-sent-layout")?;
    assert_eq!(*imported.borrow(), ["https://sub.example.invalid/one"]);
    assert_eq!(app.get_profile_source(), "", "the next form starts empty");
    // _initLink: a clash:// link asks before anything is fetched.
    let answers = Rc::new(std::cell::RefCell::new(Vec::<bool>::new()));
    let capture = answers.clone();
    app.on_link_answered(move |accepted| capture.borrow_mut().push(accepted));
    app.invoke_offer_link(format!("https://sub.example.invalid/api/v1/client/subscribe?token={}", "0123456789abcdef".repeat(4)).into());
    settle("profile-link-offer-layout")?;
    assert!(app.invoke_link_offered());
    assert!(app.invoke_escape_dialog(), "Escape declines");
    assert!(!app.invoke_link_offered());
    app.invoke_offer_link("https://sub.example.invalid/two".into());
    settle("profile-link-offer-short-layout")?;
    click(770.0, 470.0);
    assert_eq!(*answers.borrow(), [false, true]);
    click(1138.0, 48.0);
    click(1040.0, 199.0);
    settle("profile-add-layout")?;
    // NamedUrlForm's batch: the count, then the lines at fault.
    app.on_import_links_check(|text, attempted| {
        crate::link_import_check(&text, attempted, &std::collections::HashSet::from(["https://sub.example.invalid/held".to_string()]))
    });
    for (text, name) in [
        ("", "profile-add-batch-layout"),
        ("https://sub.example.invalid/one\nhttps://sub.example.invalid/held\ntrojan://fixture@a.invalid:443#Node A", "profile-add-batch-count-layout"),
        ("https://sub.example.invalid/one\nnot a link", "profile-add-batch-issue-layout"),
    ] {
        app.set_add_batch(true);
        app.set_add_links(text.into());
        frame(app, surface, dir, name)?;
    }
    app.set_add_batch(false);
    app.set_add_links("".into());
    click(270.0, 700.0);
    let context = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        app.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        app.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Right,
        });
        app.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Right,
        });
    };
    context(440.0, 116.0);
    click(550.0, 292.0);
    frame(app, surface, dir, "profile-more-menu-layout")?;
    click(550.0, 204.0);
    frame(app, surface, dir, "profile-runtime-preview-layout")?;
    if !profile_calls
        .borrow()
        .contains(&("1".into(), "preview".into()))
    {
        return Err("runtime preview menu did not dispatch".into());
    }
    click(955.0, 708.0);
    context(440.0, 116.0);
    click(550.0, 292.0);
    click(550.0, 248.0);
    if !profile_calls
        .borrow()
        .contains(&("1".into(), "copy".into()))
    {
        return Err("copy menu did not dispatch".into());
    }
    context(440.0, 116.0);
    click(550.0, 292.0);
    click(550.0, 292.0);
    frame(app, surface, dir, "profile-qr-layout")?;
    if !profile_calls.borrow().contains(&("1".into(), "qr".into())) {
        return Err("QR menu did not dispatch".into());
    }
    app.set_dark(true);
    frame(app, surface, dir, "profile-qr-dark-layout")?;
    app.set_dark(false);
    app.set_profile_qr(
        crate::profile_ops::qr_image("https://example.invalid/订阅?token=示例").unwrap(),
    );
    frame(app, surface, dir, "profile-qr-unicode-layout")?;
    app.set_profile_qr_error(
        crate::profile_ops::qr_image(&"a".repeat(4000))
            .err()
            .unwrap()
            .to_string()
            .into(),
    );
    frame(app, surface, dir, "profile-qr-too-long-layout")?;
    click(240.0, 700.0);
    context(440.0, 116.0);
    click(550.0, 292.0);
    click(550.0, 336.0);
    if !profile_calls
        .borrow()
        .contains(&("1".into(), "export".into()))
    {
        return Err("export menu did not dispatch".into());
    }
    context(440.0, 116.0);
    click(550.0, 336.0);
    frame(app, surface, dir, "profile-delete-confirm-layout")?;
    app.set_dark(true);
    frame(app, surface, dir, "profile-delete-dark-layout")?;
    app.set_dark(false);
    click(665.0, 516.0);
    if profile_calls.borrow().iter().any(|(_, a)| a == "delete") {
        return Err("cancelled deletion dispatched delete".into());
    }
    context(440.0, 116.0);
    click(550.0, 336.0);
    frame(app, surface, dir, "profile-delete-confirm-layout")?;
    click(750.0, 516.0);
    if !profile_calls
        .borrow()
        .contains(&("1".into(), "delete".into()))
    {
        return Err("confirmed deletion did not dispatch".into());
    }
    app.invoke_profile_editor_done();
    context(800.0, 116.0);
    click(1040.0, 248.0);
    frame(app, surface, dir, "profile-local-more-layout")?;
    click(1040.0, 248.0);
    if !profile_calls
        .borrow()
        .contains(&("2".into(), "export".into()))
    {
        return Err("local profile export menu did not dispatch".into());
    }
    surface.set_size(PhysicalSize::new(1000, 740));
    frame(app, surface, dir, "profiles-narrow-layout")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "profiles-smallest-layout")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // The sidebar widens again.
    frame(app, surface, dir, "profiles-restored-layout")?;
    std::thread::sleep(std::time::Duration::from_millis(350));
    frame(app, surface, dir, "profiles-restored-layout")?;
    app.set_page(0);
    app.set_page(2);
    context(440.0, 116.0);
    click(550.0, 160.0);
    frame(app, surface, dir, "profile-file-entry")?;
    // Below name, URL and the age key row, as upstream's edit page orders them.
    click(580.0, 493.0);
    frame(app, surface, dir, "profile-file-loaded")?;
    // ExternalEdit: the button hands the draft out; a save there comes back.
    let handed = Rc::new(std::cell::RefCell::new(Vec::<(String, String)>::new()));
    let capture = handed.clone();
    let edit = app.global::<crate::ExternalEdit>();
    edit.on_open(move |key, extension, _| capture.borrow_mut().push((key.into(), extension.into())));
    click(990.0, 70.0);
    if handed.borrow().last() != Some(&("profile-file:1".into(), "yaml".into())) {
        return Err("external editor button did not hand out the profile draft".into());
    }
    let loaded = app.get_file_edit_text();
    edit.set_key("profile-file:2".into());
    edit.set_text("# another page
".into());
    edit.set_revision(edit.get_revision() + 1);
    frame(app, surface, dir, "profile-file-external-other")?;
    if app.get_file_edit_text() != loaded {
        return Err("another page's external save replaced the draft".into());
    }
    edit.set_key("profile-file:1".into());
    edit.set_text("# saved in the other program
proxies: []
".into());
    edit.set_revision(edit.get_revision() + 1);
    frame(app, surface, dir, "profile-file-external-saved")?;
    if app.get_file_edit_text() != "# saved in the other program
proxies: []
" {
        return Err("external save did not reach the draft".into());
    }
    app.set_file_edit_text(loaded);
    if !profile_calls
        .borrow()
        .contains(&("1".into(), "edit-file".into()))
    {
        return Err("configuration file entry did not open editor".into());
    }
    let file_save = Rc::new(std::cell::RefCell::new(None));
    let capture = file_save.clone();
    app.on_stage_profile_file(move |id, text| {
        *capture.borrow_mut() = Some((id.to_string(), text.to_string()));
    });
    app.set_file_edit_text("# unsaved change\nproxies: []\nrules: ['MATCH,REJECT']\n".into());
    click(930.0, 746.0);
    frame(app, surface, dir, "profile-file-unsaved-confirm")?;
    if !app.get_file_discard_confirm() || app.get_file_edit_text().is_empty() {
        return Err("dirty editor closed without confirmation".into());
    }
    app.set_dark(true);
    frame(app, surface, dir, "profile-file-dark")?;
    app.set_dark(false);
    // hasCacheChange: Cancel leaves without the text, OK stages it.
    app.set_file_discard_confirm(false);
    click(1015.0, 746.0);
    if file_save
        .borrow()
        .as_ref()
        .is_none_or(|(id, text)| id != "1" || !text.contains("MATCH,REJECT"))
    {
        return Err("file editor save did not stage current document".into());
    }
    app.set_error_message("规则目标不存在，已保留旧文件".into());
    frame(app, surface, dir, "profile-file-validation")?;
    app.set_busy(true);
    frame(app, surface, dir, "profile-file-saving")?;
    app.set_busy(false);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "profile-file-narrow")?;
    app.set_error_message("".into());
    app.invoke_profile_file_saved();
    if !app.get_file_edit_text().is_empty()
        || !app.get_file_edit_original().is_empty()
        || !app.get_file_edit_id().is_empty()
    {
        return Err("closing file editor retained document state".into());
    }
    frame(app, surface, dir, "profile-file-saved")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    // edit.dart _handleSaveEdit pops the text back to the form, whose Save
    // asks profileHasUpdate for a remote profile that updates itself.
    let staged = "# staged
proxies: []
rules: ['MATCH,DIRECT']
";
    app.set_file_edit_id("1".into());
    app.set_file_edit_text(staged.into());
    app.invoke_profile_file_staged();
    if app.get_file_staged_id() != "1" || app.get_file_staged_text() != staged {
        return Err("staging did not hand the file back to the form".into());
    }
    frame(app, surface, dir, "profile-editor-staged")?;
    *saved.borrow_mut() = None;
    click(815.0, 637.0);
    if app.get_profile_editor_confirm() != "auto" || saved.borrow().is_some() {
        return Err("staged save of an auto-updating profile did not ask first".into());
    }
    frame(app, surface, dir, "profile-editor-auto-confirm")?;
    click(815.0, 637.0);
    if saved
        .borrow()
        .as_ref()
        .is_none_or(|v| v.3 || v.6.as_deref() != Some(staged))
    {
        return Err("confirmed save did not turn off auto update with the staged file".into());
    }
    app.invoke_profile_editor_done();
    if !app.get_file_staged_id().is_empty() {
        return Err("saved form kept the staged file".into());
    }
    // fileIsUpdate: leaving with a staged file asks; Cancel drops it.
    app.set_file_edit_id("1".into());
    app.set_file_edit_text(staged.into());
    app.invoke_profile_file_staged();
    frame(app, surface, dir, "profile-editor-staged-again")?;
    click(735.0, 637.0);
    if app.get_profile_editor_confirm() != "leave" {
        return Err("leaving with a staged file did not ask".into());
    }
    frame(app, surface, dir, "profile-editor-leave-confirm")?;
    click(735.0, 637.0);
    if !app.get_file_staged_id().is_empty() || !app.get_profile_editor_confirm().is_empty() {
        return Err("declining to save kept the staged file".into());
    }
    frame(app, surface, dir, "profile-editor-left")?;
    app.invoke_profile_action("1".into(), "edit-file".into());
    frame(app, surface, dir, "profile-file-reopened")?;
    let picked = Rc::new(std::cell::Cell::new(0));
    let capture = picked.clone();
    app.on_choose_profile_file(move |id| {
        assert_eq!(id, "1");
        capture.set(capture.get() + 1);
    });
    let before = app.get_file_edit_text();
    click(1040.0, 70.0);
    if picked.get() != 1 || app.get_file_edit_text() != before {
        return Err("cancelled file picker changed the draft".into());
    }
    frame(app, surface, dir, "profile-file-upload-cancel")?;
    app.set_file_edit_text("# dirty before upload\nproxies: []\n".into());
    click(1040.0, 70.0);
    if !app.get_file_replace_confirm() || picked.get() != 1 {
        return Err("upload replaced dirty text without confirmation".into());
    }
    frame(app, surface, dir, "profile-file-upload-confirm")?;
    click(820.0, 746.0);
    if app.get_file_replace_confirm() {
        return Err("continue editing did not cancel upload confirmation".into());
    }
    click(1040.0, 70.0);
    click(930.0, 746.0);
    if picked.get() != 2 || app.get_file_replace_confirm() {
        return Err("confirmed upload did not dispatch file picker".into());
    }
    // Model the worker's successful file-load response: original baseline is retained.
    app.set_file_edit_text("# selected local file\nproxies: []\nrules: ['MATCH,REJECT']\n".into());
    if app.get_file_edit_text() == app.get_file_edit_original() {
        return Err("loaded file incorrectly marked saved".into());
    }
    frame(app, surface, dir, "profile-file-upload-staged")?;
    app.set_dark(true);
    frame(app, surface, dir, "profile-file-upload-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "profile-file-upload-narrow")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "profile-file-upload-restored")?;
    app.set_file_edit_text("# discard this edit\nproxies: []\n".into());
    click(930.0, 746.0);
    click(930.0, 746.0);
    if !app.get_file_edit_text().is_empty() {
        return Err("discard failed to close dirty editor".into());
    }
    // The editor pops back to the form (pushNestedPage); leave it too.
    frame(app, surface, dir, "profile-file-discarded-form")?;
    app.invoke_profile_editor_done();
    app.set_page(0);
    app.set_connection_count("2".into());
    app.set_recent_count("1".into());
    app.set_dns_count("1".into());
    app.set_dashboard_live(ModelRc::new(VecModel::from(vec![
        crate::FeedRow {
            id: "layout-live".into(),
            initial: "C".into(),
            a: "chrome.exe".into(),
            b: "example.invalid:443".into(),
            c: "🇯🇵 日本 01".into(),
            protocol: "TCP".into(),
            rule: "DomainSuffix(example.invalid)".into(),
            duration: "2.3 min".into(),
            d: "—".into(),
            e: "—".into(),
            ..Default::default()
        },
        crate::FeedRow {
            id: "layout-live2".into(),
            initial: "O".into(),
            a: "OneDrive.Sync.exe".into(),
            b: "long-domain-name.example.invalid:443".into(),
            c: "DIRECT".into(),
            protocol: "UDP".into(),
            rule: "GeoIP(cn)".into(),
            duration: "30 s".into(),
            d: "—".into(),
            e: "—".into(),
            ..Default::default()
        },
    ])));
    app.set_dashboard_recent(ModelRc::new(VecModel::from(vec![crate::FeedRow {
        id: "layout-recent".into(),
        initial: "C".into(),
        a: "12:00:00".into(),
        b: "chrome.exe".into(),
        c: "example.invalid:443".into(),
        d: "Domain".into(),
        e: "DIRECT".into(),
        f: "—".into(),
        ..Default::default()
    }])));
    app.set_dashboard_dns(ModelRc::new(VecModel::from(vec![crate::FeedRow {
        id: "dns:1".into(),
        a: "12:00:00".into(),
        b: "example.invalid".into(),
        c: "A".into(),
        d: "代理".into(),
        e: "示例结果".into(),
        f: "—".into(),
        ..Default::default()
    }])));
    let saved_widths = Rc::new(std::cell::RefCell::new(Vec::new()));
    let saved = saved_widths.clone();
    let dashboard = crate::dashboard_ui::install(app, Default::default(), move |prefs| {
        saved.borrow_mut().push(prefs)
    });
    dashboard.borrow_mut().accept(
        app,
        app.get_dashboard_live().iter().collect(),
        app.get_dashboard_recent().iter().collect(),
        Some(app.get_dashboard_dns().iter().collect()),
    );
    app.invoke_dashboard_event(0, "metrics".into(), "".into(), 510.8);
    frame(app, surface, dir, "dashboard-live-table-layout")?;
    click(390.0, 542.0);
    if app.get_dashboard_feed() != 1 || app.get_page() != 0 {
        return Err("dashboard recent tab must switch in place".into());
    }
    frame(app, surface, dir, "dashboard-recent-table-layout")?;
    click(480.0, 542.0);
    if app.get_dashboard_feed() != 2 || app.get_page() != 0 {
        return Err("dashboard DNS tab must switch in place".into());
    }
    frame(app, surface, dir, "dashboard-dns-table-layout")?;
    surface.set_size(PhysicalSize::new(1100, 740));
    app.set_dashboard_feed(0);
    frame(app, surface, dir, "dashboard-narrow-table-layout")?;
    surface.set_size(PhysicalSize::new(1400, 900));
    frame(app, surface, dir, "dashboard-wide-table-layout")?;
    surface.set_size(PhysicalSize::new(1900, 1000));
    frame(app, surface, dir, "dashboard-expanded-table-layout")?;
    // Actual header clicks exercise the upstream three-state cycle.
    click(280.0, 645.0);
    assert_eq!(
        app.get_dashboard_live().row_data(0).unwrap().id,
        "layout-live"
    );
    click(280.0, 645.0);
    assert_eq!(
        app.get_dashboard_live().row_data(0).unwrap().id,
        "layout-live2"
    );
    frame(app, surface, dir, "dashboard-sorted-table-layout")?;
    click(280.0, 645.0);
    assert_eq!(
        app.get_dashboard_live().row_data(0).unwrap().id,
        "layout-live"
    );
    let source_before = app.get_dashboard_live_columns().row_data(0).unwrap().size;
    let position = slint::LogicalPosition::new(418.0, 645.0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(468.0, 645.0),
        });
    assert!(
        saved_widths.borrow().is_empty(),
        "drag must not write settings before release"
    );
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(468.0, 645.0),
            button: slint::platform::PointerEventButton::Left,
        });
    assert_eq!(saved_widths.borrow().len(), 1);
    assert!(app.get_dashboard_live_columns().row_data(0).unwrap().size > source_before + 40.0);
    assert!(dashboard.borrow().prefs.widths.contains_key("live"));
    frame(app, surface, dir, "dashboard-resized-table-layout")?;
    // Right-click reset is an explicit native adapter for the header action.
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position: slint::LogicalPosition::new(280.0, 645.0),
            button: slint::platform::PointerEventButton::Right,
        });
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(280.0, 645.0),
            button: slint::platform::PointerEventButton::Right,
        });
    frame(app, surface, dir, "dashboard-reset-widths-menu-layout")?;
    click(330.0, 691.0);
    assert!(!dashboard.borrow().prefs.widths.contains_key("live"));
    assert_eq!(saved_widths.borrow().len(), 2);
    assert!(
        (app.get_dashboard_live_columns().row_data(0).unwrap().size - source_before).abs() < 0.1
    );
    app.set_dark(true);
    frame(app, surface, dir, "dashboard-dark-table-layout")?;

    app.set_dark(false);
    let base = app.get_dashboard_live().row_data(0).unwrap();
    let rows = (0..40)
        .map(|i| crate::FeedRow {
            id: format!("fade-{i}").into(),
            protocol: if i % 2 == 0 {
                "TCP".into()
            } else {
                "UDP".into()
            },
            ..base.clone()
        })
        .collect();
    dashboard.borrow_mut().accept(
        app,
        rows,
        app.get_dashboard_recent().iter().collect(),
        Some(app.get_dashboard_dns().iter().collect()),
    );
    assert_eq!(app.get_dashboard_tcp(), 20);
    assert_eq!(app.get_dashboard_udp(), 20);
    app.set_connection_count("40".into());
    app.set_group_summary(ModelRc::new(VecModel::from(
        (0..14)
            .map(|i| crate::SummaryGroup {
                icon: "".into(),
                name: match i {
                    0 => "🙂 TAGSS".into(),
                    1 => "🌎 国外媒体".into(),
                    2 => "🧲 海外 AI".into(),
                    _ => format!("summary-{i}").into(),
                },
                initial: match i {
                    0 => "T",
                    1 => "国",
                    2 => "海",
                    _ => "S",
                }
                .into(),
                now: match i {
                    0 => "🇯🇵 日本 01 | 1x JP",
                    1 => "🙂 TAGSS",
                    2 => "🇸🇬 新加坡 01 | 1x SG",
                    _ => "DIRECT",
                }
                .into(),
                timed_out: i < 3,
            })
            .collect::<Vec<_>>(),
    )));
    app.set_group_timeouts(3);
    frame(app, surface, dir, "dashboard-overflow-fade-light")?;
    assert_eq!(app.get_summary_columns(), 2);
    assert!(!app.get_summary_compact());
    app.set_dark(true);
    frame(app, surface, dir, "dashboard-overflow-fade-dark")?;
    app.set_dark(false);
    // A row opens its record on the requests page; the fade must let both the
    // click and the wheel reach the rows under it.
    let opened = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let captured = opened.clone();
    app.on_conn_event(move |kind, _, id| {
        if kind == "open" {
            captured.borrow_mut().push(id.to_string());
        }
    });
    click(300.0, 945.0);
    let first = opened
        .borrow()
        .last()
        .cloned()
        .ok_or("fade must allow row click")?;
    app.set_page(0);
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(300.0, 945.0),
            delta_x: 0.0,
            delta_y: -136.0,
        });
    frame(app, surface, dir, "dashboard-overflow-fade-scrolled")?;
    click(300.0, 945.0);
    app.set_page(0);
    if opened.borrow().last() == Some(&first) {
        return Err("fade must allow wheel scrolling".into());
    }
    app.set_proxy_layout("标签页".into());
    app.set_proxy_page_query("sidebar-saved".into());
    app.set_proxy_search_open(true);
    app.set_proxy_scroll_y(-120.0);
    let picker_calls = Rc::new(std::cell::RefCell::new(Vec::<(bool, String, String)>::new()));
    let captured = picker_calls.clone();
    let weak = app.as_weak();
    app.on_proxy_picker_changed(move |open, group, query| {
        captured
            .borrow_mut()
            .push((open, group.into(), query.into()));
        if open {
            if let Some(app) = weak.upgrade() {
                picker_fixture_render(&app);
            }
        }
    });
    let weak = app.as_weak();
    app.on_proxy_metrics_changed(move || {
        if let Some(app) = weak.upgrade() {
            crate::rebuild_proxy_view(&app);
        }
    });
    let weak = app.as_weak();
    app.on_search_changed(move |_| {
        if let Some(app) = weak.upgrade() {
            picker_fixture_render(&app);
        }
    });
    let selected = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let captured = selected.clone();
    let weak = app.as_weak();
    app.on_group_changed(move |id| {
        captured.borrow_mut().push(id.to_string());
        if let Some(app) = weak.upgrade() {
            picker_fixture_render(&app);
        }
    });
    // Standard density: row 4 reaches into the 44px fade; column 0 is group 8.
    click(1300.0, 945.0);
    frame(app, surface, dir, "proxy-picker-from-summary")?;
    assert_eq!(app.get_page(), 0, "picker must retain dashboard");
    assert!(app.get_proxy_picker_open());
    assert_eq!(picker_calls.borrow().last().unwrap().1, "summary-8");
    assert!(app.get_search().is_empty());
    app.invoke_close_proxy_picker();
    slint::platform::update_timers_and_animations();
    assert!(!app.get_proxy_picker_open());
    assert_eq!(app.get_search(), "sidebar-saved");
    frame(app, surface, dir, "proxy-picker-restored-state")?;
    assert_eq!(app.get_proxy_scroll_y(), -120.0);

    app.set_page(0);
    surface.set_size(PhysicalSize::new(1100, 740));
    frame(app, surface, dir, "dashboard-groups-single-column")?;
    assert_eq!(app.get_summary_columns(), 1);
    assert!(app.get_summary_compact());
    click(850.0, 580.0);
    assert_eq!(app.get_page(), 0);
    assert!(app.get_proxy_picker_open());
    assert_eq!(picker_calls.borrow().last().unwrap().1, "🙂 TAGSS");
    frame(app, surface, dir, "proxy-picker-narrow")?;
    app.invoke_close_proxy_picker();
    app.set_page(0);
    surface.set_size(PhysicalSize::new(1400, 820));
    frame(app, surface, dir, "dashboard-groups-compact-columns")?;
    assert_eq!(app.get_summary_columns(), 2);
    assert!(app.get_summary_compact());
    click(1180.0, 580.0);
    assert_eq!(app.get_page(), 0);
    assert!(app.get_proxy_picker_open());
    assert_eq!(picker_calls.borrow().last().unwrap().1, "🌎 国外媒体");
    app.invoke_close_proxy_picker();
    app.set_page(0);
    app.set_dark(true);
    frame(app, surface, dir, "dashboard-groups-compact-dark")?;
    app.set_dark(false);
    app.set_group_timeouts(0);
    let complete_summary = app.get_group_summary().iter().collect::<Vec<_>>();
    app.set_group_summary(ModelRc::new(VecModel::from(
        app.get_group_summary()
            .iter()
            .take(3)
            .map(|mut group| {
                group.timed_out = false;
                group
            })
            .collect::<Vec<_>>(),
    )));
    frame(app, surface, dir, "dashboard-groups-odd-count")?;
    dashboard_summaries(app, surface, dir, &complete_summary)?;

    app.set_group_summary(ModelRc::new(VecModel::from(complete_summary)));
    surface.set_size(PhysicalSize::new(1176, 816));
    let picker_actions = Rc::new(std::cell::RefCell::new(
        Vec::<(String, String, String)>::new(),
    ));
    let captured = picker_actions.clone();
    app.on_tool_action(move |action, group, node, _, _| {
        captured
            .borrow_mut()
            .push((action.into(), group.into(), node.into()))
    });
    app.invoke_open_proxy_picker("🙂 TAGSS".into());
    frame(app, surface, dir, "proxy-picker-tabs-layout")?;
    app.set_loading_tag("proxies".into());
    frame(app, surface, dir, "proxy-picker-loading")?;
    app.set_loading_tag("".into());
    assert_eq!(app.get_page(), 0);
    assert!(app.get_proxy_picker_open());
    assert_eq!(app.get_nodes().row_count(), 6);
    click(1138.0, 96.0);
    frame(app, surface, dir, "proxy-picker-nested-group-menu")?;
    click(1000.0, 196.0);
    assert!(
        app.get_proxy_picker_open(),
        "closing nested menu must retain sheet"
    );
    assert_eq!(app.get_selected_group(), "🌎 国外媒体");
    click(1050.0, 148.0);
    assert!(picker_actions
        .borrow()
        .iter()
        .any(|(action, group, node)| action == "group-choose"
            && group == "🌎 国外媒体"
            && node == "🇭🇰 香港 01"));
    assert!(
        app.get_proxy_picker_open(),
        "choosing a node must retain picker"
    );
    click(1094.0, 38.0);
    assert!(picker_actions
        .borrow()
        .iter()
        .any(|(action, group, _)| action == "group-test" && group == "🌎 国外媒体"));
    click(1050.0, 38.0);
    frame(app, surface, dir, "proxy-picker-search-open")?;
    for value in ["日", "本"] {
        app.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: value.into() });
        app.window()
            .dispatch_event(slint::platform::WindowEvent::KeyReleased { text: value.into() });
    }
    assert_eq!(app.get_search(), "日本");
    assert_eq!(app.get_nodes().row_count(), 1);
    assert_eq!(app.get_proxy_page_query(), "sidebar-saved");
    frame(app, surface, dir, "proxy-picker-search-filtered")?;
    // Escape first closes the search, then dismisses the picker.
    assert!(app.invoke_escape_dialog());
    slint::platform::update_timers_and_animations();
    assert!(app.get_proxy_picker_open() && app.get_search().is_empty());
    assert!(app.invoke_escape_dialog());
    slint::platform::update_timers_and_animations();
    assert!(!app.get_proxy_picker_open());
    assert_eq!(app.get_search(), "sidebar-saved");
    assert_eq!(app.get_page(), 0);
    app.invoke_open_proxy_picker("🙂 TAGSS".into());
    app.set_proxy_layout("列表".into());
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-picker-list-layout")?;
    app.set_dark(true);
    frame(app, surface, dir, "proxy-picker-dark-layout")?;
    surface.set_size(PhysicalSize::new(1000, 740));
    frame(app, surface, dir, "proxy-picker-resized-layout")?;
    assert!((app.get_proxy_width() - 360.0).abs() < 0.1);
    surface.set_size(PhysicalSize::new(380, 740));
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-picker-narrow")?;
    surface.set_size(PhysicalSize::new(1000, 740));
    crate::rebuild_proxy_view(app);
    frame(app, surface, dir, "proxy-picker-resized-layout")?;
    click(100.0, 168.0);
    slint::platform::update_timers_and_animations();
    assert!(!app.get_proxy_picker_open());
    assert_eq!(app.get_search(), "sidebar-saved");
    assert_eq!(app.get_page(), 0);
    app.set_dark(false);
    app.invoke_open_proxy_picker("🙂 TAGSS".into());
    frame(app, surface, dir, "proxy-picker-close-button-layout")?;
    click(962.0, 38.0);
    slint::platform::update_timers_and_animations();
    assert!(!app.get_proxy_picker_open());
    assert_eq!(app.get_search(), "sidebar-saved");
    app.invoke_open_proxy_picker("🙂 TAGSS".into());
    frame(app, surface, dir, "proxy-picker-before-navigation")?;
    app.set_page(12);
    app.set_search("resource-query".into());
    app.invoke_close_proxy_picker();
    assert_eq!(
        app.get_search(),
        "resource-query",
        "closing picker must not overwrite a different page query"
    );
    assert_eq!(app.get_proxy_page_query(), "sidebar-saved");
    app.set_page(0);

    Ok(())
}
/// dashboard.dart _DesktopDashboard: the summary cards of a window too short
/// for the tables and of two columns, and what larger text makes of both.
/// What the dashboard previews show: a running core behind a node.
fn dashboard_sample() -> crate::worker::Snapshot {
    use crate::{
        dashboard_cards::{ActiveProfile, Cards, Provider, Stats},
        ip_quality,
        probes::{self, Address, Quality},
        routed_probe::Phase,
        service_probe::{self as service, Check, Status},
        store::SubscriptionInfo,
        worker::Snapshot,
    };
    use std::collections::HashMap;
    let check = |status, delay, node: &str, region: &str, ip: &str| Check { node: node.into(), region: region.into(), ip: ip.into(), ..Check::plain(status, delay) };
    let checks = [
        ("google", check(Status::Available, 96, "香港 01", "", "")),
        ("github", check(Status::Available, 143, "香港 01", "", "")),
        ("youtube", check(Status::Available, 121, "香港 01", "HK", "")),
        ("openai", check(Status::UnsupportedRegion, 208, "香港 01", "HK", "203.0.113.7")),
    ];
    let address = Address { phase: Phase::Fresh, ip: "203.0.113.7".into(), country: "HK".into() };
    let order: Vec<String> = checks.iter().map(|c| c.0.to_string()).collect();
    let services = service::ordered(&order)
        .into_iter()
        .map(|target| {
            let check = checks.iter().find(|c| c.0 == target.id).map(|c| c.1.clone());
            probes::ServiceRow {
                target: target.id,
                label: target.label,
                icon: target.icon,
                enabled: target.id != "bilibili",
                phase: if check.is_some() { Phase::Fresh } else { Phase::Empty },
                address: if check.is_some() { address.clone() } else { Address::default() },
                check,
            }
        })
        .collect();
    let report = |source, vpn: Option<bool>, abuser: Option<bool>| ip_quality::Report { source, vpn, proxy: Some(false), tor: Some(false), abuser };
    let quality = ip_quality::IpQuality {
        ip: address.ip.clone(),
        kind: ip_quality::Kind::Hosting,
        reports: vec![
            report(ip_quality::Source::IpLocate, Some(true), Some(false)),
            report(ip_quality::Source::IpQuery, Some(false), None),
            report(ip_quality::Source::ProxyCheck, Some(false), Some(false)),
        ],
        organization: Some("Example Networks Limited".into()),
        asn: Some(64500),
    };
    let samples = |scale: f32| (0..60).map(|i| ((i as f32 / 5.0).sin() + 1.1) * scale * if i % 17 < 5 { 2.0 } else { 0.7 }).collect();
    Snapshot {
        connected: true,
        upload: "38.4 KB/s".into(),
        download: "2.7 MB/s".into(),
        upload_bars: samples(24_000.0),
        download_bars: samples(1_600_000.0),
        traffic_totals: [48 << 20, 3 << 30],
        traffic_peaks: [96 << 10, 6 << 20],
        app_memory: 42 << 20,
        core_memory: Some(crate::api::MemoryStats { rss: 61 << 20, heap_inuse: 24 << 20, heap_idle: 9 << 20, stack_inuse: 2 << 20, runtime_other: 6 << 20 }),
        probes: probes::View { outbound: address.clone(), services, qualities: HashMap::from([(address.ip.clone(), Quality::Known(quality))]) },
        cards: Cards {
            profile: Some(ActiveProfile {
                id: "1".into(),
                name: "示例订阅".into(),
                remote: true,
                updated: Some(crate::subscriptions::unix_now() - 1200),
                subscription: Some(SubscriptionInfo { upload: 6 << 30, download: 58 << 30, total: 200 << 30, expire: crate::subscriptions::unix_now() + 23 * 86_400 + 60 }),
                switchable: true,
                ..Default::default()
            }),
            stats: Some(Stats {
                groups: 12,
                proxies: 86,
                rules: 14_205,
                providers: vec![
                    Provider { id: "proxies:airport".into(), name: "airport".into(), proxies: true, vehicle: "HTTP".into(), count: 42, updated: "5 分钟前".into() },
                    Provider { id: "rules:ads".into(), name: "ads".into(), proxies: false, vehicle: "HTTP".into(), count: 12_000, updated: "3 小时前".into() },
                ],
            }),
            stats_failed: false,
        },
        ..Default::default()
    }
}

/// The dashboard's cards with a running core behind them.
fn dashboard_cards(app: &AppWindow) {
    crate::dashboard_cards::install(app, |_, _| {});
    crate::dashboard_cards::apply(app, &dashboard_sample());
    app.set_local_ip("192.168.1.23".into());
    app.set_proxy_port("7890".into());
    app.set_uptime("01:24:07".into());
}

/// The upper cards in both densities and both layouts, and their sheets.
/// The keyboard: Tab through whole pages, the arrows, Enter, a sheet, the
/// status deck and what a scrim covers.
pub fn render_focus(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::key_focus;
    use slint::platform::{Key, WindowEvent};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    crate::loading::install(&app);
    key_focus::install(&app);
    dashboard_cards(&app);
    let calls = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = calls.clone();
    app.on_action(move |action| sink.borrow_mut().push(action.into()));
    app.set_connected(true);
    app.set_needs_setup(false);
    app.set_mode("rule".into());
    surface.set_size(PhysicalSize::new(1176, 816));
    app.show()?;
    let shot = |name: &str| frame(&app, &surface, dir, name);
    let key = |key: Key| {
        let text: slint::SharedString = key.into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        app.window().dispatch_event(WindowEvent::KeyReleased { text });
    };
    let at = || key_focus::place(app.window()).expect("a focused control");
    let tab = || {
        assert!(key_focus::step(app.window(), true));
        slint::platform::update_timers_and_animations();
        at()
    };
    // Every page: Tab reaches each control once, in view, and comes round.
    for (name, page, size) in [
        ("dashboard", 0, (1176, 816)),
        ("dashboard-narrow", 0, (420, 760)),
        ("proxies", 1, (1176, 816)),
        ("profiles", 2, (1176, 816)),
        ("requests", 3, (1176, 816)),
        ("tools", 4, (1176, 816)),
        ("logs", 5, (1176, 816)),
        ("general", 6, (1176, 816)),
        ("theme", 7, (1176, 816)),
    ] {
        surface.set_size(PhysicalSize::new(size.0, size.1));
        app.set_page(page);
        shot(&format!("focus-{name}-none"))?;
        let mut stops = vec![tab()];
        shot(&format!("focus-{name}-first"))?;
        for _ in 0..300 {
            let spot = tab();
            assert!(spot.0 < size.0 as f32 && spot.1 < size.1 as f32 && spot.0 + spot.2 > 0.0 && spot.1 + spot.3 > 0.0, "{name}: {spot:?} is out of view");
            if key_focus::order(app.window()) == Some(0) { break; }
            stops.push(spot);
            if stops.len() % 7 == 0 { shot(&format!("focus-{name}-{}", stops.len()))?; }
        }
        println!("{name}: {} stops {:?}", stops.len(), stops);
        assert_eq!(key_focus::order(app.window()), Some(0), "{name} comes round");
        assert!(key_focus::step(app.window(), false));
        assert_eq!(key_focus::order(app.window()), Some(stops.len() - 1), "{name}: Shift+Tab goes back");
    }
    // The sidebar by arrow, then across to the page and back.
    surface.set_size(PhysicalSize::new(1176, 816));
    app.set_page(0);
    shot("focus-arrows")?;
    while key_focus::order(app.window()) != Some(0) { tab(); }
    key(Key::DownArrow);
    let first = at();
    key(Key::DownArrow);
    let second = at();
    assert!(second.1 > first.1 && second.0 == first.0, "{first:?} {second:?}");
    shot("focus-arrows-sidebar")?;
    key(Key::RightArrow);
    let page = at();
    assert!(page.0 >= 200.0, "{page:?}");
    shot("focus-arrows-page")?;
    key(Key::LeftArrow);
    assert!(at().0 < page.0);
    // Enter answers like a click.
    while at().0 > 200.0 { key(Key::LeftArrow); }
    let before = app.get_page();
    key(Key::DownArrow);
    key(Key::Return);
    shot("focus-enter")?;
    assert_ne!(app.get_page(), before, "Enter opens the page");
    // proxy_card_focus_test.dart: Tab walks card to card, right goes in to the
    // delay test, Enter runs it and left comes back out.
    {
        let tested = Rc::new(std::cell::RefCell::new(Vec::<(String, String)>::new()));
        let sink = tested.clone();
        app.on_test_node(move |group, node| sink.borrow_mut().push((group.into(), node.into())));
        let node = |name: &str, delay: &str| crate::NodeRow { name: name.into(), kind: "Trojan".into(), delay: delay.into(), ..Default::default() };
        let nodes = vec![node("香港 01", "86 ms"), node("日本 02", "未测速"), node("新加坡 03", "超时")];
        app.set_proxy_groups(slint::ModelRc::new(slint::VecModel::from(vec![crate::GroupRow {
            name: "Proxy".into(),
            kind: "Selector".into(),
            expanded: true,
            selectable: true,
            columns: 3,
            nodes: slint::ModelRc::new(slint::VecModel::from(nodes)),
            ..Default::default()
        }])));
        app.set_selected_group("Proxy".into());
        app.set_nodes(app.get_proxy_groups().row_data(0).unwrap().nodes);
        app.set_page(1);
        shot("focus-node")?;
        crate::rebuild_proxy_view(&app);
        shot("focus-node")?;
        let is_card = |spot: (f32, f32, f32, f32)| spot.2 > 150.0 && spot.3 > 70.0 && spot.3 < 140.0 && spot.0 >= 200.0;
        let mut card = tab();
        for _ in 0..40 {
            if is_card(card) { break; }
            card = tab();
        }
        assert!(is_card(card), "{card:?}");
        key(Key::RightArrow);
        let delay = at();
        assert!(delay.2 < 90.0 && delay.0 > card.0 && delay.0 + delay.2 < card.0 + card.2 && delay.1 > card.1, "{delay:?} in {card:?}");
        shot("focus-node-delay")?;
        key(Key::Return);
        assert_eq!(*tested.borrow(), [("Proxy".to_string(), "香港 01".to_string())]);
        key(Key::LeftArrow);
        assert_eq!(at(), card);
        key(Key::RightArrow);
        let next = tab();
        assert!(is_card(next) && next.0 > card.0, "{next:?}");
        key(Key::RightArrow);
        shot("focus-node-untested")?;
        assert!(key_focus::step(app.window(), false));
        assert_eq!(at(), next);
    }
    // profiles.dart: right goes into a card's "⋯", Enter opens its menu, and
    // the menu key and Shift+F10 open it from the card itself.
    {
        let profile = |id: &str, name: &str, active| crate::ProfileRow {
            id: id.into(), name: name.into(), subtitle: "https://example.invalid/sub".into(), remote: true, active, last: "刚刚".into(), ..Default::default()
        };
        app.set_profiles(slint::ModelRc::new(slint::VecModel::from(vec![profile("a", "配置 A", true), profile("b", "配置 B", false)])));
        app.set_page(2);
        shot("focus-profile")?;
        let is_card = |spot: (f32, f32, f32, f32)| spot.3 == 64.0 && spot.0 >= 200.0 && spot.2 > 200.0;
        let mut card = tab();
        for _ in 0..40 {
            if is_card(card) { break; }
            card = tab();
        }
        assert!(is_card(card), "{card:?}");
        shot("focus-profile-card")?;
        let open = || key_focus::popup(app.window());
        assert!(!open());
        key(Key::RightArrow);
        let more = at();
        assert!(more.2 == 32.0 && more.0 > card.0 && more.0 + more.2 <= card.0 + card.2, "{more:?} in {card:?}");
        shot("focus-profile-more")?;
        key(Key::Return);
        shot("focus-profile-menu")?;
        assert!(open(), "Enter opens the menu");
        for _ in 0..4 { key(Key::DownArrow); }
        shot("focus-profile-menu-row")?;
        key(Key::Return);
        shot("focus-profile-submenu")?;
        assert!(open(), "the submenu keeps the menu open");
        key(Key::DownArrow);
        key(Key::DownArrow);
        shot("focus-profile-submenu-row")?;
        key(Key::Escape);
        shot("focus-profile-closed")?;
        assert!(!open());
        assert_eq!(at(), more, "the focus returns");
        key(Key::LeftArrow);
        assert_eq!(at(), card);
        let next = tab();
        assert!(is_card(next) && next.0 > card.0, "Tab goes card to card: {next:?}");
        key(Key::Menu);
        shot("focus-profile-menu-key")?;
        assert!(open(), "the menu key opens the menu");
        key(Key::Escape);
        assert_eq!(at(), next);
        let shift: slint::SharedString = Key::Shift.into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: shift.clone() });
        key(Key::F10);
        app.window().dispatch_event(WindowEvent::KeyReleased { text: shift });
        assert!(open(), "Shift+F10 opens the menu");
        key(Key::Escape);
        assert!(!open());
        surface.set_size(PhysicalSize::new(420, 760));
        app.set_dark(true);
        shot("focus-profile-narrow-dark")?;
        app.set_dark(false);
        surface.set_size(PhysicalSize::new(1176, 816));
    }
    // Prism ContextMenuRegion: the menu key opens what a right click does, the
    // arrows walk its rows and Escape gives the focus back.
    {
        use slint::{ModelRc, VecModel};
        // Walks to the first control that opens a menu, among those of the page.
        let menu_key = |name: &str, page: i32| -> Result<(), Box<dyn std::error::Error>> {
            app.set_page(page);
            shot(&format!("focus-menu-{name}"))?;
            let mut from = tab();
            for _ in 0..60 {
                if from.0 >= 200.0 {
                    key(Key::Menu);
                    if key_focus::popup(app.window()) { break; }
                }
                from = tab();
            }
            assert!(key_focus::popup(app.window()), "{name}: the menu key opens the menu");
            key(Key::DownArrow);
            shot(&format!("focus-menu-{name}-open"))?;
            assert_ne!(at(), from, "{name}: down reaches a row");
            key(Key::Escape);
            assert!(!key_focus::popup(app.window()), "{name}: Escape closes");
            assert_eq!(at(), from, "{name}: the focus returns");
            Ok(())
        };
        menu_key("node", 1)?;
        app.set_conn_rows(ModelRc::new(VecModel::from((0..4).map(|n| crate::ConnRow {
            id: format!("c{n}").into(), title: format!("host-{n}.example").into(), letter: "H".into(), has_host: true, has_app: true, active: true, ..Default::default()
        }).collect::<Vec<_>>())));
        menu_key("connection", 3)?;
        app.set_log_rows(ModelRc::new(VecModel::from((0..4).map(|n| crate::LogDisplay {
            id: format!("{n}").into(), time: "12:00:00".into(), level: "info".into(), title: "日志".into(), message: format!("message {n}").into(), first: n == 0, last: n == 3, ..Default::default()
        }).collect::<Vec<_>>())));
        menu_key("log", 5)?;
        app.set_resource_rows(ModelRc::new(VecModel::from(resource_examples())));
        menu_key("resource", 12)?;
        app.set_ua_entries(ModelRc::new(VecModel::from(vec!["agent/1.0".into(), "agent/2.0".into()])));
        menu_key("user-agent", 25)?;
        let swatch = |key: &str, hex: &str, selected| crate::ThemeSwatch { key: key.into(), hex: hex.into(), fill: slint::Color::from_rgb_u8(80, 120, 200), selected, light_check: true };
        app.set_theme_colors(ModelRc::new(VecModel::from(vec![swatch("", "5078C8", true), swatch("a", "5078C8", false)])));
        menu_key("swatch", 8)?;
        // Where a right click starts selecting, the key does the same.
        app.set_hosts_rows(ModelRc::new(VecModel::from(vec![crate::HostsRow { index: 0, key: "host.example".into(), detail: "203.0.113.7".into(), ..Default::default() }])));
        let asked = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let sink = asked.clone();
        app.on_hosts(move |action, _, _| { sink.borrow_mut().push(action.into()); Default::default() });
        app.set_page(26);
        shot("focus-menu-hosts")?;
        for _ in 0..40 {
            tab();
            key(Key::Menu);
            if !asked.borrow().is_empty() { break; }
        }
        assert_eq!(*asked.borrow(), ["toggle"]);
        assert!(!key_focus::popup(app.window()));
    }
    // The status deck keeps the keys, and down goes on to the next card.
    app.set_page(0);
    app.set_live_preview(true);
    app.invoke_open_live_status();
    shot("focus-deck")?;
    assert!(key_focus::go(app.window(), None));
    shot("focus-deck-landed")?;
    let mut seen = Vec::new();
    for turn in 0..6 {
        key(Key::DownArrow);
        std::thread::sleep(std::time::Duration::from_millis(30));
        shot(&format!("focus-deck-{turn}"))?;
        let spot = at();
        // A card without a control of its own leaves the focus on the deck.
        assert!(spot.0 > 800.0 || spot == (0.0, 0.0, 1176.0, 816.0), "{spot:?} left the deck");
        seen.push(spot);
    }
    println!("deck: {seen:?}");
    assert!(app.invoke_escape_dialog());
    shot("focus-deck-closed")?;
    // Nothing behind the disclaimer can be reached.
    app.set_consent_open(true);
    shot("focus-consent")?;
    for _ in 0..12 {
        let spot = tab();
        assert!(spot.1 > 700.0, "{spot:?} is behind the disclaimer");
    }
    shot("focus-consent-button")?;
    app.set_consent_open(false);
    app.set_dark(true);
    app.set_page(4);
    shot("focus-dark")?;
    for _ in 0..12 { tab(); }
    shot("focus-dark")?;
    Ok(())
}
pub fn render_dashboard(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::{dashboard_cards as cards, ip_quality, probes::Quality, routed_probe::Phase, Dash};
    std::fs::create_dir_all(dir)?;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen { window: surface.clone(), started: Instant::now() }))?;
    let app = AppWindow::new()?;
    crate::i18n::install(&app);
    crate::update_ui::install(&app);
    crate::flags::install(&app);
    dashboard_cards(&app);
    let calls = Rc::new(std::cell::RefCell::new(Vec::<(String, Vec<String>)>::new()));
    let sink = calls.clone();
    cards::install(&app, move |action, args| sink.borrow_mut().push((action.into(), args)));
    let dash = app.global::<Dash>();
    app.set_connected(true);
    app.set_needs_setup(false);
    app.set_mode("rule".into());
    app.set_system_proxy(true);
    surface.set_size(PhysicalSize::new(1440, 960));
    app.show()?;
    frame(&app, &surface, dir, "dashboard-standard")?;
    for (name, width, height) in [("compact", 1176, 816), ("narrow-four", 1130, 816), ("two-columns", 1060, 1000)] {
        surface.set_size(PhysicalSize::new(width, height));
        frame(&app, &surface, dir, &format!("dashboard-{name}"))?;
    }
    surface.set_size(PhysicalSize::new(1440, 960));
    app.set_dark(true);
    frame(&app, &surface, dir, "dashboard-standard-dark")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(&app, &surface, dir, "dashboard-compact-dark")?;
    app.set_dark(false);
    // profiles.dart _ConfigStats (f00ba232): the outer counts at the edges.
    {
        let dash = app.global::<crate::Dash>();
        let present = dash.get_usage_present();
        dash.set_usage_present(false);
        dash.set_group_count("12".into());
        dash.set_proxy_count("1,234".into());
        dash.set_rule_count("8,765".into());
        frame(&app, &surface, dir, "dashboard-profile-stats")?;
        dash.set_usage_present(present);
    }
    // current_outbound_exit.dart (v0.9.7): the round flag at rest, then
    // turning on its globe to another country, and the unknown mark.
    frame(&app, &surface, dir, "dashboard-exit-flag")?;
    for (name, seconds) in [("rising", 0.12), ("edge", 0.24), ("over", 0.4), ("settling", 0.7)] {
        crate::exit_flag::preview_turn(&app, "hk", "jp", seconds);
        frame(&app, &surface, dir, &format!("dashboard-exit-turn-{name}"))?;
    }
    app.set_dark(true);
    crate::exit_flag::preview_turn(&app, "hk", "jp", 0.4);
    frame(&app, &surface, dir, "dashboard-exit-turn-dark")?;
    app.set_dark(false);
    crate::exit_flag::show(&app, crate::exit_flag::ExitFlag::Unknown);
    frame(&app, &surface, dir, "dashboard-exit-unknown")?;
    crate::exit_flag::show(&app, crate::exit_flag::ExitFlag::Country("hk".into()));
    surface.set_size(PhysicalSize::new(1440, 960));

    // memory_trend.dart: the memory card drawing its last readings in the
    // grid and the narrow list, before the first reading, in an edit and in
    // its settings sheet.
    let mut trend = dashboard_sample();
    trend.settings.dashboard_view.memory_trend = true;
    let mib = (1u64 << 20) as f64;
    let readings: Vec<f64> = (0..26).map(|i| (101.0 + 3.0 * (i as f64 * 0.5).sin() + i as f64 * 0.15) * mib).collect();
    let start = Instant::now();
    let mut history = crate::memory_trend::History::default();
    for (i, &reading) in readings.iter().enumerate() {
        history.record(start + std::time::Duration::from_secs(i as u64), Some(reading as u64));
    }
    trend.memory_plot = history.plot();
    trend.memory_current = *readings.last().unwrap() as u64;
    trend.memory_span = 74;
    cards::apply(&app, &trend);
    frame(&app, &surface, dir, "dashboard-memory-trend")?;
    let mut animator = crate::memory_trend::Animator::default();
    animator.sync(trend.memory_plot.as_ref(), start, false);
    history.record(start + std::time::Duration::from_secs(26), Some(116 << 20));
    let target = history.plot().unwrap();
    animator.sync(Some(&target), start, true);
    for ms in [100, 400, 560] {
        if let Some(current) = animator.tick(start + std::time::Duration::from_millis(ms), true) {
            cards::draw_trend(&app, Some(&current));
        }
        frame(&app, &surface, dir, &format!("dashboard-memory-slide-{ms}"))?;
    }
    assert_eq!(dash.get_trend_line(), target.draw().line);
    cards::apply(&app, &trend);
    app.set_dark(true);
    frame(&app, &surface, dir, "dashboard-memory-trend-dark")?;
    app.set_dark(false);
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(&app, &surface, dir, "dashboard-memory-trend-compact")?;
    let mut waiting = dashboard_sample();
    waiting.settings.dashboard_view.memory_trend = true;
    cards::apply(&app, &waiting);
    frame(&app, &surface, dir, "dashboard-memory-trend-empty")?;
    cards::apply(&app, &trend);
    surface.set_size(PhysicalSize::new(1440, 960));
    app.global::<crate::CardSort>().set_editing(true);
    frame(&app, &surface, dir, "dashboard-memory-editing")?;
    app.invoke_open_memory_settings();
    frame(&app, &surface, dir, "dashboard-memory-settings")?;
    app.invoke_escape_dialog();
    let names = ["currentOutbound", "memoryInfo", "networkSpeed"].map(String::from).to_vec();
    crate::dashboard_list::apply(&app, &crate::dashboard_list::Cards::read(&Some(names)));
    surface.set_size(PhysicalSize::new(560, 900));
    frame(&app, &surface, dir, "dashboard-memory-narrow-editing")?;
    app.invoke_open_memory_settings();
    frame(&app, &surface, dir, "dashboard-memory-narrow-settings")?;
    app.invoke_escape_dialog();
    app.global::<crate::CardSort>().set_editing(false);
    frame(&app, &surface, dir, "dashboard-memory-narrow")?;
    crate::dashboard_list::apply(&app, &crate::dashboard_list::Cards::default());
    cards::apply(&app, &dashboard_sample());
    surface.set_size(PhysicalSize::new(1440, 960));

    // status_card.dart: the bloom style stopped and running (light and dark),
    // the classic one, the run time in place of the exit address, and the
    // settings badge and sheet in both layouts.
    frame(&app, &surface, dir, "dashboard-status-bloom")?;
    app.set_dark(true);
    frame(&app, &surface, dir, "dashboard-status-bloom-dark")?;
    app.set_dark(false);
    app.set_connected(false);
    let mut stopped = dashboard_sample();
    stopped.connected = false;
    cards::apply(&app, &stopped);
    frame(&app, &surface, dir, "dashboard-status-bloom-stopped")?;
    app.set_connected(true);
    let mut classic = dashboard_sample();
    classic.settings.dashboard_view.status_classic = true;
    cards::apply(&app, &classic);
    frame(&app, &surface, dir, "dashboard-status-classic")?;
    let mut runtime = dashboard_sample();
    runtime.settings.dashboard_view.status_no_exit = true;
    cards::apply(&app, &runtime);
    frame(&app, &surface, dir, "dashboard-status-runtime")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(&app, &surface, dir, "dashboard-status-runtime-compact")?;
    surface.set_size(PhysicalSize::new(1440, 960));
    app.global::<crate::CardSort>().set_editing(true);
    frame(&app, &surface, dir, "dashboard-status-editing")?;
    app.invoke_open_status_settings();
    frame(&app, &surface, dir, "dashboard-status-settings")?;
    app.invoke_escape_dialog();
    cards::apply(&app, &dashboard_sample());
    surface.set_size(PhysicalSize::new(560, 900));
    frame(&app, &surface, dir, "dashboard-status-narrow-editing")?;
    app.invoke_open_status_settings();
    frame(&app, &surface, dir, "dashboard-status-narrow-settings")?;
    app.invoke_escape_dialog();
    app.global::<crate::CardSort>().set_editing(false);
    cards::apply(&app, &runtime);
    frame(&app, &surface, dir, "dashboard-status-narrow-runtime")?;
    cards::apply(&app, &dashboard_sample());
    surface.set_size(PhysicalSize::new(1440, 960));

    // Probing: nothing known yet, then a failure, a hidden address, no
    // subscription traffic and a nearly used one.
    let mut s = dashboard_sample();
    s.probes.outbound = crate::probes::Address { phase: Phase::Probing, ..Default::default() };
    s.probes.qualities.clear();
    for service in &mut s.probes.services {
        service.phase = Phase::Probing;
        service.check = None;
    }
    s.cards.stats = None;
    s.cards.profile.as_mut().unwrap().subscription = None;
    cards::apply(&app, &s);
    frame(&app, &surface, dir, "dashboard-probing")?;
    s.probes.outbound.phase = Phase::Failed;
    for service in &mut s.probes.services {
        service.phase = Phase::Failed;
    }
    s.settings.dashboard_view.disabled_services = crate::service_probe::TARGETS.iter().skip(2).map(|t| t.id.to_string()).collect();
    for service in &mut s.probes.services {
        service.enabled = service.target == "google" || service.target == "github";
    }
    s.cards.stats = dashboard_sample().cards.stats;
    s.general = serde_json::json!({"allow-lan": true});
    app.set_on_demand_suspended(true);
    cards::apply(&app, &s);
    frame(&app, &surface, dir, "dashboard-failed-suspended")?;
    app.set_on_demand_suspended(false);
    let mut s = dashboard_sample();
    s.settings.dashboard_view.hide_ip = true;
    s.cards.profile.as_mut().unwrap().subscription = Some(crate::store::SubscriptionInfo { upload: 1 << 30, download: 95 << 30, total: 100 << 30, expire: crate::subscriptions::unix_now() + 3 * 86_400 + 60 });
    cards::apply(&app, &s);
    frame(&app, &surface, dir, "dashboard-hidden-nearly-used")?;
    app.set_connected(false);
    app.set_local_ip("—".into());
    app.set_proxy_port("—".into());
    cards::apply(&app, &crate::worker::Snapshot::default());
    frame(&app, &surface, dir, "dashboard-stopped")?;
    app.set_connected(true);
    app.set_local_ip("192.168.1.23".into());
    app.set_proxy_port("7890".into());
    let mut s = dashboard_sample();
    s.probes.outbound.ip = "2001:db8:85a3:8d3:1319:8a2e:370:7348".into();
    cards::apply(&app, &s);
    frame(&app, &surface, dir, "dashboard-ipv6")?;

    // The sheets.
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    let s = dashboard_sample();
    surface.set_size(PhysicalSize::new(1176, 816));
    cards::apply(&app, &s);
    for dark in [false, true] {
        app.set_dark(dark);
        let tone = if dark { "dark" } else { "light" };
        for sheet in ["services", "manage", "memory", "profile"] {
            dash.invoke_open(sheet.into());
            cards::apply(&app, &s);
            frame(&app, &surface, dir, &format!("dashboard-sheet-{sheet}-{tone}"))?;
        }
        dash.invoke_open_ip("203.0.113.7".into(), "services".into());
        frame(&app, &surface, dir, &format!("dashboard-sheet-ip-loading-{tone}"))?;
        cards::apply(&app, &s);
        frame(&app, &surface, dir, &format!("dashboard-sheet-ip-{tone}"))?;
    }
    app.set_dark(false);
    let mut failed = dashboard_sample();
    failed.probes.qualities.insert("203.0.113.7".into(), Quality::Failed(vec![(ip_quality::Source::IdentMe, ip_quality::Failure::Timeout), (ip_quality::Source::IpApiCom, ip_quality::Failure::RateLimited)]));
    cards::apply(&app, &failed);
    frame(&app, &surface, dir, "dashboard-sheet-ip-failed")?;
    // Only ident.me answered: a type, but nothing to score.
    let mut unscored = dashboard_sample();
    unscored.probes.qualities.insert(
        "203.0.113.7".into(),
        Quality::Known(ip_quality::IpQuality {
            ip: "203.0.113.7".into(),
            kind: ip_quality::Kind::Business,
            reports: vec![ip_quality::Report { source: ip_quality::Source::IdentMe, vpn: None, proxy: None, tor: None, abuser: None }],
            organization: None,
            asn: None,
        }),
    );
    cards::apply(&app, &unscored);
    frame(&app, &surface, dir, "dashboard-sheet-ip-unscored")?;

    // ServiceManageView: a drag moves a row, a press turns it off.
    dash.invoke_open("manage".into());
    cards::apply(&app, &s);
    frame(&app, &surface, dir, "dashboard-sheet-manage-again")?;
    calls.borrow_mut().clear();
    let button = slint::platform::PointerEventButton::Left;
    let at = |y: f32| slint::LogicalPosition::new(900.0, y);
    app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: at(110.0) });
    app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position: at(110.0), button });
    for y in [130.0, 170.0, 215.0, 240.0] {
        app.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: at(y) });
    }
    frame(&app, &surface, dir, "dashboard-sheet-manage-dragged")?;
    app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position: at(240.0), button });
    assert_eq!(*calls.borrow(), [("dashboard-services".to_string(), vec!["move".to_string(), s.probes.services[0].target.to_string(), "2".to_string()])]);
    calls.borrow_mut().clear();
    click(900.0, 110.0);
    assert_eq!(calls.borrow()[0].1[0], "toggle");
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    frame(&app, &surface, dir, "dashboard-sheet-closed")?;
    assert_eq!(dash.get_sheet(), "");

    // Text at 120 % and English, whose words run longer.
    app.global::<crate::Appearance>().set_text_scale(1.2);
    frame(&app, &surface, dir, "dashboard-large-text")?;
    app.global::<crate::Appearance>().set_text_scale(1.0);
    for code in ["en", "ru"] {
        app.set_locale(code.into());
        crate::i18n::select(code);
        slint::select_bundled_translation(code).unwrap();
        let global = app.global::<crate::I18n>();
        global.set_revision(global.get_revision() + 1);
        for (page, width, height) in [("", 1176, 816), ("-wide", 1440, 960)] {
            surface.set_size(PhysicalSize::new(width, height));
            cards::apply(&app, &s);
            frame(&app, &surface, dir, &format!("dashboard-{code}{page}"))?;
        }
        for sheet in ["memory", "services"] {
            dash.invoke_open(sheet.into());
            frame(&app, &surface, dir, &format!("dashboard-sheet-{sheet}-{code}"))?;
        }
        app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    }
    // _StartToggle on its way to the cookie and back, then under a press.
    crate::motion::install(&app, true);
    crate::dashboard_list::install(&app, &crate::dashboard_list::Cards::default(), |_| {});
    surface.set_size(PhysicalSize::new(380, 420));
    let wait = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    for (name, on) in [("stop", false), ("start", true), ("back", false)] {
        dash.set_connected(on);
        PACE.set(if name == "stop" { 1 } else { 20 });
        for n in 0..8 {
            frame(&app, &surface, dir, &format!("toggle-{name}-{n}"))?;
            wait(20);
        }
        PACE.set(1);
    }
    dash.set_ip_checking(true);
    for n in 0..4 {
        wait(60);
        frame(&app, &surface, dir, &format!("toggle-spin-{n}"))?;
    }
    dash.set_ip_checking(false);
    Ok(())
}

fn dashboard_summaries(
    app: &AppWindow,
    surface: &MinimalSoftwareWindow,
    dir: &Path,
    groups: &[crate::SummaryGroup],
) -> Result<(), Box<dyn std::error::Error>> {
    let click = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        app.window().dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        app.window().dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    };
    let show = |groups: &[crate::SummaryGroup]| app.set_group_summary(ModelRc::new(VecModel::from(groups.to_vec())));
    let connected = app.get_connected();
    app.set_connected(true);
    show(groups);
    app.set_group_timeouts(3);
    surface.set_size(PhysicalSize::new(1400, 900));
    frame(app, surface, dir, "dashboard-standard")?;
    assert!(app.get_dashboard_tables());
    surface.set_size(PhysicalSize::new(1176, 660));
    frame(app, surface, dir, "dashboard-summary-short")?;
    assert_eq!(app.get_dashboard_columns(), 4);
    assert!(!app.get_dashboard_tables());
    let filters = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let seen = filters.clone();
    app.on_conn_event(move |kind, value, _| seen.borrow_mut().push(format!("{kind}:{value}")));
    for (x, page) in [(310.0, 3), (460.0, 3), (610.0, 16)] {
        click(x, 575.0);
        assert_eq!(app.get_page(), page, "a count opens its list");
        app.set_page(0);
        frame(app, surface, dir, "dashboard-summary-short")?;
    }
    assert_eq!(*filters.borrow(), ["entry:active", "entry:all"]);
    show(&groups[..3]);
    app.set_group_timeouts(0);
    app.set_dark(true);
    frame(app, surface, dir, "dashboard-summary-few-dark")?;
    app.set_dark(false);
    show(&[]);
    app.set_connected(false);
    frame(app, surface, dir, "dashboard-summary-empty")?;
    surface.set_size(PhysicalSize::new(1176, 816));
    frame(app, surface, dir, "dashboard-groups-empty")?;
    app.set_connected(true);
    show(groups);
    app.set_group_timeouts(3);
    surface.set_size(PhysicalSize::new(1000, 740));
    frame(app, surface, dir, "dashboard-two-columns")?;
    assert_eq!(app.get_dashboard_columns(), 2);
    assert!(!app.get_dashboard_tables());
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(600.0, 400.0),
        delta_x: 0.0,
        delta_y: -5000.0,
    });
    frame(app, surface, dir, "dashboard-two-columns-end")?;
    surface.set_size(PhysicalSize::new(380, 740));
    frame(app, surface, dir, "dashboard-narrow-end")?;
    app.global::<crate::Appearance>().set_text_scale(1.4);
    surface.set_size(PhysicalSize::new(1900, 1180));
    frame(app, surface, dir, "dashboard-scale-140")?;
    assert!(app.get_dashboard_tables());
    surface.set_size(PhysicalSize::new(2560, 1300));
    app.global::<crate::Appearance>().set_text_scale(1.0);
    frame(app, surface, dir, "dashboard-centred")?;
    app.set_connected(connected);
    app.set_page(0);
    Ok(())
}
fn write_bmp(path: &Path, pixels: &[Rgb8Pixel], width: u32, height: u32) -> std::io::Result<()> {
    let size = width * height * 4;
    let mut file = std::fs::File::create(path)?;
    file.write_all(b"BM")?;
    file.write_all(&(54 + size).to_le_bytes())?;
    file.write_all(&[0; 4])?;
    file.write_all(&54u32.to_le_bytes())?;
    file.write_all(&40u32.to_le_bytes())?;
    file.write_all(&width.to_le_bytes())?;
    file.write_all(&(-(height as i32)).to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&32u16.to_le_bytes())?;
    file.write_all(&[0; 24])?;
    let mut output = Vec::with_capacity(size as usize);
    for pixel in pixels {
        output.extend_from_slice(&[pixel.b, pixel.g, pixel.r, 255]);
    }
    file.write_all(&output)
}
