//! mitm.dart _MitmHostnameView on ListEditorPage: the user's hostnames as a
//! list to search, select and delete, add or edit one at a time, quick edit
//! as lines, and reorder (the first match decides). Each change is saved
//! with the `mitm-hostname` tool action.
use crate::AppWindow;
use slint::{ComponentHandle, SharedString};
use crate::mitm::reader::HostPage;
use std::cell::RefCell;
use std::collections::BTreeSet;

const LABEL: &str = "主机名";

#[derive(Default)]
struct Hosts {
    lines: Vec<String>,
    query: String,
    selected: BTreeSet<String>,
    read: std::sync::Arc<HostPage>,
}

thread_local! {
    static STATE: RefCell<Hosts> = RefCell::new(Hosts::default());
}

/// input_entries.dart parseListInput: lines, or comma-separated values,
/// with a YAML `- ` marker, a trailing comma and quotes taken off; repeats
/// keep the first.
pub fn parse_list(text: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let mut line = line.trim();
        if let Some(rest) = line.strip_prefix("- ") {
            line = rest.trim();
        }
        if let Some(rest) = line.strip_suffix(',') {
            line = rest.trim();
        }
        for raw in line.split([',', '，']) {
            let value = unquote(raw.trim());
            if !value.is_empty() && !entries.iter().any(|e| e == value) {
                entries.push(value.to_string());
            }
        }
    }
    entries
}

fn unquote(value: &str) -> &str {
    let first = value.chars().next();
    if value.len() >= 2 && matches!(first, Some('"' | '\'')) && value.ends_with(first.unwrap()) {
        value[1..value.len() - 1].trim()
    } else {
        value
    }
}

/// showListEntryDialog's validator: one value, not one already listed.
pub fn entry(text: &str, entries: &[String], current: Option<&str>) -> Result<String, String> {
    let parsed = parse_list(text);
    match parsed.as_slice() {
        [] => Err(format!("{LABEL}不能为空")),
        [value] if Some(value.as_str()) != current && entries.contains(value) => Err(format!("{LABEL}当前已存在")),
        [value] => Ok(value.clone()),
        _ => Err(format!("{LABEL}只能是一项")),
    }
}

/// search.dart SearchQuery: every whitespace-separated term, ignoring case.
pub fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|term| text.contains(term))
}

/// _moduleSections: each enabled module's name over its hosts.
fn module_rows(read: &HostPage, query: &str) -> Vec<crate::MitmHostRow> {
    let mut rows = Vec::new();
    for section in &read.sections {
        let row = |kind: &str, text: &str, issue: &str, excluded| crate::MitmHostRow {
            text: text.into(),
            index: -1,
            selected: false,
            issue: issue.into(),
            excluded,
            kind: kind.into(),
            module: section.title.as_str().into(),
        };
        let shown: Vec<_> = match &section.unread {
            Some(error) if query.trim().is_empty() => vec![row("unread", "无法读取此模块的主机名", error, false)],
            Some(_) => Vec::new(),
            None => section
                .rows
                .iter()
                .filter(|line| {
                    let excluded = if line.excluded { crate::i18n::t("排除").into_owned() } else { String::new() };
                    matches(query, &format!("{} {} {excluded}", line.text, line.issue.as_deref().unwrap_or_default()))
                })
                .map(|line| row("module", &line.text, line.issue.as_deref().unwrap_or_default(), line.excluded))
                .collect(),
        };
        if !shown.is_empty() {
            rows.push(row("section", &section.title, "", false));
            rows.extend(shown);
        }
    }
    rows
}

fn render(window: &AppWindow, hosts: &Hosts) {
    let mut rows: Vec<crate::MitmHostRow> = hosts
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| matches(&hosts.query, line))
        .map(|(index, line)| crate::MitmHostRow {
            text: line.as_str().into(),
            index: index as i32,
            selected: hosts.selected.contains(line),
            issue: hosts.read.issues.get(line).cloned().unwrap_or_default().into(),
            ..Default::default()
        })
        .collect();
    let sections = module_rows(&hosts.read, &hosts.query);
    // ListEditorPage.itemsTitle: the user's own only need a head beside others.
    if !rows.is_empty() && !sections.is_empty() {
        rows.insert(0, crate::MitmHostRow { kind: "title".into(), text: "自定义".into(), index: -1, ..Default::default() });
    }
    rows.extend(sections);
    // In place: the heads and rows differ in height, and a new model loses the scroll.
    window.set_mitm_host_rows(crate::ui_models::sync(&window.get_mitm_host_rows(), rows));
    window.set_mitm_host_selected(hosts.selected.len() as i32);
    window.set_mitm_host_count(hosts.lines.len() as i32);
}

