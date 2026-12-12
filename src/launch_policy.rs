//! core/desktop/launch_policy.dart and app_localizations.dart
//! coreLaunchBlockedMessage: Windows refused to run the core, and why.

/// policyBlockedOsErrors: virus infected, invalid image hash, and blocked by
/// group policy.
const BLOCKED: [i32; 3] = [225, 577, 1260];

/// readSmartAppControlState: on or still evaluating.
fn smart_app_control() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\CI\Policy")
        .and_then(|key| key.get_value::<u32, _>("VerifiedAndReputablePolicyState"))
        .is_ok_and(|state| matches!(state, 1 | 2))
}

fn message(code: i32, program: &str, smart_app_control: bool) -> Option<String> {
    if !BLOCKED.contains(&code) {
        return None;
    }
    Some(if smart_app_control {
        format!("Windows 智能应用控制拦截了未签名的 {program}。请打开 Windows 安全中心 → 应用和浏览器控制 → 智能应用控制设置，选择「关闭」后重新启动 FlClash。智能应用控制关闭后无法再开启，除非重装 Windows。")
    } else {
        format!("Windows 拒绝运行 {program}（错误 {code}）。智能应用控制、AppLocker 等应用控制策略会拦截未签名程序，请在该策略中放行 FlClash 或关闭策略后重试。")
    })
}

/// What to show for a core that would not start: the policy that stopped it,
/// or `context` over the system's own error.
pub fn explain(error: std::io::Error, executable: &std::path::Path, context: &'static str) -> anyhow::Error {
    let program = executable.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match error.raw_os_error().and_then(|code| message(code, &program, smart_app_control())) {
        Some(text) => anyhow::anyhow!(text),
        None => anyhow::Error::new(error).context(context),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_policy_errors_are_put_down_to_a_policy() {
        assert!(message(2, "FlClashCore.exe", true).is_none());
        assert!(message(577, "FlClashCore.exe", true).unwrap().contains("智能应用控制拦截"));
        assert!(message(1260, "FlClashCore.exe", false).unwrap().contains("错误 1260"));
        let missing = explain(std::io::Error::from_raw_os_error(2), std::path::Path::new("x.exe"), "无法启动");
        assert_eq!(missing.to_string(), "无法启动");
    }
}
