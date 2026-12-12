//! bootstrap.dart `_handlerDisclaimer`: the terms are agreed to once, before
//! anything else starts, and again whenever their version rises.
use crate::{store::Settings, AppWindow, Disclaimer};
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc};

/// constant.dart disclaimerVersion.
pub const VERSION: u32 = 1;

/// Unattended installs accept up front, as upstream's environment switch does.
pub fn accepted(settings: &Settings) -> bool {
    settings.accepted_disclaimer >= VERSION || std::env::var("FLCLASH_ACCEPT_DISCLAIMER").is_ok_and(|v| v == "1")
}

/// _Restatement.of: 2 complete, 1 partial, 0 diverged.
fn restated(typed: &str, statement: &str) -> i32 {
    if typed.trim() == statement {
        2
    } else {
        i32::from(statement.starts_with(typed.trim_start()))
    }
}

pub fn install(window: &AppWindow) {
    window.global::<Disclaimer>().on_restated(|typed, statement| restated(&typed, &statement));
}

/// Shows the window with nothing but the terms until they are agreed to;
/// closing it declines. The event loop ends here and starts again for the
/// program itself.
pub fn request(window: &AppWindow) -> Result<bool, slint::PlatformError> {
    let agreed = Rc::new(Cell::new(false));
    let answer = agreed.clone();
    window.on_consent(move |yes| {
        answer.set(yes);
        let _ = slint::quit_event_loop();
    });
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    window.set_consent_open(true);
    window.run()?;
    window.set_consent_open(false);
    window.set_consent_restating(false);
    window.set_consent_typed("".into());
    window.on_consent(|_| {});
    Ok(agreed.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_statement_counts_as_restated() {
        let statement = "本软件自身不提供任何代理服务器。";
        assert_eq!(restated("", statement), 1);
        assert_eq!(restated(" 本软件自身", statement), 1);
        assert_eq!(restated("本软件自己", statement), 0);
        assert_eq!(restated(" 本软件自身不提供任何代理服务器。\n", statement), 2);
        assert_eq!(restated("本软件自身不提供任何代理服务器。。", statement), 0);
    }

    #[test]
    fn a_stored_consent_holds_until_the_version_rises() {
        let mut settings = Settings::default();
        assert_eq!(settings.accepted_disclaimer, 0, "settings from before it ask once");
        settings.accepted_disclaimer = VERSION;
        assert!(accepted(&settings));
    }
}
