use crate::{
    configuration::{Resources, Rule},
    store::Profile,
    ui_models, AppWindow, ConfigurationExitOption, ConfigurationExitRow, ConfigurationFilterRow, ConfigurationRuleRow, ConfigurationScriptRow,
};
use slint::{ModelRc, SharedString, VecModel};
use std::rc::Rc;
pub fn accept(
    w: &AppWindow,
    profile: Option<&Profile>,
    resources: &Resources,
    targets: Vec<String>,
    updating: &[String],
) {
    w.set_configuration_custom(profile.is_some_and(|p| p.custom));
    w.set_configuration_profile_id(profile.map(|p| p.id.as_str()).unwrap_or("").into());
    w.set_configuration_profile_name(profile.map(|p| p.name.as_str()).unwrap_or("").into());
    // extend/script.dart: none, then the scripts.
    let script_id = profile.map(|p| p.extension.script_id.as_str()).unwrap_or("");
    let names: Vec<SharedString> = std::iter::once(SharedString::from("无"))
        .chain(resources.scripts.iter().map(|s| s.name.as_str().into()))
        .collect();
    if slint::Model::iter(&w.get_configuration_script_names()).ne(names.iter().cloned()) {
        w.set_configuration_script_names(ModelRc::new(VecModel::from(names)));
    }
    w.set_configuration_script_index(
        resources
            .scripts
            .iter()
            .position(|s| !script_id.is_empty() && s.id == script_id)
            .map_or(0, |i| i as i32 + 1),
    );
    w.set_configuration_script_id(
        profile
            .map(|p| p.extension.script_id.as_str())
            .unwrap_or("")
            .into(),
    );
    let row = |r: &Rule| ConfigurationRuleRow {
        id: r.id.as_str().into(),
        action: r.action.as_str().into(),
        content: r.content.as_str().into(),
        target: r.target.as_str().into(),
        raw: r.raw().into(),
        no_resolve: r.no_resolve,
        src: r.src,
        exit: r.custom_exit,
        enabled: profile.is_none_or(|p| !p.extension.disabled_global.contains(&r.id)),
        invalid: false,
    };
    w.set_configuration_rules(ui_models::sync(
        &w.get_configuration_rules(),
        profile
            .map(|p| p.extension.rules.iter().map(row).collect())
            .unwrap_or_default(),
    ));
    w.set_configuration_global_enabled(
        resources.rules.iter().filter(|r| profile.is_none_or(|p| !p.extension.disabled_global.contains(&r.id))).count() as i32,
    );
    w.set_configuration_global_rules(ui_models::sync(
        &w.get_configuration_global_rules(),
        resources.rules.iter().map(row).collect(),
    ));
    w.set_configuration_scripts(ui_models::sync(
        &w.get_configuration_scripts(),
        resources
            .scripts
            .iter()
            .map(|s| ConfigurationScriptRow {
                token: crate::configuration::script_token(s).into(),
                id: s.id.as_str().into(),
                name: s.name.as_str().into(),
                url: s.url.as_str().into(),
                content: s.content.as_str().into(),
                detail: if s.url.is_empty() {
                    "本地脚本".into()
                } else {
                    format!("远程 · {}", crate::dashboard::date(s.last_update)).into()
                },
                updating: updating.contains(&s.id),
            })
            .collect(),
    ));
    w.set_configuration_filters(ui_models::sync(
        &w.get_configuration_filters(),
        resources
            .filters
            .iter()
            .map(|f| ConfigurationFilterRow { label: f.label.as_str().into(), regex: f.regex.as_str().into() })
            .collect(),
    ));
    w.set_configuration_targets(ui_models::sync(
        &w.get_configuration_targets(),
        targets.into_iter().map(Into::into).collect(),
    ));
    w.set_configuration_actions(ModelRc::new(VecModel::from(
        crate::configuration::ACTIONS
            .iter()
            .filter(|s| !matches!(**s, "MATCH" | "RULE-SET" | "SUB-RULE"))
            .map(|s| (*s).into())
            .collect::<Vec<_>>(),
    )));
}

