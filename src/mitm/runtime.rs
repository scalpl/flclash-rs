//! common/task.dart: enabled MITM modules lead the final routing rules, after
//! profile scripts, overrides and extension rules. Rewrites remain separate.
use super::modules::Repository;
use anyhow::{bail, Result};
use serde_yaml::Value;
use std::path::Path;

pub fn rules(data: &Path, enabled: bool) -> Result<Vec<String>> {
    Ok(routing(data, enabled)?.rules)
}

pub fn routing(data: &Path, enabled: bool) -> Result<super::modules::Routing> {
    if !enabled || !data.join("mitm/modules.json").is_file() {
        return Ok(Default::default());
    }
    Repository::new(data)?.routing()
}

/// task.dart (5766b05): the modules' rule sets join the config's rule
/// providers, and a rule going to a module exit takes the exit's target
/// (mitmRulesWithExits with exitTargetResolver), ahead of every rule.
pub fn apply(config: &mut Value, routing: &super::modules::Routing, exit_targets: &std::collections::BTreeMap<String, String>) -> Result<()> {
    if !routing.providers.is_empty() {
        if !config["rule-providers"].is_mapping() {
            config["rule-providers"] = serde_yaml::Mapping::new().into();
        }
        for (name, def) in &routing.providers {
            config["rule-providers"][name.as_str()] = def.clone();
        }
    }
    let rules = if routing.exits.is_empty() {
        routing.rules.clone()
    } else {
        let outbounds = crate::configuration::outbound_names(config);
        let fallback = crate::configuration::last_match_target(&config["rules"]);
        routing
            .rules
            .iter()
            .map(|rule| {
                let mut parts: Vec<String> = rule.split(',').map(String::from).collect();
                let index = if parts.last().is_some_and(|p| p == "no-resolve") { parts.len() - 2 } else { parts.len() - 1 };
                if routing.exits.iter().any(|(e, _)| *e == parts[index]) {
                    parts[index] = crate::configuration::resolve_exit(&parts[index], exit_targets, &outbounds, fallback.as_deref());
                }
                parts.join(",")
            })
            .collect()
    };
    prepend(config, &rules)
}

/// The enabled modules' DNS, hosts, TUN and bypass edits, and what the MITM
/// proxy takes from them.
pub fn network(data: &Path, enabled: bool) -> Result<(super::network::Network, super::proxy::ModuleSettings)> {
    if !enabled || !data.join("mitm/modules.json").is_file() {
        return Ok(Default::default());
    }
    Repository::new(data)?.network()
}

/// recipe.dart _mitmEntries: the section the Concord core decrypts by. The
/// app's hosts and switches lead, then the enabled modules' lines, whose
/// files the core reads from `mitm/resources` as this app keeps them.
pub fn core_section(data: &Path, mitm: &super::Mitm) -> Result<serde_json::Value> {
    use serde_json::json;
    if !mitm.enable {
        return Ok(json!({"enable": false}));
    }
    let mut rules = super::MitmRules { hostname: mitm.hostname.clone(), ..Default::default() };
    let (mut skip_verify, mut clients) = (Vec::new(), Vec::new());
    if data.join("mitm/modules.json").is_file() {
        let repository = Repository::new(data)?;
        rules = repository.compiled(&mitm.hostname)?.0;
        let settings = repository.network()?.1;
        (skip_verify, clients) = (settings.skip_verify, settings.client_source);
    }
    let mut section = mitm.core_json(&rules, super::Platform::Desktop);
    // The core has its own defaults; only the picked limit is sent.
    section["limits"] = match mitm.capture_entries {
        Some(entries) => json!({"capture-entries": entries}),
        None => json!({}),
    };
    section["skip-server-cert-verify-hostname"] = json!(skip_verify);
    section["client-source-address"] = json!(clients);
    // Naming the CA has the core read it again after it was replaced, also
    // where decrypting without its being trusted is allowed.
    if mitm.decrypt_untrusted {
        if let Some(ca) = super::ca::read_info(data) {
            section["ca-fingerprint"] = json!(ca.fingerprint);
        }
    }
    Ok(section)
}

/// What decides whether the core needs the runtime again: the module rules
/// and the module network edits.
pub fn live_key(data: &Path, enabled: bool) -> Result<Vec<String>> {
    let routing = routing(data, enabled)?;
    let mut key = routing.rules;
    key.push(format!("providers:{:?}", routing.providers));
    key.push(format!("network:{:?}", network(data, enabled)?.0));
    Ok(key)
}

pub fn prepend(config: &mut Value, rules: &[String]) -> Result<()> {
    if rules.is_empty() {
        return Ok(());
    }
    let mut merged: Vec<Value> = rules.iter().cloned().map(Value::String).collect();
    match config.get("rules") {
        Some(Value::Sequence(existing)) => merged.extend(existing.iter().cloned()),
        None | Some(Value::Null) => {}
        _ => bail!("配置 rules 必须是列表，无法加入模块规则"),
    }
    config["rules"] = Value::Sequence(merged);
    Ok(())
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
