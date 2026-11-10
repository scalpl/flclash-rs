//! FlClash hotkey rules and Rust registry adapted without Flutter bridge.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(windows)]
mod keys;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod owner;
pub mod physical;
pub mod ui;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Start,
    View,
    Mode,
    Proxy,
    Tun,
    RuleMode,
    GlobalMode,
    DirectMode,
    DelayTest,
    UpdateProfiles,
    CopyEnv,
    Exit,
}
pub const ACTIONS: [Action; 12] = [
    Action::Start,
    Action::View,
    Action::Mode,
    Action::Proxy,
    Action::Tun,
    Action::RuleMode,
    Action::GlobalMode,
    Action::DirectMode,
    Action::DelayTest,
    Action::UpdateProfiles,
    Action::CopyEnv,
    Action::Exit,
];
pub const SECTIONS: [(&str, &[Action]); 4] = [
    ("常规", &[Action::View, Action::Start, Action::Exit]),
    (
        "出站模式",
        &[
            Action::Mode,
            Action::RuleMode,
            Action::GlobalMode,
            Action::DirectMode,
        ],
    ),
    ("网络", &[Action::Proxy, Action::Tun, Action::CopyEnv]),
    ("代理", &[Action::DelayTest, Action::UpdateProfiles]),
];
impl Action {
    pub fn id(self) -> u32 {
        ACTIONS.iter().position(|a| *a == self).unwrap() as u32
    }
    pub fn from_id(id: i32) -> Option<Self> {
        usize::try_from(id)
            .ok()
            .and_then(|i| ACTIONS.get(i))
            .copied()
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "启动/停止",
            Self::View => "显示/隐藏",
            Self::Mode => "切换模式",
            Self::Proxy => "系统代理",
            Self::Tun => "虚拟网卡",
            Self::RuleMode => "规则模式",
            Self::GlobalMode => "全局模式",
            Self::DirectMode => "直连模式",
            Self::DelayTest => "测试全部延迟",
            Self::UpdateProfiles => "更新全部配置",
            Self::CopyEnv => "复制环境变量",
            Self::Exit => "退出",
        }
    }
}
// Order matches ShortcutLabels._modifierOrder on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Modifier {
    Fn,
    CapsLock,
    Control,
    Alt,
    Shift,
    Meta,
}
impl Modifier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fn => "Fn",
            Self::CapsLock => "Caps Lock",
            Self::Control => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
            Self::Meta => "Win",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub action: Action,
    pub key: u32,
    pub modifiers: BTreeSet<Modifier>,
}
impl Binding {
    pub fn valid(&self) -> bool {
        self.key != 0
            && self.modifiers.iter().any(|m| {
                matches!(
                    m,
                    Modifier::Control | Modifier::Alt | Modifier::Shift | Modifier::Meta
                )
            })
    }
    pub fn label(&self) -> String {
        let mut parts = self
            .modifiers
            .iter()
            .map(|m| m.label().to_owned())
            .collect::<Vec<_>>();
        parts.push(physical::name(self.key));
        parts.join(" + ")
    }
    pub fn same_combination(&self, other: &Self) -> bool {
        self.key == other.key && self.modifiers == other.modifiers
    }
}
pub fn validate(bindings: &[Binding]) -> anyhow::Result<()> {
    let mut actions = BTreeSet::new();
    for (i, b) in bindings.iter().enumerate() {
        anyhow::ensure!(b.valid(), "快捷键必须包含 Ctrl、Alt、Shift 或 Win");
        anyhow::ensure!(actions.insert(b.action), "快捷键动作重复");
        anyhow::ensure!(
            !bindings[..i].iter().any(|other| other.same_combination(b)),
            "快捷键组合重复"
        );
    }
    Ok(())
}
pub fn with_binding(
    bindings: &[Binding],
    action: Action,
    next: Option<Binding>,
) -> anyhow::Result<Vec<Binding>> {
    if let Some(b) = &next {
        anyhow::ensure!(
            b.action == action && b.valid(),
            "快捷键必须包含 Ctrl、Alt、Shift 或 Win"
        );
    }
    let mut result = Vec::new();
    let mut placed = false;
    for b in bindings {
        if b.action == action {
            placed = true;
            if let Some(next) = &next {
                result.push(next.clone());
            }
        } else if !next.as_ref().is_some_and(|next| next.same_combination(b)) {
            result.push(b.clone());
        }
    }
    if !placed {
        if let Some(next) = next {
            result.push(next);
        }
    }
    validate(&result)?;
    Ok(result)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub id: u32,
    pub key: u32,
    pub modifiers: Vec<Modifier>,
}
#[derive(Clone, Debug)]
pub struct Failure {
    pub id: u32,
    pub reason: String,
}
pub struct Registry {
    enabled: bool,
    specs: Vec<Spec>,
}
impl Registry {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            specs: Vec::new(),
        }
    }
    pub fn replace(&mut self, bindings: &[Binding]) -> BTreeMap<Action, String> {
        let specs = bindings
            .iter()
            .map(|b| Spec {
                id: b.action.id(),
                key: b.key,
                modifiers: b.modifiers.iter().copied().collect(),
            })
            .collect::<Vec<_>>();
        if !self.enabled || (self.specs.is_empty() && specs.is_empty()) {
            return BTreeMap::new();
        }
        self.specs = specs.clone();
        #[cfg(windows)]
        let result = native::set(specs);
        #[cfg(not(windows))]
        let result: Result<Vec<Failure>, String> = Err("当前全局快捷键适配仅支持 Windows".into());
        match result {
            Ok(failures) => failures
                .into_iter()
                .filter_map(|f| Some((Action::from_id(f.id as i32)?, f.reason)))
                .collect(),
            Err(reason) => bindings
                .iter()
                .map(|b| (b.action, reason.clone()))
                .collect(),
        }
    }
    pub fn events(&self) -> Vec<Action> {
        #[cfg(windows)]
        if self.enabled {
            return native::events()
                .into_iter()
                .filter_map(|id| Action::from_id(id as i32))
                .collect();
        }
        Vec::new()
    }
}
impl Drop for Registry {
    fn drop(&mut self) {
        let _ = self.replace(&[]);
    }
}
pub fn next_mode(current: &str) -> &'static str {
    match current {
        "rule" => "global",
        "global" => "direct",
        _ => "rule",
    }
}
pub fn proxy_env(port: u16) -> String {
    format!("set $env:all_proxy=http://127.0.0.1:{port}")
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    View,
    Exit,
    Mode(&'static str),
    Worker(&'static str),
}
pub fn effect(action: Action, mode: &str) -> Effect {
    match action {
        Action::View => Effect::View,
        Action::Exit => Effect::Exit,
        Action::Mode => Effect::Mode(next_mode(mode)),
        Action::RuleMode => Effect::Mode("rule"),
        Action::GlobalMode => Effect::Mode("global"),
        Action::DirectMode => Effect::Mode("direct"),
        Action::Start => Effect::Worker("hotkey-start"),
        Action::Proxy => Effect::Worker("system-proxy"),
        Action::Tun => Effect::Worker("tun"),
        Action::CopyEnv => Effect::Worker("hotkey-copy-env"),
        Action::DelayTest => Effect::Worker("test-all-groups"),
        Action::UpdateProfiles => Effect::Worker("update-profiles"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn binding(action: Action) -> Binding {
        Binding {
            action,
            key: 0x70004,
            modifiers: BTreeSet::from([Modifier::Alt, Modifier::Control]),
        }
    }
    #[test]
    fn conflicts_transfer_binding_and_remove_without_affecting_other_actions() {
        let a = binding(Action::View);
        let mut b = binding(Action::Start);
        b.key = 0x70005;
        let initial = vec![a.clone(), b.clone()];
        let result = with_binding(&initial, Action::Mode, Some(binding(Action::Mode))).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], b);
        assert_eq!(result[1].action, Action::Mode);
        assert_eq!(with_binding(&result, Action::Mode, None).unwrap(), vec![b]);
        let mut invalid = a;
        invalid.modifiers = BTreeSet::from([Modifier::CapsLock]);
        assert!(!invalid.valid());
        assert!(validate(&[invalid]).is_err());
        assert_eq!(binding(Action::View).label(), "Ctrl + Alt + A");
        assert_eq!(Action::from_id(12), None);
        assert_eq!(next_mode("rule"), "global");
        assert_eq!(next_mode("global"), "direct");
        assert_eq!(next_mode("direct"), "rule");
        assert_eq!(proxy_env(7890), "set $env:all_proxy=http://127.0.0.1:7890");
    }
    #[test]
    fn every_action_has_the_original_dispatch() {
        assert_eq!(effect(Action::View, "rule"), Effect::View);
        assert_eq!(effect(Action::Exit, "rule"), Effect::Exit);
        assert_eq!(effect(Action::Mode, "direct"), Effect::Mode("rule"));
        for (action, mode) in [
            (Action::RuleMode, "rule"),
            (Action::GlobalMode, "global"),
            (Action::DirectMode, "direct"),
        ] {
            assert_eq!(effect(action, "rule"), Effect::Mode(mode));
        }
        for (action, command) in [
            (Action::Start, "hotkey-start"),
            (Action::Proxy, "system-proxy"),
            (Action::Tun, "tun"),
            (Action::DelayTest, "test-all-groups"),
            (Action::UpdateProfiles, "update-profiles"),
            (Action::CopyEnv, "hotkey-copy-env"),
        ] {
            assert_eq!(effect(action, "rule"), Effect::Worker(command));
        }
    }
}