/// SearchQuery for the global rules' switches: every whitespace-separated
/// term, case-insensitively.
pub fn install_rule_search(w: &AppWindow) {
    use slint::ComponentHandle;
    w.global::<crate::RuleTypes>().on_describe(|action| crate::configuration::describe(&action).into());
    w.global::<crate::RuleTypes>().on_index(|types, value| slint::Model::iter(&types).position(|t| t == value).unwrap_or(0) as i32);
    let choices = w.global::<crate::Choices>();
    choices.on_rows(|entry, query, gone| crate::model(choice_rows(&entry, &query, &gone)));
    choices.on_label(|entry| choice_label(&entry));
    choices.on_before(|entry| {
        let rows = choice_rows(&entry, "", "");
        let place = rows.iter().position(|r| r.selected).unwrap_or(0);
        let tally = |rows: &[crate::ChoiceRow]| [rows.len(), rows.iter().filter(|r| !r.header.is_empty()).count(), rows.iter().filter(|r| !r.note.is_empty()).count()].map(|n| n as i32);
        crate::model([tally(&rows[..place]), tally(&rows)].concat())
    });
    w.global::<crate::RuleSearch>().on_matches(|text, query| rule_matches(&text, &query));
    let picks = w.global::<crate::CustomPick>();
    picks.on_has(|keys, key| pick_keys(&keys).contains(&key.as_str()));
    picks.on_toggle(|keys, key| toggle_pick(&keys, &key).into());
    picks.on_count(|keys| pick_keys(&keys).len() as i32);
    picks.on_ids(|rows| {
        use slint::Model;
        rows.iter().map(|r| r.id.to_string()).collect::<Vec<_>>().join(",").into()
    });
    // rules.dart _visibleRules: select all and delete act on what the
    // search shows; whatever it hides stays selected.
    picks.on_select_all(|keys, rows, query| {
        let visible = visible_rule_ids(&rows, &query);
        let picked = pick_keys(&keys);
        if visible.iter().all(|id| picked.contains(&id.as_str())) {
            "".into()
        } else {
            visible.join(",").into()
        }
    });
    picks.on_visible(|keys, rows, query| {
        let picked = pick_keys(&keys);
        visible_rule_ids(&rows, &query).into_iter().filter(|id| picked.contains(&id.as_str())).collect::<Vec<_>>().join(",").into()
    });
    picks.on_drop(|keys, removed| {
        let removed = pick_keys(&removed);
        pick_keys(&keys).into_iter().filter(|k| !removed.contains(k)).collect::<Vec<_>>().join(",").into()
    });
    picks.on_keep(|keys, gone, indexes| keep_picks(&keys, &gone, indexes).into());
    picks.on_matching(|rows, query| visible_rule_ids(&rows, &query).len() as i32);
    // ListEditorPage / custom_proxies.dart: the same over the custom rows.
    picks.on_rows_select_all(|keys, rows, query| {
        let visible = visible_row_keys(&rows, &query);
        let picked = pick_keys(&keys);
        if visible.iter().all(|k| picked.contains(&k.as_str())) {
            "".into()
        } else {
            visible.join(",").into()
        }
    });
    picks.on_rows_visible(|keys, rows, query| {
        let picked = pick_keys(&keys);
        visible_row_keys(&rows, &query).into_iter().filter(|k| picked.contains(&k.as_str())).collect::<Vec<_>>().join(",").into()
    });
    picks.on_rows_matching(|rows, query| visible_row_keys(&rows, &query).len() as i32);
    w.global::<crate::DialerOptions>().on_of(|text| std::rc::Rc::new(slint::VecModel::from(crate::proxy_dialers::unpack(&text))).into());
    let filters = w.global::<crate::FilterPick>();
    filters.on_matches(|f, query| filter_matches(&f, &query));
    filters.on_matching(|rows, query| visible_filters(&rows, &query).len() as i32);
    filters.on_select_all(|keys, rows, query| {
        let visible: Vec<String> = visible_filters(&rows, &query).into_iter().map(|(i, _)| i.to_string()).collect();
        let picked = pick_keys(&keys);
        if visible.iter().all(|k| picked.contains(&k.as_str())) { "".into() } else { visible.join(",").into() }
    });
    filters.on_visible(|keys, rows, query| {
        let picked = pick_keys(&keys);
        visible_filters(&rows, &query)
            .into_iter()
            .map(|(i, _)| i.to_string())
            .filter(|i| picked.contains(&i.as_str()))
            .collect::<Vec<_>>()
            .join(",")
            .into()
    });
    filters.on_labels(|keys, rows, query| {
        let picked = pick_keys(&keys);
        visible_filters(&rows, &query)
            .into_iter()
            .filter(|(i, _)| picked.contains(&i.to_string().as_str()))
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
            .join("\n")
            .into()
    });
    picks.on_all(|n| (0..n.max(0)).map(|i| i.to_string()).collect::<Vec<_>>().join(",").into());
    use crate::field_list;
    let fields = w.global::<crate::FieldList>();
    fields.on_rows(|kind, text, query| {
        let rows: Vec<crate::FieldListRow> = field_list::visible(&kind, &text, &query)
            .into_iter()
            .map(|(i, (key, value))| crate::FieldListRow { index: i as i32, key: key.into(), value: value.into() })
            .collect();
        ModelRc::new(VecModel::from(rows))
    });
    fields.on_count(|kind, text| field_list::rows(&kind, &text).len() as i32);
    fields.on_issue(|kind, key, text, index, k, v| field_list::issue(&kind, &key, &text, index, &k, &v).into());
    fields.on_put(|kind, text, index, k, v| field_list::put(&kind, &text, index, &k, &v).into());
    fields.on_remove(|kind, text, picks, query| field_list::remove(&kind, &text, &picks, &query).into());
    fields.on_kept(|kind, text, picks, query| {
        let gone: Vec<String> = field_list::visible(&kind, &text, &query).into_iter().map(|(i, _)| i.to_string()).collect();
        keep_picks(&picks, &gone.join(","), true).into()
    });
    fields.on_select_all(|kind, text, picks, query| field_list::select_all(&kind, &text, &picks, &query).into());
    fields.on_shift(|kind, text, from, to| field_list::shift(&kind, &text, from, to).into());
    fields.on_quick(|kind, key, input| {
        let text = field_list::quick(&kind, &key, &input);
        if text.starts_with('!') { SharedString::new() } else { text.into() }
    });
    fields.on_quick_error(|kind, key, input| {
        let text = field_list::quick(&kind, &key, &input);
        text.strip_prefix('!').unwrap_or_default().into()
    });
}