/// The saved list, as the settings snapshot carries it; selections of lines
/// that are gone go with them.
pub fn set_lines(window: &AppWindow, lines: &[String]) {
    STATE.with(|state| {
        let mut hosts = state.borrow_mut();
        hosts.lines = lines.to_vec();
        let kept: BTreeSet<String> = hosts.selected.iter().filter(|s| lines.contains(s)).cloned().collect();
        hosts.selected = kept;
        render(window, &hosts);
    });
}

/// What the core and the enabled modules add to the page.
pub fn set_read(window: &AppWindow, read: &std::sync::Arc<HostPage>) {
    STATE.with(|state| {
        let mut hosts = state.borrow_mut();
        if !std::sync::Arc::ptr_eq(&hosts.read, read) {
            hosts.read = read.clone();
            render(window, &hosts);
        }
    });
}

impl Hosts {
    /// One event of the page: the error for a dialog to show, and the
    /// lines to save when they changed.
    fn apply(&mut self, kind: &str, a: &str, b: &str) -> (String, Option<String>) {
        let mut save = false;
        let mut result = String::new();
        let index = |s: &str| s.parse::<usize>().ok();
        match kind {
            "search" => self.query = a.to_string(),
            "toggle" => {
                if let Some(line) = index(a).and_then(|i| self.lines.get(i)).cloned() {
                    if !self.selected.remove(&line) {
                        self.selected.insert(line);
                    }
                }
            }
            // ListEditorPage._handleSelectAll over the visible lines.
            "select-all" => {
                let visible: BTreeSet<String> = self.lines.iter().filter(|l| matches(&self.query, l)).cloned().collect();
                self.selected = if visible.is_subset(&self.selected) { BTreeSet::new() } else { visible };
            }
            "clear" => self.selected.clear(),
            // The selected lines among those shown; hidden ones stay selected.
            "delete" => {
                let gone: BTreeSet<String> = self.selected.iter().filter(|l| matches(&self.query, l)).cloned().collect();
                self.lines.retain(|l| !gone.contains(l));
                save = true;
            }
            // The dialog sends its index (-1 when adding) first, then the value.
            "add" => match entry(b, &self.lines, None) {
                Ok(value) => {
                    self.lines.push(value);
                    save = true;
                }
                Err(error) => result = error,
            },
            "edit" => {
                if let Some(i) = index(a).filter(|i| *i < self.lines.len()) {
                    match entry(b, &self.lines, Some(&self.lines[i])) {
                        Ok(value) => {
                            let old = std::mem::replace(&mut self.lines[i], value.clone());
                            if self.selected.remove(&old) {
                                self.selected.insert(value);
                            }
                            save = true;
                        }
                        Err(error) => result = error,
                    }
                }
            }
            "quick" => {
                self.lines = parse_list(a);
                save = true;
            }
            "move" => {
                let len = self.lines.len();
                if let (Some(i), Some(j)) = (index(a).filter(|i| *i < len), index(b).filter(|j| *j < len)) {
                    let line = self.lines.remove(i);
                    self.lines.insert(j, line);
                    save = i != j;
                }
            }
            "text" => result = self.lines.join("\n"),
            _ => {}
        }
        let lines = &self.lines;
        self.selected.retain(|s| lines.contains(s));
        (result, save.then(|| self.lines.join("\n")))
    }
}

