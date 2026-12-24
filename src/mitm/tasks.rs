//! Cron, event and generic scripts, which the core runs by name
//! (`mitm.runScript`): what a line is run by and how its output reads.
use super::MitmScriptOutput;

/// mitmTaskName: the name a cron, event or generic line runs by, its own name
/// or else its script file's name; `None` for any other line.
pub fn task_name(line: &str) -> Option<String> {
    let (name, kind, params) = super::module::script_entry(line.trim())?;
    if !matches!(kind.as_str(), "cron" | "event" | "generic") {
        return None;
    }
    let name = if name.is_empty() {
        let path = params.get("script-path").map(String::as_str).unwrap_or("");
        path.rsplit('/').next().unwrap_or("").to_string()
    } else {
        name
    };
    (!name.is_empty()).then_some(name)
}

/// _runOutput in views/config/mitm_modules.dart: the error, the result as
/// text, then the logs; the no-output text when all are empty.
pub fn output_text(output: &MitmScriptOutput) -> String {
    let mut parts = Vec::new();
    if !output.error.is_empty() {
        parts.push(output.error.clone());
    }
    if let Some(result) = result_text(&output.result) {
        parts.push(result);
    }
    parts.extend(output.logs.iter().cloned());
    if parts.is_empty() {
        "脚本已运行完毕，没有输出".into()
    } else {
        parts.join("\n")
    }
}

/// _resultText: a panel script's title and content, or the value as the
/// script gave it.
fn result_text(result: &str) -> Option<String> {
    if result.is_empty() {
        return None;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(result) else {
        return Some(result.to_string());
    };
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match &value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) if s.is_empty() => None,
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(map) if map.contains_key("title") => {
            let mut parts = vec![text(&map["title"])];
            if let Some(content) = map.get("content").filter(|c| !c.is_null()) {
                parts.push(text(content));
            }
            Some(parts.join("\n"))
        }
        serde_json::Value::Object(map) if map.is_empty() => None,
        _ => Some(result.to_string()),
    }
}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
