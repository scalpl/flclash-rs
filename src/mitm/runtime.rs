//! common/task.dart: enabled MITM modules lead the final routing rules, after
//! profile scripts, overrides and extension rules. Rewrites remain separate.
use super::modules::Repository;
use anyhow::{bail, Result};
use serde_yaml::Value;
use std::path::Path;

pub fn rules(data: &Path, enabled: bool) -> Result<Vec<String>> {
    if !enabled || !data.join("mitm/modules.json").is_file() {
        return Ok(Vec::new());
    }
    Ok(Repository::new(data)?.compiled(&[])?.1)
}

/// The enabled modules' DNS, hosts, TUN and bypass edits, and what the MITM
/// proxy takes from them.
pub fn network(data: &Path, enabled: bool) -> Result<(super::network::Network, super::proxy::ModuleSettings)> {
    if !enabled || !data.join("mitm/modules.json").is_file() {
        return Ok(Default::default());
    }
    Repository::new(data)?.network()
}

/// What decides whether the core needs the runtime again: the module rules
/// and the module network edits.
pub fn live_key(data: &Path, enabled: bool) -> Result<Vec<String>> {
    let mut key = rules(data, enabled)?;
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