pub fn install(window: &AppWindow) {
    let weak = window.as_weak();
    window.on_mitm_host(move |kind, a, b| {
        let Some(window) = weak.upgrade() else { return SharedString::new() };
        let (result, save) = STATE.with(|state| {
            let mut hosts = state.borrow_mut();
            let out = hosts.apply(&kind, &a, &b);
            render(&window, &hosts);
            out
        });
        if let Some(text) = save {
            window.invoke_tool_action("mitm-hostname".into(), text.into(), "".into(), "".into(), "".into());
        }
        result.into()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_input_and_entries_follow_upstream() {
        assert_eq!(parse_list("- a.com,\n\"b.com\", c.com，a.com\n\n"), ["a.com", "b.com", "c.com"]);
        let list = vec!["a.com".to_string(), "b.com".to_string()];
        assert_eq!(entry("  ", &list, None), Err("主机名不能为空".into()));
        assert_eq!(entry("a.com", &list, None), Err("主机名当前已存在".into()));
        assert_eq!(entry("a.com", &list, Some("a.com")), Ok("a.com".into()));
        assert_eq!(entry("x.com, y.com", &list, None), Err("主机名只能是一项".into()));
        assert_eq!(entry("'-c.com'", &list, None), Ok("-c.com".into()));
        assert!(matches("API example", "api.example.com"));
        assert!(!matches("api other", "api.example.com"));
    }

    #[test]
    fn enabled_modules_list_their_hosts_below() {
        use crate::mitm::reader::{HostSection, Line};
        let line = |text: &str, issue: Option<&str>, excluded| Line { text: text.into(), issue: issue.map(Into::into), excluded, ..Default::default() };
        let read = HostPage {
            sections: vec![
                HostSection { title: "M".into(), rows: vec![line("a.test", None, false), line("b.test", None, true), line("bad host", Some("invalid"), false)], unread: None },
                HostSection { title: "N".into(), rows: vec![], unread: Some("why".into()) },
            ],
            ..Default::default()
        };
        let shown = |query: &str| module_rows(&read, query).iter().map(|r| format!("{}:{}", r.kind, r.text)).collect::<Vec<_>>();
        assert_eq!(shown(""), ["section:M", "module:a.test", "module:b.test", "module:bad host", "section:N", "unread:无法读取此模块的主机名"]);
        assert_eq!(shown("排除"), ["section:M", "module:b.test"]);
        assert_eq!(shown("INVALID"), ["section:M", "module:bad host"]);
        assert!(shown("nothing").is_empty());
    }

    #[test]
    fn the_page_edits_selects_and_saves_lines() {
        let mut hosts = Hosts { lines: vec!["a.com".into(), "-b.com".into(), "*.c.test".into()], ..Default::default() };
        assert_eq!(hosts.apply("add", "-1", "a.com"), ("主机名当前已存在".into(), None));
        assert_eq!(hosts.apply("add", "-1", "d.com").1.unwrap(), "a.com\n-b.com\n*.c.test\nd.com");
        assert_eq!(hosts.apply("move", "3", "2").1.unwrap(), "a.com\n-b.com\nd.com\n*.c.test");
        assert_eq!(hosts.apply("move", "0", "0").1, None);
        hosts.apply("search", "com", "");
        hosts.apply("toggle", "0", "");
        hosts.apply("toggle", "3", "");
        assert_eq!(hosts.selected.len(), 2);
        // Only the shown selection goes; *.c.test stays selected.
        assert_eq!(hosts.apply("delete", "", "").1.unwrap(), "-b.com\nd.com\n*.c.test");
        assert_eq!(hosts.selected.iter().collect::<Vec<_>>(), ["*.c.test"]);
        hosts.apply("search", "", "");
        hosts.apply("select-all", "", "");
        assert_eq!(hosts.selected.len(), 3);
        hosts.apply("select-all", "", "");
        assert!(hosts.selected.is_empty());
        assert_eq!(hosts.apply("edit", "1", "-b.com").0, "主机名当前已存在");
        assert_eq!(hosts.apply("edit", "1", "e.com").1.unwrap(), "-b.com\ne.com\n*.c.test");
        hosts.apply("toggle", "2", "");
        assert_eq!(hosts.apply("quick", "x.com\ny.com", "").1.unwrap(), "x.com\ny.com");
        assert!(hosts.selected.is_empty());
    }
}
