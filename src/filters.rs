//! App-level named filters, ported from FlClash be847366
//! `lib/views/config/filters.dart` (FiltersView, _FilterForm),
//! `lib/models/config.dart:Filter` and `lib/features/form/filter.dart`
//! (filterParts / joinFilterParts / isAppliedTo). A filter is a regex that
//! group and provider forms add as parts of `filter` / `exclude-filter`.
use serde::{Deserialize, Serialize};

/// `TextInputLimits.name` / `.filter`.
pub const LABEL_LIMIT: usize = 64;
pub const REGEX_LIMIT: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub label: String,
    pub regex: String,
}

/// mihomo splits `filter` and `exclude-filter` on backticks and matches each
/// part as its own regex.
const SEPARATOR: char = '`';

pub fn parts(value: &str) -> Vec<String> {
    value.split(SEPARATOR).filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

pub fn join(parts: &[String]) -> Option<String> {
    (!parts.is_empty()).then(|| parts.join(&SEPARATOR.to_string()))
}

impl Filter {
    /// `isAppliedTo`: every part of this filter is among the value's parts.
    pub fn is_applied_to(&self, value: &str) -> bool {
        let applied = parts(value);
        let own = parts(&self.regex);
        !own.is_empty() && own.iter().all(|p| applied.contains(p))
    }
}

/// _FilterForm._issue before the core checks the regex. `except` is the
/// label of the filter being edited.
pub fn issue(label: &str, regex: &str, filters: &[Filter], except: &str) -> Option<String> {
    let label = label.trim();
    if label.is_empty() {
        return Some("标签不能为空".into());
    }
    if label.encode_utf16().count() > LABEL_LIMIT {
        return Some(format!("标签长度不能超过 {LABEL_LIMIT}"));
    }
    if label != except && filters.iter().any(|f| f.label == label) {
        return Some("标签当前已存在".into());
    }
    let regex = regex.trim();
    if regex.is_empty() {
        return Some("正则不能为空".into());
    }
    if regex.encode_utf16().count() > REGEX_LIMIT {
        return Some(format!("正则长度不能超过 {REGEX_LIMIT}"));
    }
    None
}

/// FiltersView._handleAddOrUpdate: a new filter goes last, an edited one
/// keeps its place.
pub fn put(filters: &mut Vec<Filter>, except: &str, filter: Filter) {
    match filters.iter_mut().find(|f| !except.is_empty() && f.label == except) {
        Some(slot) => *slot = filter,
        None => filters.push(filter),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn filter(label: &str, regex: &str) -> Filter {
        Filter { label: label.into(), regex: regex.into() }
    }
    #[test]
    fn parts_join_and_application_follow_filter_dart() {
        assert_eq!(parts("a``b`"), ["a", "b"]);
        assert_eq!(join(&["a".into(), "b".into()]).as_deref(), Some("a`b"));
        assert_eq!(join(&[]), None);
        let hk = filter("HK", "(?i)hk`hong kong");
        assert!(hk.is_applied_to("(?i)hk`x`hong kong"));
        assert!(!hk.is_applied_to("(?i)hk"));
        assert!(!filter("empty", "").is_applied_to(""));
    }
    #[test]
    fn form_issues_and_put_keep_upstream_order() {
        let mut filters = vec![filter("HK", "hk"), filter("JP", "jp")];
        assert_eq!(issue(" ", "x", &filters, "").as_deref(), Some("标签不能为空"));
        assert_eq!(issue("JP", "x", &filters, "HK").as_deref(), Some("标签当前已存在"));
        assert_eq!(issue("HK", "x", &filters, "HK"), None);
        assert_eq!(issue("SG", " ", &filters, "").as_deref(), Some("正则不能为空"));
        assert!(issue("SG", &"x".repeat(1025), &filters, "").is_some());
        put(&mut filters, "HK", filter("香港", "hk"));
        put(&mut filters, "", filter("SG", "sg"));
        let labels: Vec<_> = filters.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["香港", "JP", "SG"]);
    }
}