/// SearchQuery over Rule.searchFields (the action and the raw rule).
/// The first entry of these only prompts.
fn choice_prompts(entry: &crate::ProxyFormRow) -> bool {
    use slint::Model;
    entry.kind == "add" || entry.choices.row_data(0).is_some_and(|c| ["请选择分流策略", "请选择规则集"].contains(&c.as_str()))
}
/// A choice's section and its name as shown. The user's own names are not
/// interface text, whatever they spell.
fn choice_name(entry: &crate::ProxyFormRow, index: usize, choice: &str) -> (SharedString, SharedString) {
    use slint::Model;
    let (head, label) = match choice.split_once(" · ") {
        Some((head, label)) if entry.kind == "add" => (head.into(), label),
        _ => (entry.heads.row_data(index).unwrap_or_default(), choice),
    };
    let own = entry.key == "rule-set" || ["代理", "本地代理", "规则目标", "策略组", "代理集", "筛选", "排除筛选"].contains(&head.as_str());
    let label = if own { label.into() } else { crate::i18n::t(label).as_ref().into() };
    (head, label)
}
/// selection_sheet.dart _matchingSections: the choices the search leaves,
/// without those picked already (`gone`, as "3,5,").
fn choice_rows(entry: &crate::ProxyFormRow, query: &str, gone: &str) -> Vec<crate::ChoiceRow> {
    use slint::Model;
    let gone: Vec<usize> = gone.split(',').filter_map(|i| i.parse().ok()).collect();
    let mut section = SharedString::new();
    let mut rows = Vec::new();
    for (index, value) in entry.choices.iter().enumerate().skip(choice_prompts(entry) as usize) {
        let (head, label) = choice_name(entry, index, &value);
        let note = if entry.kind == "rule-type" { crate::configuration::describe(&value).into() } else { entry.notes.row_data(index).unwrap_or_default() };
        let note: SharedString = crate::i18n::t(&note).as_ref().into();
        if gone.contains(&index) || !rule_matches(&format!("{label}\n{note}"), query) {
            continue;
        }
        let header = if head == section { SharedString::new() } else { head.clone() };
        section = head;
        let key = if entry.kind == "add" { entry.keys.row_data(index - 1).unwrap_or_default() } else { SharedString::new() };
        let selected = entry.kind != "add" && value == entry.value;
        rows.push(crate::ChoiceRow { index: index as i32, header, label, note, value, key, selected });
    }
    rows
}
fn choice_label(entry: &crate::ProxyFormRow) -> SharedString {
    use slint::Model;
    match entry.choices.iter().position(|c| c == entry.value) {
        Some(0) if choice_prompts(entry) => crate::i18n::t(&entry.value).as_ref().into(),
        Some(index) => choice_name(entry, index, &entry.value).1,
        None => entry.value.clone(),
    }
}
fn rule_matches(raw: &str, query: &str) -> bool {
    let text = raw.to_lowercase();
    query.to_lowercase().split_whitespace().all(|term| text.contains(term))
}
/// FiltersView searchFields: the label and the regex.
fn filter_matches(f: &crate::ConfigurationFilterRow, query: &str) -> bool {
    rule_matches(&format!("{}\n{}", f.label, f.regex), query)
}
fn visible_filters(rows: &slint::ModelRc<crate::ConfigurationFilterRow>, query: &str) -> Vec<(usize, String)> {
    use slint::Model;
    rows.iter().enumerate().filter(|(_, f)| filter_matches(f, query)).map(|(i, f)| (i, f.label.to_string())).collect()
}
fn visible_rule_ids(rows: &slint::ModelRc<crate::ConfigurationRuleRow>, query: &str) -> Vec<String> {
    use slint::Model;
    rows.iter().filter(|r| rule_matches(&r.raw, query)).map(|r| r.id.to_string()).collect()
}
fn visible_row_keys(rows: &slint::ModelRc<crate::ConfigurationCustomRow>, query: &str) -> Vec<String> {
    use slint::Model;
    rows.iter().filter(|r| rule_matches(&r.search, query)).map(|r| r.key.to_string()).collect()
}
/// groups.dart / custom_proxies.dart _selected, kept by the page as the
/// comma-joined keys of the selected rows.
fn pick_keys(keys: &str) -> Vec<&str> {
    keys.split(',').filter(|k| !k.is_empty()).collect()
}
/// ListEditorPage._handleDelete's `kept`: the picks left once `gone` is
/// deleted. Rows known by their place close up over the deleted ones.
fn keep_picks(keys: &str, gone: &str, indexes: bool) -> String {
    let gone = pick_keys(gone);
    let left = pick_keys(keys).into_iter().filter(|k| !gone.contains(k));
    if !indexes {
        return left.collect::<Vec<_>>().join(",");
    }
    let deleted: Vec<usize> = gone.iter().filter_map(|k| k.parse().ok()).collect();
    left.filter_map(|k| k.parse::<usize>().ok())
        .map(|i| (i - deleted.iter().filter(|d| **d < i).count()).to_string())
        .collect::<Vec<_>>()
        .join(",")
}
/// addOrRemove, keeping the rows' order.
fn toggle_pick(keys: &str, key: &str) -> String {
    let mut picked = pick_keys(keys);
    if let Some(i) = picked.iter().position(|k| *k == key) {
        picked.remove(i);
    } else {
        picked.push(key);
        picked.sort_by_key(|k| k.parse::<usize>().unwrap_or(usize::MAX));
    }
    picked.join(",")
}

