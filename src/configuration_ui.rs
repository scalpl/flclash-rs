use crate::{
    configuration::{Resources, Rule},
    store::Profile,
    ui_models, AppWindow, ConfigurationRuleRow, ConfigurationScriptRow,
};
use slint::{ModelRc, VecModel};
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
    w.set_configuration_mode(
        profile
            .map(|p| p.extension.mode.as_str())
            .unwrap_or("standard")
            .into(),
    );
    w.set_configuration_script_id(
        profile
            .map(|p| p.extension.script_id.as_str())
            .unwrap_or("")
            .into(),
    );
    w.set_configuration_match_target(
        profile
            .map(|p| p.extension.match_target.as_str())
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
        enabled: profile.is_none_or(|p| !p.extension.disabled_global.contains(&r.id)),
    };
    w.set_configuration_rules(ui_models::sync(
        &w.get_configuration_rules(),
        profile
            .map(|p| p.extension.rules.iter().map(row).collect())
            .unwrap_or_default(),
    ));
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
