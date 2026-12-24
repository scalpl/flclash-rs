//! _MitmExchangeItem / _pathOf presentation, independent of native widgets.
use super::MitmExchangeSummary;

#[derive(Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub outcome: String,
    pub elapsed: String,
    pub failed: bool,
}

/// exchangePathOf: the path and query of a URL with an authority, else the
/// URL as it is.
pub fn path(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .filter(url::Url::has_authority)
        .map(|url| {
            let path = if url.path().is_empty() { "/" } else { url.path() };
            match url.query() {
                Some(query) => format!("{path}?{query}"),
                None => path.to_owned(),
            }
        })
        .unwrap_or_else(|| url.to_string())
}

impl Item {
    pub fn from_summary(summary: &MitmExchangeSummary) -> Self {
        let path = path(&summary.url);
        let failed = !summary.error.is_empty();
        Self {
            title: format!("{} {path}", summary.method),
            outcome: if failed {
                summary.error.clone()
            } else if summary.status != 0 {
                summary.status.to_string()
            } else {
                String::new()
            },
            elapsed: if summary.pending {
                "进行中".into()
            } else {
                crate::http_ui::millis_text(summary.duration)
            },
            failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row() -> MitmExchangeSummary {
        serde_json::from_value(serde_json::json!({
            "id": 7, "start":"2026-11-18T12:34:56Z", "method":"GET",
            "url":"https://example.invalid/path?key=fixture", "status":200,
            "duration":1234, "request-size":4,"response-size":8
        }))
        .unwrap()
    }
    #[test]
    fn path_keeps_query_and_non_authority_targets_like_upstream() {
        let mut summary = row();
        for (url, path) in [
            (
                "https://example.invalid/path?key=fixture#ignored",
                "/path?key=fixture",
            ),
            ("https://example.invalid?", "/?"),
            ("https://example.invalid", "/"),
            ("/relative?one=two", "/relative?one=two"),
            (
                "mailto:fixture@example.invalid",
                "mailto:fixture@example.invalid",
            ),
            ("not a URL", "not a URL"),
        ] {
            summary.url = url.into();
            let original = summary.clone();
            assert_eq!(Item::from_summary(&summary).title, format!("GET {path}"));
            assert_eq!(summary, original);
        }
    }
    #[test]
    fn outcome_preserves_error_and_status_even_while_pending() {
        let mut summary = row();
        summary.pending = true;
        assert_eq!(Item::from_summary(&summary).outcome, "200");
        summary.error = "上游转发失败：合成测试错误".into();
        let failed = Item::from_summary(&summary);
        assert!(failed.failed);
        assert_eq!(failed.outcome, summary.error);
        summary.error.clear();
        summary.status = 0;
        for pending in [false, true] {
            summary.pending = pending;
            let item = Item::from_summary(&summary);
            assert!(item.outcome.is_empty());
            assert!(!item.failed);
        }
    }
    #[test]
    fn elapsed_uses_pending_or_millisecond_second_boundary_not_start_time() {
        let mut summary = row();
        for (duration, expected) in [
            (0, "0 ms"),
            (999, "999 ms"),
            (1000, "1.0 s"),
            (1234, "1.2 s"),
            (60000, "60.0 s"),
        ] {
            summary.duration = duration;
            assert_eq!(Item::from_summary(&summary).elapsed, expected);
        }
        summary.pending = true;
        assert_eq!(Item::from_summary(&summary).elapsed, "进行中");
    }
}
