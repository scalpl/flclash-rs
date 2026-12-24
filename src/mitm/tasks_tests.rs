use super::*;

#[test]
fn task_names_follow_mitm_task_name() {
    assert_eq!(task_name("Daily = type=cron,cronexp=\"0 8 * * *\",script-path=a.js").as_deref(), Some("Daily"));
    assert_eq!(task_name("Net = type=event,event-name=network-changed,script-path=n.js").as_deref(), Some("Net"));
    assert_eq!(task_name("Req = type=http-request,pattern=^https://a,script-path=r.js"), None);
    assert_eq!(task_name("not a script"), None);
}

#[test]
fn the_output_text_follows_run_output() {
    let text = |logs: &[&str], result: &str, error: &str| {
        output_text(&MitmScriptOutput {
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