/// ExitsSection._buildExit: an exit, the default's target and the modules
/// whose rules use it.
fn exit_row(
    exit: &str,
    targets: &std::collections::BTreeMap<String, String>,
    context: &crate::configuration::ExitContext,
    names: &std::collections::HashSet<String>,
) -> ConfigurationExitRow {
    let usable = |t: &str| crate::configuration::outbound_defined(t, names, &context.mesh);
    let fallback = context.fallback.as_deref().filter(|f| usable(f));
    let target = targets.get(exit).cloned().unwrap_or_default();
    let invalid = !target.is_empty() && !usable(&target);
    let named = names.contains(exit).then(|| exit.to_owned());
    let actual = if !target.is_empty() && !invalid { None } else { named.clone().or(fallback.map(String::from)) };
    let modules = context.module_exits.iter().find(|(e, _)| e == exit).map(|(_, m)| format!("来自模块：{}", m.join(", ")));
    let lines: Vec<String> = actual.into_iter().chain(modules).collect();
    ConfigurationExitRow {
        name: exit.into(),
        target: target.into(),
        actual: lines.join("\n").into(),
        default_target: named.or(context.fallback.clone()).unwrap_or_default().into(),
        invalid,
    }
}

/// _OutboundSheet for an exit: the default, the basic targets with the
/// tailnet's, the groups and the nodes.
fn exit_options(context: &crate::configuration::ExitContext) -> Vec<ConfigurationExitOption> {
    let option = |value: &str, subtitle: &str, header: &str| ConfigurationExitOption { value: value.into(), label: value.into(), subtitle: subtitle.into(), header: header.into(), exit: false, own: false };
    let basic = crate::configuration::RULE_TARGETS
        .iter()
        .copied()
        .filter(|t| !context.groups.iter().any(|(n, _)| n == t))
        .chain(context.mesh.iter().map(String::as_str));
    let mut options = vec![option("", "", "")];
    options.extend(basic.enumerate().map(|(i, t)| option(t, "", if i == 0 { "基础策略" } else { "" })));
    options.extend(context.groups.iter().enumerate().map(|(i, (n, k))| option(n, k, if i == 0 { "规则目标" } else { "" })));
    options.extend(context.proxies.iter().enumerate().map(|(i, (n, k))| option(n, k, if i == 0 { "代理" } else { "" })));
    options
}

/// ExitsSection.module: the named policies of a module's rules, set in the
/// profile in use.
pub fn accept_module_exits(w: &AppWindow, exits: &[String], profile: Option<&crate::configuration::ModuleExits>) {
    let empty = crate::configuration::ModuleExits::default();
    let of = profile.unwrap_or(&empty);
    let names = of.context.names();
    let rows = exits
        .iter()
        .map(|exit| {
            let mut row = exit_row(exit, &of.targets, &of.context, &names);
            row.invalid &= of.context.loaded;
            row
        })
        .collect();
    w.set_mitm_module_exits(ui_models::sync(&w.get_mitm_module_exits(), rows));
    w.set_mitm_module_exit_options(ui_models::sync(&w.get_mitm_module_exit_options(), exit_options(&of.context)));
    w.set_mitm_module_exits_usable(profile.is_some());
    w.set_mitm_module_exits_footer(match profile {
        Some(p) => crate::i18n::tf("仅对当前配置「{}」生效，切换配置后按各自的设置", &[&p.profile]).into(),
        None => crate::i18n::t("选择一个配置后可设置").as_ref().into(),
    });
}

/// added_rules.dart ExitsSection and RuleForm: the exits the profile's
/// added rules and enabled global rules go to, each with where it goes; the
/// targets an exit may pick; the targets a rule may name.
pub fn accept_exits(w: &AppWindow, profile: Option<&Profile>, resources: &Resources, context: &crate::configuration::ExitContext) {
    use crate::configuration::{custom_exits, RULE_TARGETS};
    let own: &[Rule] = profile.map(|p| p.extension.rules.as_slice()).unwrap_or(&[]);
    let enabled = resources.rules.iter().filter(|r| profile.is_none_or(|p| !p.extension.disabled_global.contains(&r.id)));
    let names = context.names();
    let rows = match profile {
        Some(p) => {
            // custom.dart ExitsSection(modulesOnly: true): a custom profile
            // has no added rules, only the MITM modules' exits.
            let mut exits = if p.custom { Vec::new() } else { custom_exits(own.iter().chain(enabled)) };
            for (exit, _) in &context.module_exits {
                if !exits.contains(exit) {
                    exits.push(exit.clone());
                }
            }
            exits
        }
            .into_iter()
            .map(|exit| exit_row(&exit, &p.extension.exit_targets, context, &names))
            .collect(),
        None => Vec::new(),
    };
    w.set_configuration_exits(ui_models::sync(&w.get_configuration_exits(), rows));
    let groups: std::collections::HashSet<&str> = context.groups.iter().map(|(n, _)| n.as_str()).collect();
    let option = |value: &str, subtitle: &str, header: &str| ConfigurationExitOption { value: value.into(), label: value.into(), subtitle: subtitle.into(), header: header.into(), exit: false, own: false };
    let basic: Vec<&str> = RULE_TARGETS.iter().copied().filter(|t| !groups.contains(t)).collect();
    w.set_configuration_exit_options(ui_models::sync(&w.get_configuration_exit_options(), exit_options(context)));
    // added_rules.dart _OutboundSheet (v0.9.7 ed78bb8): a profile rule's target is picked
    // from the basic targets and the tailnet's, the profile's groups and nodes, and the
    // exits the enabled global rules go to; no new exit is named there. A header row has
    // no value.
    let header = |text: &str, own: bool| ConfigurationExitOption { header: text.into(), own, ..option("", "", "") };
    let mut targets = vec![header("基础策略", false)];
    targets.extend(basic.iter().map(|t| option(t, "", "")));
    targets.extend(context.mesh.iter().map(|t| option(t, "", "")));
    if !context.groups.is_empty() {
        targets.push(header("规则目标", false));
        targets.extend(context.groups.iter().map(|(n, k)| option(n, k, "")));
    }
    if !context.proxies.is_empty() {
        targets.push(header("代理", false));
        targets.extend(context.proxies.iter().map(|(n, k)| option(n, k, "")));
    }
    let global = custom_exits(resources.rules.iter().filter(|r| profile.is_none_or(|p| !p.extension.disabled_global.contains(&r.id))));
    let own_exits: Vec<String> = custom_exits(own).into_iter().filter(|e| !global.contains(e)).collect();
    if !global.is_empty() || !own_exits.is_empty() {
        targets.push(header("已有出口", global.is_empty()));
        targets.extend(global.iter().map(|e| ConfigurationExitOption { exit: true, ..option(e, "", "") }));
        targets.extend(own_exits.iter().map(|e| ConfigurationExitOption { exit: true, own: true, ..option(e, "", "") }));
    }
    w.set_configuration_rule_target_options(ui_models::sync(&w.get_configuration_rule_target_options(), targets));
    // added_rules.dart invalidMessageOf: a profile rule naming a target the profile lacks.
    let rows: Vec<ConfigurationRuleRow> = slint::Model::iter(&w.get_configuration_rules())
        .map(|row| ConfigurationRuleRow { invalid: context.loaded && !row.exit && !crate::configuration::outbound_defined(row.target.as_str(), &names, &context.mesh), ..row })
        .collect();
    w.set_configuration_rules(ui_models::sync(&w.get_configuration_rules(), rows));
    w.set_configuration_exit_error(context.error.as_str().into());
    // RuleForm: the basic targets, the known exits, then a new exit.
    let choices: Vec<SharedString> = RULE_TARGETS
        .iter()
        .map(|t| SharedString::from(*t))
        .chain(custom_exits(own.iter().chain(&resources.rules)).into_iter().map(SharedString::from))
        .chain(std::iter::once(SharedString::from("自定义出口")))
        .collect();
    if slint::Model::iter(&w.get_configuration_rule_target_choices()).ne(choices.iter().cloned()) {
        w.set_configuration_rule_target_choices(ModelRc::new(VecModel::from(choices)));
    }
}

