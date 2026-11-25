use super::*;
use chrono::NaiveDate;

fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, s).unwrap()
}

fn directory() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "flclash-mitm-tasks-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn cron_fields_read_as_cron_reads_them() {
    let daily = Cron::parse("0 8 * * *").unwrap();
    assert!(daily.matches(&at(2026, 11, 25, 8, 0, 0)));
    assert!(!daily.matches(&at(2026, 11, 25, 8, 0, 1)), "five fields run at second 0");
    assert!(!daily.matches(&at(2026, 11, 25, 8, 1, 0)));
    let steps = Cron::parse("*/15 9-17 * * mon-fri").unwrap();
    // 2026-11-25 is a Wednesday, 2026-11-29 a Sunday.
    assert!(steps.matches(&at(2026, 11, 25, 9, 45, 0)));
    assert!(!steps.matches(&at(2026, 11, 25, 9, 50, 0)));
    assert!(!steps.matches(&at(2026, 11, 29, 9, 45, 0)));
    let seconds = Cron::parse("*/10 * * * * *").unwrap();
    assert!(seconds.matches(&at(2026, 1, 1, 0, 0, 20)) && !seconds.matches(&at(2026, 1, 1, 0, 0, 25)));
    // Both day fields restricted: either one is enough; Sunday as 7.
    let either = Cron::parse("0 0 1 * 7").unwrap();
    assert!(either.matches(&at(2026, 12, 1, 0, 0, 0)) && either.matches(&at(2026, 11, 29, 0, 0, 0)));
    assert!(!either.matches(&at(2026, 11, 25, 0, 0, 0)));
    let months = Cron::parse("30 6 1,15 jan,jul ?").unwrap();
    assert!(months.matches(&at(2027, 7, 15, 6, 30, 0)) && !months.matches(&at(2027, 8, 15, 6, 30, 0)));
    for bad in ["* * * *", "60 * * * *", "* * * * 8", "a * * * *", "*/0 * * * *", "5-1 * * * *"] {
        assert!(Cron::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn task_names_follow_mitm_task_name() {
    assert_eq!(task_name("Daily = type=cron,cronexp=\"0 8 * * *\",script-path=a.js").as_deref(), Some("Daily"));
    assert_eq!(task_name("Net = type=event,event-name=network-changed,script-path=n.js").as_deref(), Some("Net"));
    assert_eq!(task_name("Req = type=http-request,pattern=^https://a,script-path=r.js"), None);
    assert_eq!(task_name("not a script"), None);
}

#[test]
fn task_lines_compile_into_the_rules() {
    let dir = directory();
    let rules = crate::mitm::MitmRules {
        script: vec![
            "Daily = type=cron,cronexp=\"0 8 * * *\",script-path=daily.js,timeout=30,argument=a=1".into(),
            "Net = type=event,event-name=network-changed,script-path=net.js".into(),
            "Panel = type=generic,script-path=panel.js".into(),
            "Bad = type=cron,cronexp=\"0 8 * *\",script-path=bad.js".into(),
            "Req = type=http-request,pattern=^https://a,script-path=r.js".into(),
        ],
        ..Default::default()
    };
    let compiled = crate::mitm::rewrite::Rules::compile(&rules, &dir);
    let tasks = compiled.tasks();
    assert_eq!(tasks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Daily", "Net", "Panel"]);
    assert_eq!(tasks[0].timeout, Duration::from_secs(30));
    assert_eq!(tasks[0].argument, "a=1");
    assert_eq!(tasks[0].path, dir.join("daily.js"));
    assert_eq!(tasks[1].trigger, Trigger::Event("network-changed".into()));
    assert_eq!(tasks[2].trigger, Trigger::Generic);
    assert_eq!(tasks[2].timeout, TASK_TIMEOUT);
}

#[test]
fn the_output_text_follows_run_output() {
    let text = |logs: &[&str], result: &str, error: &str| {
        output_text(&TaskOutput {
            logs: logs.iter().map(|s| s.to_string()).collect(),
            result: result.into(),
            error: error.into(),
        })
    };
    assert_eq!(text(&[], "", ""), "脚本已运行完毕，没有输出");
    assert_eq!(text(&[], "{}", ""), "脚本已运行完毕，没有输出");
    assert_eq!(text(&[], "\"\"", ""), "脚本已运行完毕，没有输出");
    assert_eq!(text(&["a", "b"], r#"{"title":"T","content":"C"}"#, ""), "T\nC\na\nb");
    assert_eq!(text(&[], r#""plain""#, "boom"), "boom\nplain");
    assert_eq!(text(&[], r#"{"x":1}"#, ""), r#"{"x":1}"#);
    assert_eq!(text(&[], "not json", ""), "not json");
}

#[test]
fn a_task_runs_without_a_request_and_gives_its_result() {
    let dir = directory();
    std::fs::write(
        dir.join("panel.js"),
        "console.log(typeof $request, $script.type, $argument, $event && $event.name);\
         $done({ title: 'Panel', content: 'ok' });",
    )
    .unwrap();
    let env = Arc::new(script::Env::new(dir.join("store.json"), None));
    let task = Task {
        name: "Panel".into(),
        trigger: Trigger::Event("network-changed".into()),
        timeout: Duration::from_secs(5),
        path: dir.join("panel.js"),
        argument: "x".into(),
    };
    let output = run(&env, &task, Some("network-changed"));
    assert_eq!(output.error, "");
    assert_eq!(output.logs, ["undefined event x network-changed"]);
    assert_eq!(output_text(&output), "Panel\nok\nundefined event x network-changed");
    let missing = Task { path: dir.join("none.js"), ..task };
    assert_eq!(run(&env, &missing, None).error, "无法读取脚本文件");
}

#[test]
fn the_scheduler_fires_cron_and_event_tasks() {
    let dir = directory();
    let script = "const n = Number($persistentStore.read() || 0) + 1; $persistentStore.write(String(n)); $done();";
    std::fs::write(dir.join("tick.js"), script).unwrap();
    std::fs::write(dir.join("event.js"), script).unwrap();
    let env = Arc::new(script::Env::new(dir.join("store.json"), None));
    let tasks = vec![
        Task {
            name: "Tick".into(),
            trigger: Trigger::Cron(Cron::parse("* * * * * *").unwrap()),
            timeout: Duration::from_secs(5),
            path: dir.join("tick.js"),
            argument: String::new(),
        },
        Task {
            name: "Started".into(),
            trigger: Trigger::Event("engine-started".into()),
            timeout: Duration::from_secs(5),
            path: dir.join("event.js"),
            argument: String::new(),
        },
    ];
    let scheduler = Scheduler::start(env, Arc::new(move || tasks.clone()));
    scheduler.event("engine-started");
    scheduler.event("profile-reloaded");
    std::thread::sleep(Duration::from_millis(2600));
    drop(scheduler);
    std::thread::sleep(Duration::from_millis(300));
    let values: BTreeMap<String, String> = serde_json::from_slice(&std::fs::read(dir.join("store.json")).unwrap()).unwrap();
    let ticks: u32 = values["Tick"].parse().unwrap();
    assert!((1..=4).contains(&ticks), "{ticks}");
    assert_eq!(values["Started"], "1");
}

use std::collections::BTreeMap;
