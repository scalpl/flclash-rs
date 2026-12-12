//! `lib/pages/error.dart` and `main.dart:initFailureApp` (v0.9.5): a start
//! that fails says why, and can copy the details or clear the data.
use crate::{developer, i18n, platform, store::Store, AppWindow};
use slint::ComponentHandle;

/// The message and every cause under it, one per line and none twice.
pub fn detail(error: &(dyn std::error::Error + 'static)) -> String {
    let mut lines = vec![error.to_string()];
    let mut next = error.source();
    while let Some(cause) = next {
        let line = cause.to_string();
        if !lines.contains(&line) {
            lines.push(line);
        }
        next = cause.source();
    }
    lines.join("\n")
}

/// `clearAppData`, refused while another client still uses the folder.
fn clear() -> anyhow::Result<()> {
    let store = Store::new()?;
    let _held = platform::Instance::acquire_for_check(&store.dir)?
        .ok_or_else(|| anyhow::anyhow!("已有客户端在运行，请先退出后再清除数据"))?;
    developer::clear(&store.dir)
}

/// Runs the page until the program is closed.
pub fn show(detail: &str) -> Result<(), slint::PlatformError> {
    let window = AppWindow::new()?;
    // The settings may be what failed to load; the system's choices do then.
    let settings = Store::new().and_then(|s| s.settings()).unwrap_or_default();
    crate::apply_locale(&window, settings.locale.as_deref());
    i18n::install(&window);
    window.set_dark(settings.dark);
    crate::apply_appearance(&window, &settings.appearance);
    install(&window, detail, clear);
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    window.run()
}

fn install(window: &AppWindow, detail: &str, clear: impl Fn() -> anyhow::Result<()> + 'static) {
    window.set_startup_error(detail.into());
    let text = detail.to_string();
    let weak = window.as_weak();
    window.on_startup_error_action(move |action| {
        let Some(window) = weak.upgrade() else { return };
        match action.as_str() {
            "copy" => window.set_startup_error_notice(match platform::copy_text(&format!("=== ERROR ===\n{text}")) {
                Ok(()) => "复制成功".into(),
                Err(error) => format!("{error:#}").into(),
            }),
            "clear" => match clear() {
                Ok(()) => {
                    let _ = slint::quit_event_loop();
                }
                Err(error) => window.set_startup_error_notice(i18n::tf("清除数据失败：{}", &[&error]).into()),
            },
            _ => {
                let _ = slint::quit_event_loop();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_details_name_each_cause_once() {
        let root = std::io::Error::new(std::io::ErrorKind::InvalidData, "EOF at line 1");
        let error: Box<dyn std::error::Error> = anyhow::Error::from(root).context("设置文件损坏").context("设置文件损坏").into();
        assert_eq!(detail(error.as_ref()), "设置文件损坏\nEOF at line 1");
    }
}