/// custom_proxies.dart _EditCustomProxyView: the node form lives on the UI
/// thread and hands the editor back its YAML after every edit. Returns the
/// names a node may not take, which the caller keeps current.
/// What the caller keeps current for the node form: taken names, and the
/// latest validation ticket so an older core reply is ignored.
pub struct ProxyFormHandle {
    pub taken: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    pub ticket: std::rc::Rc<std::cell::Cell<u64>>,
}
impl ProxyFormHandle {
    /// custom_proxies.dart _validate: the latest reply only, and a failed
    /// call leaves the form as it was.
    pub fn accept(&self, window: &AppWindow, reply: &[String]) {
        if let [ticket, kind, value, error] = reply {
            if kind == "filters" {
                // GroupFormHandle::accept's.
            } else if kind == "validate" {
                if *ticket == self.ticket.get().to_string() && error.is_empty() {
                    let issue = if value.is_empty() {
                        String::new()
                    } else {
                        format!("内核无法解析该代理：{value}")
                    };
                    window.set_configuration_proxy_core_issue(issue.into());
                }
            } else {
                window.invoke_configuration_link_reply(
                    ticket.as_str().into(),
                    kind.as_str().into(),
                    value.as_str().into(),
                    error.as_str().into(),
                );
            }
        }
    }
}
/// providers.dart _ProxyProviderOptionsView on the UI thread: edits go to
/// the form, which hands the editor back the entry to store. The app
/// filters (the 筛选 tab's rows) are its presets.
pub fn install_provider_form(window: &AppWindow) {
    use crate::{provider_form, ProxyFormRow};
    use slint::{ComponentHandle, Model, SharedString};
    use std::rc::Rc;
    let form: Rc<std::cell::RefCell<Option<provider_form::ProviderForm>>> = Default::default();
    let rows = crate::form_rows::FormRows::default();
    window.set_configuration_provider_rows(rows.model());
    let weak = window.as_weak();
    window.on_configuration_provider_form(move |action, key, value| {
        let Some(window) = weak.upgrade() else {
            return SharedString::new();
        };
        let mut state = form.borrow_mut();
        let rebuild = if action == "open" {
            let presets = window
                .get_configuration_filters()
                .iter()
                .map(|f| crate::filters::Filter { label: f.label.into(), regex: f.regex.into() })
                .collect();
            match provider_form::ProviderForm::open(&key, &value, presets) {
                Ok(next) => *state = Some(next),
                Err(error) => {
                    window.set_error_message(error.to_string().into());
                    *state = None;
                    return SharedString::new();
                }
            }
            true
        } else {
            let Some(current) = state.as_mut() else {
                return SharedString::new();
            };
            match current.edit(&action, &key, &value) {
                Ok(changed) => changed,
                Err(error) => {
                    window.set_error_message(error.to_string().into());
                    false
                }
            }
        };
        let current = state.as_ref().unwrap();
        let next: Vec<ProxyFormRow> = current
            .rows()
            .into_iter()
            .map(Into::into)
            .collect();
        rows.show(next, action == "open", rebuild);
        window.set_configuration_provider_issues(current.issues().join("；").into());
        current.code().into()
    });
}
/// groups.dart EditProxyGroupView on the UI thread. "open" takes the
/// group's saved name and code (the context is the worker's latest), and
/// "submit" shows the issues a new form held back.
///
/// `validate` asks the core for the filters' issues, by a ticket that
/// `GroupFormHandle::accept` matches.
pub struct GroupFormHandle {
    ticket: std::rc::Rc<std::cell::Cell<u64>>,
}
impl GroupFormHandle {
    /// _scheduleFilterCheck: the latest reply only; a core that cannot be
    /// asked shows nothing.
    pub fn accept(&self, window: &AppWindow, reply: &[String]) {
        if let [ticket, kind, value, _] = reply {
            if kind == "filters" && *ticket == self.ticket.get().to_string() {
                window.set_configuration_group_filter_issue(value.into());
            }
        }
    }
}
pub fn install_group_form(
    window: &AppWindow,
    picker: crate::icon_picker::Shared,
    validate: impl Fn(String, [String; 2]) + 'static,
) -> GroupFormHandle {
    use crate::{group_form, ProxyFormRow};
    use slint::{ComponentHandle, Model, SharedString};
    use std::rc::Rc;
    let form: Rc<std::cell::RefCell<Option<(group_form::GroupForm, bool)>>> = Default::default();
    let rows = crate::form_rows::FormRows::default();
    window.set_configuration_group_rows(rows.model());
    let ticket: Rc<std::cell::Cell<u64>> = Default::default();
    let latest = ticket.clone();
    let validate = Rc::new(validate);
    let debounce = slint::Timer::default();
    let checked: std::cell::RefCell<[String; 2]> = Default::default();
    let weak = window.as_weak();
    window.on_configuration_group_form(move |action, key, value| {
        let Some(window) = weak.upgrade() else {
            return SharedString::new();
        };
        let mut state = form.borrow_mut();
        let rebuild = match action.as_str() {
            "open" => {
                let context = serde_json::from_str(&window.get_configuration_group_context()).unwrap_or_default();
                let presets = window
                    .get_configuration_filters()
                    .iter()
                    .map(|f| crate::filters::Filter { label: f.label.into(), regex: f.regex.into() })
                    .collect();
                match group_form::GroupForm::open(&key, &value, context, presets) {
                    Ok(next) => *state = Some((next, false)),
                    Err(error) => {
                        window.set_error_message(error.to_string().into());
                        *state = None;
                        return SharedString::new();
                    }
                }
                true
            }
            "submit" => {
                let Some((_, submitted)) = state.as_mut() else {
                    return SharedString::new();
                };
                *submitted = true;
                false
            }
            // _showIconPicker: the picker opens on the form's name and icon.
            "icon-pick" => {
                let Some((current, _)) = state.as_ref() else {
                    return SharedString::new();
                };
                crate::icon_picker::open(&window, &picker, &current.name, &current.icon);
                return current.code().into();
            }
            _ => {
                let Some((current, _)) = state.as_mut() else {
                    return SharedString::new();
                };
                match current.edit(&action, &key, &value) {
                    Ok(changed) => changed,
                    Err(error) => {
                        window.set_error_message(error.to_string().into());
                        false
                    }
                }
            }
        };
        let (current, submitted) = state.as_ref().unwrap();
        // 400 ms after the filters last changed, and on open.
        let filters = current.filters();
        if action == "open" {
            window.set_configuration_group_filter_issue("".into());
        }
        if action == "open" || *checked.borrow() != filters {
            latest.set(latest.get() + 1);
            debounce.stop();
            if filters.iter().all(String::is_empty) {
                window.set_configuration_group_filter_issue("".into());
            } else {
                let (ticket, pending, validate) = (latest.get(), filters.clone(), validate.clone());
                debounce.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(400), move || {
                    validate(ticket.to_string(), pending.clone());
                });
            }
            *checked.borrow_mut() = filters;
        }
        let deletable = !current.is_new();
        let next: Vec<ProxyFormRow> = current
            .rows(deletable)
            .into_iter()
            .map(Into::into)
            .collect();
        rows.show(next, action == "open", rebuild);
        window.set_configuration_group_issues(current.issues(*submitted).join("；").into());
        current.code().into()
    });
    GroupFormHandle { ticket }
}
/// rules.dart _AddOrEditRuleView on the UI thread, like the group form.
pub fn install_rule_form(window: &AppWindow) {
    use crate::{rule_form, ProxyFormRow};
    use slint::{ComponentHandle, Model, SharedString};
    use std::rc::Rc;
    // _handleQuickEdit: the rule list as encodeRuleList writes it.
    let weak = window.as_weak();
    window.on_configuration_rules_text(move || {
        let Some(window) = weak.upgrade() else {
            return SharedString::new();
        };
        let rules: Vec<String> = window.get_configuration_custom_rows().iter().map(|r| r.yaml.to_string()).collect();
        rule_form::encode_list(&rules).into()
    });
    let form: Rc<std::cell::RefCell<Option<(rule_form::RuleForm, bool)>>> = Default::default();
    let rows = crate::form_rows::FormRows::default();
    window.set_configuration_rule_rows(rows.model());
    let weak = window.as_weak();
    window.on_configuration_rule_form(move |action, key, value| {
        let Some(window) = weak.upgrade() else {
            return SharedString::new();
        };
        let mut state = form.borrow_mut();
        let rebuild = match action.as_str() {
            "open" => {
                let context = serde_json::from_str(&window.get_configuration_group_context()).unwrap_or_default();
                *state = Some((rule_form::RuleForm::open(&value, context), false));
                true
            }
            "submit" => {
                let Some((_, submitted)) = state.as_mut() else {
                    return SharedString::new();
                };
                *submitted = true;
                false
            }
            _ => {
                let Some((current, _)) = state.as_mut() else {
                    return SharedString::new();
                };
                match current.edit(&action, &key, &value) {
                    Ok(changed) => changed,
                    Err(error) => {
                        window.set_error_message(error.to_string().into());
                        false
                    }
                }
            }
        };
        let (current, submitted) = state.as_ref().unwrap();
        let next: Vec<ProxyFormRow> = current
            .rows()
            .into_iter()
            .map(Into::into)
            .collect();
        rows.show(next, action == "open", rebuild);
        window.set_configuration_rule_issues(current.issues(*submitted).join("；").into());
        current.code().into()
    });
}
thread_local! {
    // mitmTakeoverProvider as the override pages read it.
    static TAKEOVER: std::cell::RefCell<crate::mitm::network::Takeover> = Default::default();
}
/// A new takeover reaches the open DNS / 虚拟网卡 pages' notes.
pub fn set_takeover(window: &AppWindow, takeover: crate::mitm::network::Takeover) {
    let changed = TAKEOVER.with(|t| {
        let changed = *t.borrow() != takeover;
        *t.borrow_mut() = takeover;
        changed
    });
    if changed {
        window.invoke_app_override_form("notes".into(), "".into(), "".into());
        window.invoke_configuration_override_form("notes".into(), "".into(), "".into());
    }
}
/// override.dart OverrideView on the UI thread: "open" takes the section
/// id and its YAML.
pub fn install_override_form(window: &AppWindow) {
    let rows = crate::form_rows::FormRows::default();
    window.set_configuration_override_rows(rows.model());
    window.on_configuration_override_form(override_handler(window, rows, false));
    let rows = crate::form_rows::FormRows::default();
    window.set_app_override_rows(rows.model());
    window.on_app_override_form(override_handler(window, rows, true));
}
/// The app-wide pages (PatchOverrideTarget) open from the whole override
/// YAML and keep their own form; a custom profile's pages open from their
/// section.
fn override_handler(
    window: &AppWindow,
    rows: crate::form_rows::FormRows,
    app: bool,
) -> impl FnMut(SharedString, SharedString, SharedString) -> SharedString + 'static {
    use crate::{override_form, ProxyFormRow};
    use slint::ComponentHandle;
    let form: Rc<std::cell::RefCell<Option<override_form::OverrideForm>>> = Default::default();
    let weak = window.as_weak();
    move |action, key, value| {
        let Some(window) = weak.upgrade() else {
            return SharedString::new();
        };
        let set_issues = |text: SharedString| {
            if app {
                window.set_app_override_issues(text)
            } else {
                window.set_configuration_override_issues(text)
            }
        };
        let mut state = form.borrow_mut();
        let rebuild = if action == "open" {
            let spec = if app { override_form::app_spec(&key) } else { override_form::spec(&key) };
            let Some(spec) = spec else {
                return SharedString::new();
            };
            let opened = if app {
                crate::tools::parse_overrides(&value)
                    .and_then(|all| override_form::OverrideForm::open(spec, &override_form::app_section(spec, &all)))
            } else {
                override_form::OverrideForm::open(spec, &value)
            };
            match opened {
                Ok(next) => *state = Some(next),
                Err(error) => {
                    window.set_error_message(error.to_string().into());
                    *state = None;
                    return SharedString::new();
                }
            }
            true
        } else if action == "code" || action == "notes" {
            // The page as it stands, for the save, or its notes again.
            false
        } else {
            let Some(current) = state.as_mut() else {
                return SharedString::new();
            };
            match current.edit(&action, &key, &value) {
                Ok(changed) => changed,
                Err(error) => {
                    window.set_error_message(error.to_string().into());
                    false
                }
            }
        };
        let Some(current) = state.as_ref() else {
            return SharedString::new();
        };
        let next: Vec<ProxyFormRow> = current
            .rows()
            .into_iter()
            .map(Into::into)
            .collect();
        rows.show(next, action == "open", rebuild);
        set_issues(current.issues().join("；").into());
        let notes = TAKEOVER.with(|t| t.borrow().notes(current.spec.id, &current.listed_keys(), &current.section)).join("\n");
        if app {
            window.set_app_override_notes(notes.into());
        } else {
            window.set_configuration_override_notes(notes.into());
        }
        // An empty page is "{}" (saved as no section), never "", which the
        // editor reads as a form that did not open.
        let code = current.code();
        if code.is_empty() { "{}\n".into() } else { code.into() }
    }
}
pub fn install_proxy_form(
    window: &AppWindow,
    validate: impl Fn(String, String) + 'static,
) -> ProxyFormHandle {
    use crate::{proxy_form, ProxyFormRow};
    use slint::{ComponentHandle, Model, SharedString};
    use std::rc::Rc;
    let taken_names: Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let ticket: Rc<std::cell::Cell<u64>> = Default::default();
    let latest = ticket.clone();
    let debounce = Rc::new(slint::Timer::default());
    let validate = Rc::new(validate);
    let form: Rc<std::cell::RefCell<Option<proxy_form::ProxyForm>>> = Default::default();
    let rows = crate::form_rows::FormRows::default();
    window.set_configuration_proxy_rows(rows.model());
    let weak = window.as_weak();
    let taken = taken_names.clone();
    window.on_configuration_proxy_form(move |action, key, value| {
        let Some(window) = weak.upgrade() else {
            return SharedString::new();
        };
        if action == "close" {
            latest.set(latest.get() + 1);
            debounce.stop();
            window.set_configuration_proxy_core_issue("".into());
            return SharedString::new();
        }
        let mut state = form.borrow_mut();
        let (code, rebuild) = if action == "open" {
            // The node's own saved name is not a duplicate of itself.
            let mut taken = taken.borrow().clone();
            if let Some(i) = taken.iter().position(|n| *n == key.as_str()) {
                taken.remove(i);
            }
            match proxy_form::ProxyForm::open(&value, taken.into_iter().collect(), key.is_empty()) {
                Ok(next) => {
                    *state = Some(next);
                    (value.to_string(), true)
                }
                Err(_) => {
                    *state = None;
                    return SharedString::new();
                }
            }
        } else {
            let Some(current) = state.as_mut() else {
                return SharedString::new();
            };
            match current.edit(&action, &key, &value) {
                // Text edits keep their rows, and so their cursors.
                Ok(changed) => (current.code(), changed || action != "text"),
                Err(error) => {
                    window.set_error_message(error.to_string().into());
                    (current.code(), false)
                }
            }
        };
        let current = state.as_ref().unwrap();
        let next: Vec<ProxyFormRow> = current.rows().into_iter().map(Into::into).collect();
        rows.show(next, action == "open", rebuild);
        window.set_configuration_proxy_issues(current.issues().join("；").into());
        // _scheduleValidate: 400 ms after the last change, and on open.
        if action == "open" {
            window.set_configuration_proxy_core_issue("".into());
        }
        latest.set(latest.get() + 1);
        let (ticket, pending, validate) = (latest.get(), code.clone(), validate.clone());
        debounce.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(400), move || {
            validate(ticket.to_string(), pending.clone());
        });
        code.into()
    });
    ProxyFormHandle { taken: taken_names, ticket }
}

