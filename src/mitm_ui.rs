//! Adapt module and frozen body state to Slint; network work stays in the worker.
use crate::mitm::{
    manager::View,
    module::{ArgumentType, SkipReason},
    MitmList,
};
use crate::{AppWindow, ModuleArgumentRow, ModuleGroup, ModuleLine, ModuleNetworkRow, ModuleResourceRow, ModuleRow};
use slint::{Model, ModelRc, VecModel};

/// Runtime stop clears the selected ID: close its sheet and body return route.
pub fn detail_session(window: &AppWindow, next_id: &str) {
    if next_id.is_empty() && !window.get_mitm_detail_id().is_empty() {
        window.invoke_mitm_detail_close();
        window.set_http_pick("".into());
    }
}

/// Summary identity and menu capabilities stay tied to the same captured row.
pub fn exchange_row(summary: &crate::mitm::MitmExchangeSummary) -> crate::MitmRow {
    let view = crate::mitm::list::Item::from_summary(summary);
    let menu = crate::mitm::exchange_rule::Menu::for_summary(summary);
    crate::MitmRow {
        id: summary.id.to_string().into(),
        title: view.title.into(), subtitle: view.outcome.into(), tail: view.elapsed.into(),
        failed: view.failed, url: menu.url.into(),
        can_response: menu.response, can_body: menu.body, can_map_local: menu.map_local,
    }
}

/// Standard Slint ListView model: share the captured buffer and format rows on
/// demand, rather than allocating a string for every byte of a large body.
struct HexRows {
    bytes: std::sync::Arc<[u8]>,
    columns: usize,
    tracker: slint::ModelNotify,
}
impl Model for HexRows {
    type Data = slint::SharedString;
    fn row_count(&self) -> usize {
        self.bytes.len().div_ceil(self.columns)
    }
    fn row_data(&self, row: usize) -> Option<Self::Data> {
        (row < self.row_count()).then(|| {
            crate::mitm::body::hex_line(&self.bytes, row * self.columns, self.columns).into()
        })
    }
    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        &self.tracker
    }
}
pub fn body(window: &AppWindow, view: Option<&crate::mitm::hex::View>) {
    let bytes = view.map(|v| v.bytes.clone()).unwrap_or_default();
    let rows = |columns| {
        ModelRc::new(HexRows {
            bytes: bytes.clone(),
            columns,
            tracker: Default::default(),
        })
    };
    window.set_mitm_body_rows4(rows(4));
    window.set_mitm_body_rows8(rows(8));
    window.set_mitm_body_rows12(rows(12));
    window.set_mitm_body_rows16(rows(16));
    window.set_mitm_body_count(bytes.len().to_string().into());
    window.set_mitm_body_line16(crate::mitm::body::hex_line_length(bytes.len(), 16) as i32);
    window.set_mitm_body_line12(crate::mitm::body::hex_line_length(bytes.len(), 12) as i32);
    window.set_mitm_body_line8(crate::mitm::body::hex_line_length(bytes.len(), 8) as i32);
    window.set_mitm_body_sequence(
        view.map(|v| v.sequence.to_string())
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_body_title(
        view.map(|v| v.title.as_str())
            .unwrap_or("正文已清理")
            .into(),
    );
    window.set_mitm_body_footer(view.map(|v| v.footer.as_str()).unwrap_or_default().into());
    let kind = view
        .map(|v| match v.kind {
            crate::mitm::body::Kind::Binary => 0,
            crate::mitm::body::Kind::Text => 1,
            crate::mitm::body::Kind::Image => 2,
        })
        .unwrap_or(0);
    window.set_mitm_body_kind(kind);
    window.set_mitm_body_mode(if view.is_some_and(|v| v.show_content) {
        kind
    } else {
        0
    });
    window.set_mitm_body_text(view.map(|v| v.text.as_ref()).unwrap_or_default().into());
    window.set_mitm_body_language(
        view.and_then(|v| v.language)
            .map(|language| match language {
                crate::mitm::body::Language::Text => "普通文本",
                crate::mitm::body::Language::Json => "JSON",
                crate::mitm::body::Language::JavaScript => "JavaScript",
                crate::mitm::body::Language::Xml => "XML",
            })
            .unwrap_or("")
            .into(),
    );
    let preview = view.and_then(|v| v.image.as_ref());
    window.set_mitm_body_image_valid(preview.is_some());
    window.set_mitm_body_image_height(preview.map(|image| image.height as i32).unwrap_or(0));
    window.set_mitm_body_image_width(preview.map(|image| image.width as i32).unwrap_or(0));
    window.set_mitm_body_image(
        preview
            .map(|image| {
                slint::Image::from_rgba8(
                    slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        &image.rgba,
                        image.width,
                        image.height,
                    ),
                )
            })
            .unwrap_or_default(),
    );
    window.invoke_mitm_find_reset();
}