#[cfg(test)]
mod pick_tests {
    use super::*;
    #[test]
    fn picks_toggle_in_row_order_and_rules_match_every_term() {
        assert_eq!(toggle_pick("", "3"), "3");
        assert_eq!(toggle_pick("3", "1"), "1,3");
        assert_eq!(toggle_pick("1,3", "3"), "1");
        assert_eq!(toggle_pick("a-1", "b-2"), "a-1,b-2");
        // What a search hides stays selected past a deletion.
        assert_eq!(keep_picks("1,4,7", "4", true), "1,6");
        assert_eq!(keep_picks("2,9", "2,9", true), "");
        assert_eq!(keep_picks("a,b,c", "b", false), "a,c");
        // SearchQuery: every term, case-insensitively, over the raw rule.
        assert!(rule_matches("DOMAIN-SUFFIX,example.invalid,MATCH", "suffix EXAMPLE"));
        assert!(!rule_matches("DOMAIN-SUFFIX,example.invalid,MATCH", "suffix nomatch"));
        assert!(rule_matches("anything", "  "));
        let filter = |label: &str, regex: &str| crate::ConfigurationFilterRow { label: label.into(), regex: regex.into() };
        assert!(filter_matches(&filter("香港", "(?i)HK|hong"), "hk"));
        assert!(filter_matches(&filter("香港", "(?i)HK|hong"), "香港 hong"));
        assert!(!filter_matches(&filter("香港", "(?i)HK|hong"), "jp"));
    }
}