#[cfg(test)]
mod hex_tests {
    use super::*;
    #[test]
    fn every_captured_byte_including_last_row_is_available_at_all_column_widths() {
        let bytes: std::sync::Arc<[u8]> = (0..=255).cycle().take(4099).collect::<Vec<u8>>().into();
        for columns in [4, 8, 12, 16] {
            let rows = HexRows {
                bytes: bytes.clone(),
                columns,
                tracker: Default::default(),
            };
            assert_eq!(rows.row_count(), 4099usize.div_ceil(columns));
            let last = rows.row_count() - 1;
            assert_eq!(
                rows.row_data(last).unwrap().as_str(),
                crate::mitm::body::hex_line(&bytes, last * columns, columns)
            );
            assert!(rows.row_data(rows.row_count()).is_none());
        }
    }
}
fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}
/// _lineRow / _ruleRow: how a line is laid out, or as written, in up to three
/// lines, when the core gave no view of it.
fn line_row(text: &str, parts: Option<&crate::mitm::line_view::Parts>) -> ModuleLine {
    let Some(parts) = parts else {
        return ModuleLine { primary: text.into(), code: true, wrap_lines: 3, ..Default::default() };
    };
    ModuleLine {
        primary: parts.primary.as_str().into(),
        code: parts.code,
        wrap_lines: if parts.literal { 1 } else { 2 },
        details: model(parts.details.iter().map(|d| d.as_str().into()).collect()),
        tag: parts.tag.as_str().into(),
        tone: parts.tone.key().into(),
        literal: parts.literal,
        ..Default::default()
    }
}
pub fn accept(window: &AppWindow, view: &View) {
    if view.editor.is_some() && window.get_page() == 19 {
        window.set_page(20);
        window.invoke_navigate(20);
    }
    window.set_mitm_module_rows(crate::ui_models::sync(
        &window.get_mitm_module_rows(),
        view.modules
            .iter()
            .map(|m| ModuleRow {
                id: m.id.to_string().into(),
                name: m.name.clone().into(),
                subtitle: if m.url.is_some() { "远程" } else { "本地" }.into(),
                enabled: m.enabled,
                remote: m.url.is_some(),
                updating: view.updating.contains(&m.id),
            })
            .collect(),
    ));
    window.set_mitm_local_module_rows(crate::ui_models::sync(
        &window.get_mitm_local_module_rows(),
        window
            .get_mitm_module_rows()
            .iter()
            .filter(|r| !r.remote)
            .collect(),
    ));
    window.set_mitm_module_busy(view.editor_saving);
    window.set_mitm_module_note(view.note.clone().into());
    window.set_mitm_module_selected(
        view.selected
            .as_ref()
            .map(|m| m.id.to_string())
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_module_name(
        view.selected
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_module_description(
        view.selected
            .as_ref()
            .map(|m| m.description.clone())
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_module_enabled(view.selected.as_ref().is_some_and(|m| m.enabled));
    window.set_mitm_module_remote(view.selected.as_ref().is_some_and(|m| m.url.is_some()));
    window.set_mitm_module_updating(
        view.selected
            .as_ref()
            .is_some_and(|m| view.updating.contains(&m.id)),
    );
    window.set_mitm_module_source(
        view.selected
            .as_ref()
            .map(|m| m.url.clone().unwrap_or("本地".into()))
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_module_updated(
        view.selected
            .as_ref()
            .map(|m| {
                chrono::DateTime::parse_from_rfc3339(&m.last_update_time)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_else(|_| m.last_update_time.clone())
            })
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_module_system_tip(
        view.selected
            .as_ref()
            .and_then(|m| m.system.as_ref())
            .filter(|s| !s.to_ascii_lowercase().contains("windows"))
            .map(|s| format!("此模块面向 {s} 编写，仍可尝试应用。"))
            .into_iter()
            // _aboutFooter: mitmModuleRequirementTip.
            .chain(
                view.content
                    .as_ref()
                    .filter(|c| c.requirement_met != Some(true))
                    .and_then(|c| c.requirement.as_ref())
                    .map(|r| format!("模块要求 {r}，本设备不满足，可能无法按预期工作。")),
            )
            .collect::<Vec<_>>()
            .join("\n\n")
            .into(),
    );
    window.set_mitm_module_read_error(view.read_error.as_str().into());
    window.set_mitm_module_resources(model(
        view.status
            .resources
            .iter()
            .map(|r| ModuleResourceRow { url: r.url.as_str().into(), state: r.state.as_str().into(), failed: r.failed, fetching: r.fetching })
            .collect(),
    ));
    window.set_mitm_module_attachments(model(
        view.selected
            .as_ref()
            .map(|m| m.attachments().into_keys().map(Into::into).collect())
            .unwrap_or_default(),
    ));
    let mut groups = Vec::new();
    let mut arguments = Vec::new();
    let mut footer = Vec::new();
    if let (Some(module), Some(content)) = (&view.selected, &view.content) {
        for item in &content.arguments {
            let value = module
                .arguments
                .get(&item.name)
                .unwrap_or(&item.default_value);
            let mut options = item.options.clone();
            if item.kind == ArgumentType::Select && !options.contains(value) {
                options.insert(0, value.clone());
            }
            arguments.push(ModuleArgumentRow {
                name: item.name.clone().into(),
                label: item.label.as_ref().unwrap_or(&item.name).clone().into(),
                value: value.clone().into(),
                kind: match item.kind {
                    ArgumentType::Input => "input",
                    ArgumentType::Select => "select",
                    ArgumentType::Toggle => "toggle",
                }
                .into(),
                options: model(options.into_iter().map(Into::into).collect()),
            });
            if let Some(description) = &item.description {
                footer.push(format!(
                    "{}：{description}",
                    item.label.as_ref().unwrap_or(&item.name)
                ));
            }
        }
        if let Some(description) = &content.arguments_description {
            footer.insert(0, description.clone());
        }
        // mitm_modules.dart: the lists in MitmList's order, only those with
        // lines, then the routing rules and the ignored lines.
        let plain = |lines: &[String]| {
            model(lines.iter().map(|text| ModuleLine { text: text.as_str().into(), ..line_row(text, None) }).collect())
        };
        // mitmRunScriptItem / MitmTaskRunning: a cron, event or generic line
        // of an enabled module runs now while decryption is on, one at a time.
        let scripts = |lines: &[String]| {
            model(
                lines
                    .iter()
                    .map(|text| {
                        let task = crate::mitm::tasks::task_name(text).unwrap_or_default();
                        let running = !task.is_empty() && view.running_tasks.contains(&task);
                        ModuleLine {
                            text: text.as_str().into(),
                            runnable: !task.is_empty() && module.enabled && view.tasks_available,
                            running,
                            task: task.into(),
                            ..line_row(text, None)
                        }
                    })
                    .collect(),
            )
        };
        // _rulesSection: what the core read, each line with why it skips it.
        if let Some(core) = &content.core {
            for (key, lines) in &core.lists {
                let rows = lines
                    .iter()
                    .map(|line| {
                        let task = line.task.clone().unwrap_or_default();
                        let running = !task.is_empty() && view.running_tasks.contains(&task);
                        ModuleLine {
                            text: line.text.as_str().into(),
                            issue: line.issue.clone().unwrap_or_default().into(),
                            runnable: !task.is_empty() && module.enabled && view.tasks_available,
                            running,
                            task: task.into(),
                            ..line_row(&line.text, line.parts.as_ref())
                        }
                    })
                    .collect();
                let note = if key == "client-source-address" { "开启 TUN 时，需包含 TUN 地址才能解密本机应用。" } else { "" };
                groups.push(ModuleGroup {
                    label: crate::mitm::reader::label(key).into(),
                    note: note.into(),
                    invalid: lines.iter().filter(|l| l.issue.is_some()).count() as i32,
                    notes: false,
                    lines: model(rows),
                });
            }
            if !content.rules.is_empty() {
                // mitmRuleLine: a rule the core left out names why.
                let refused = |i: usize| core.rule_lines.get(i).and_then(|line| view.status.refused.iter().find(|(l, _)| l == line)).map(|(_, why)| why.as_str());
                groups.push(ModuleGroup {
                    label: "分流规则".into(),
                    note: "".into(),
                    invalid: (0..content.rules.len()).filter(|i| refused(*i).is_some()).count() as i32,
                    notes: false,
                    lines: model(
                        content
                            .rules
                            .iter()
                            .enumerate()
                            .map(|(i, rule)| ModuleLine { text: rule.as_str().into(), issue: refused(i).unwrap_or_default().into(), ..line_row(rule, core.rule_parts.get(i).and_then(Option::as_ref)) })
                            .collect(),
                    ),
                });
            }
            if !core.ignored.is_empty() {
                groups.push(ModuleGroup {
                    label: "忽略的行".into(),
                    note: "".into(),
                    invalid: 0,
                    notes: true,
                    lines: model(core.ignored.iter().map(|(text, why)| ModuleLine { text: text.as_str().into(), issue: why.as_str().into(), ..line_row(text, None) }).collect()),
                });
            }
        }
        let own: &[MitmList] = if content.core.is_some() { &[] } else { &MitmList::ALL };
        for &list in own {
            if list == MitmList::Script {
                // mitmClientSourceTunTip under the client addresses.
                for (label, note, lines) in [
                    ("客户端地址", "开启 TUN 时，本机应用的来源是 TUN 地址；列表不包含它时，本机应用的流量不会被解密。", &content.client_source_address),
                    ("不校验证书的主机", "", &content.skip_verify_hostname),
                ] {
                    if !lines.is_empty() {
                        groups.push(ModuleGroup { label: label.into(), note: note.into(), lines: plain(lines), ..Default::default() });
                    }
                }
            }
            let mut lines = if list == MitmList::Hostname {
                content.inserted_hostname.clone()
            } else {
                Vec::new()
            };
            lines.extend(content.mitm.lines(list).iter().cloned());
            if !lines.is_empty() {
                let lines = if list == MitmList::Script { scripts(&lines) } else { plain(&lines) };
                groups.push(ModuleGroup { label: list.label().into(), note: "".into(), lines, ..Default::default() });
            }
        }
        if content.core.is_none() && !content.rules.is_empty() {
            groups.push(ModuleGroup { label: "分流规则".into(), note: "".into(), lines: plain(&content.rules), ..Default::default() });
        }
        if !content.skipped.is_empty() {
            groups.push(ModuleGroup {
                label: "忽略的行".into(),
                note: "".into(),
                notes: true,
                invalid: 0,
                lines: model(
                    content
                        .skipped
                        .iter()
                        .map(|s| ModuleLine {
                            text: s.line.clone().into(),
                            issue: skip_text(&s.reason, &s.section).into(),
                            ..line_row(&s.line, None)
                        })
                        .collect(),
                ),
            });
        }
    }
    window.set_mitm_module_arguments(model(arguments));
    window.set_mitm_module_groups(model(groups));
    window.set_mitm_module_network(model(
        view.network
            .iter()
            .map(|(title, value)| ModuleNetworkRow { title: title.as_str().into(), value: value.as_str().into() })
            .collect(),
    ));
    window.set_mitm_module_arguments_footer(footer.join("\n").into());
    // mitmModuleRulesDesc, and mitmRequestRulesDesc for request rules.
    let mut rules_footer = String::from("先于配置自身的规则匹配。");
    if view.content.as_ref().is_some_and(|c| c.request_rules > 0) {
        rules_footer.push('\n');
        rules_footer.push_str("URL-REGEX 和 USER-AGENT 规则改作 URL 重写，HTTPS 只对主机名中的主机生效。");
    }
    window.set_mitm_module_rules_footer(if view.content.is_some() { rules_footer.into() } else { "".into() });
    window.set_mitm_module_saved(view.saved as i32);
    if let Some((sequence, title, text)) = &view.task_output {
        if window.get_mitm_module_run_sequence() != *sequence as i32 {
            window.set_mitm_module_run_title(title.as_str().into());
            window.set_mitm_module_run_output(text.as_str().into());
            window.set_mitm_module_run_sequence(*sequence as i32);
        }
    }
    if let Some(editor) = &view.editor {
        window.set_mitm_module_editor_modified(editor.modified);
        if window.get_mitm_module_editor_sequence() != editor.sequence as i32 {
            window.set_mitm_module_editor_id(editor.id.clone().into());
            window.set_mitm_module_editor_title(editor.title.clone().into());
            window.set_mitm_module_editor_source(editor.text.as_str().into());
            window.set_mitm_module_editor_sequence(editor.sequence as i32);
        }
    } else {
        window.set_mitm_module_editor_sequence(0);
    }
    window.set_mitm_module_consent_id(
        view.consent
            .as_ref()
            .map(|c| c.id.to_string())
            .unwrap_or_default()
            .into(),
    );
    window.set_mitm_module_consent_name(
        view.consent.as_ref().map(|c| c.name.clone()).unwrap_or_default().into(),
    );
    window.set_mitm_module_consent_title(
        view.consent.as_ref().map(|c| c.title.clone()).unwrap_or_default().into(),
    );
    window.set_mitm_module_consent_emphasis(
        view.consent.as_ref().map(|c| c.emphasis.clone()).unwrap_or_default().into(),
    );
    window.set_mitm_module_consent_message(
        view.consent.as_ref().map(|c| c.message.clone()).unwrap_or_default().into(),
    );
    window.set_mitm_module_consent_sequence(
        view.consent
            .as_ref()
            .map(|c| c.sequence.to_string())
            .unwrap_or_default()
            .into(),
    );
}
fn skip_text(reason: &SkipReason, section: &str) -> String {
    match reason {
        SkipReason::Section => format!("未使用的节：{section}"),
        SkipReason::SkipVerifyAll => "不会对全部主机关闭证书校验".into(),
        SkipReason::FinalRule => "模块的规则排在最前面，兜底规则会盖住后面的所有规则".into(),
        SkipReason::DeviceRule => "这类规则依赖 FlClash 读不到的设备或网络信息".into(),
        SkipReason::Requirement => "这一行的使用条件在本设备上不满足".into(),
        SkipReason::Setting => "未使用的设置".into(),
        SkipReason::ScriptType => "不支持此脚本类型".into(),
        SkipReason::Event => "不支持此事件".into(),
        SkipReason::Disabled => "已被参数关闭".into(),
        SkipReason::Rule => "无法转换为内核规则".into(),
        SkipReason::Policy => "URL-REGEX 和 USER-AGENT 规则只能用 REJECT 类策略".into(),
        SkipReason::Conditional => "不支持条件重写".into(),
        SkipReason::RelativeData => "缺少本地附件".into(),
        SkipReason::NotDownloaded => "资源尚未下载".into(),
        SkipReason::Unreadable => "无法解析此行".into(),
    }
}