#[cfg(test)]
mod tests_of_choices {
    use super::*;
    use crate::proxy_form::Row;

    fn texts(v: &[&str]) -> Vec<String> {
        v.iter().map(|t| t.to_string()).collect()
    }

    #[test]
    fn a_choice_list_has_sections_and_a_search() {
        let entry: crate::ProxyFormRow = Row {
            kind: "choice".into(),
            key: "target".into(),
            value: "Auto".into(),
            choices: texts(&["请选择分流策略", "DIRECT", "REJECT", "Main", "Auto", "HK"]),
            heads: texts(&["基础策略", "基础策略", "基础策略", "规则目标", "规则目标", "本地代理"]),
            notes: texts(&["", "", "", "select", "url-test", "ss"]),
            ..Default::default()
        }
        .into();
        let rows = choice_rows(&entry, "", "");
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["DIRECT", "REJECT", "Main", "Auto", "HK"], "the prompt is no choice");
        assert_eq!(rows.iter().map(|r| r.header.as_str()).collect::<Vec<_>>(), ["基础策略", "", "规则目标", "", "本地代理"]);
        assert_eq!(rows.iter().position(|r| r.selected), Some(3));
        let rows = choice_rows(&entry, "URL", "");
        assert_eq!((rows.len(), rows[0].label.as_str(), rows[0].header.as_str()), (1, "Auto", "规则目标"), "a note matches, and keeps its section");
        assert_eq!(choice_label(&entry), "Auto");
    }

    #[test]
    fn added_options_leave_their_list() {
        let entry: crate::ProxyFormRow = Row { kind: "add".into(), choices: texts(&["添加设置项", "TLS · alpn", "TLS · sni", "其他 · udp"]), keys: texts(&["alpn", "sni", "udp"]), ..Default::default() }.into();
        let rows = choice_rows(&entry, "", "1,");
        assert_eq!(rows.iter().map(|r| (r.header.as_str(), r.label.as_str(), r.key.as_str())).collect::<Vec<_>>(), [("TLS", "sni", "sni"), ("其他", "udp", "udp")]);
        assert!(choice_rows(&entry, "", "1,2,3,").is_empty());
    }
}
