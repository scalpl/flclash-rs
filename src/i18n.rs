//! lib/l10n and tools.dart `_LocaleItem`. Chinese is the source language;
//! ui/translations/<lang>/LC_MESSAGES/flclash-ui.po holds the others, keyed by
//! the Chinese text. Slint bundles the same files for `@tr`, and this module
//! reads them for text that only Rust or a runtime value knows, so a string
//! has one translation whichever side shows it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// A language shipped with this build: its locale code (upstream's
/// `Locale.toString()`) and its catalog. Upstream's other languages are added
/// as their catalogs are translated.
struct Catalog {
    code: &'static str,
    source: &'static str,
}

const CATALOGS: &[Catalog] = &[Catalog {
    code: "en",
    source: include_str!("../ui/translations/en/LC_MESSAGES/flclash-ui.po"),
}];

/// The locale codes the 语言 option offers after 默认, in upstream's
/// supportedLocales order (en … zh) limited to what this build ships.
pub fn supported() -> Vec<&'static str> {
    let mut codes: Vec<_> = CATALOGS.iter().map(|c| c.code).collect();
    codes.push("zh");
    codes
}

/// A stored appSetting.locale (upstream writes `Locale.toString()`, "zh" or
/// an older "zh_CN") as this program keeps it: Some(None) for 默认 (""),
/// Some(Some(code)) for a shipped language, None for one not shipped yet.
pub fn stored(locale: &str) -> Option<Option<String>> {
    if locale.is_empty() {
        return Some(None);
    }
    let base = locale.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    supported().contains(&base.as_str()).then(|| Some(base))
}

/// 0 is Chinese (the source text); n is CATALOGS[n - 1].
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

fn tables() -> &'static Vec<HashMap<String, String>> {
    static TABLES: OnceLock<Vec<HashMap<String, String>>> = OnceLock::new();
    TABLES.get_or_init(|| CATALOGS.iter().map(|c| parse_po(c.source)).collect())
}

/// appSetting.locale → the language to show: a stored code, or for 默认
/// (None) the system's, falling back to English as upstream's
/// basicLocaleListResolution falls back to its first supported locale.
pub fn resolve(locale: Option<&str>) -> &'static str {
    let wanted = match locale {
        Some(code) if !code.is_empty() => code.to_string(),
        _ => system_locale(),
    };
    let base = wanted.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    supported().into_iter().find(|code| *code == base).unwrap_or("en")
}

/// Answer the window's I18n.t lookups; every AppWindow needs this, since an
/// unset Slint callback would turn that text empty.
pub fn install(window: &crate::AppWindow) {
    use slint::ComponentHandle;
    window.global::<crate::I18n>().on_lookup(|text| t(&text).as_ref().into());
}

/// Make `code` (from [`resolve`]) the language of Rust-side text.
pub fn select(code: &str) {
    let index = CATALOGS.iter().position(|c| c.code == code).map_or(0, |i| i + 1);
    ACTIVE.store(index, Ordering::Relaxed);
}

/// The current language's text for a Chinese source string, or the string
/// itself when there is no translation.
pub fn t(text: &str) -> Cow<'_, str> {
    match ACTIVE.load(Ordering::Relaxed) {
        0 => Cow::Borrowed(text),
        n => match tables()[n - 1].get(text) {
            Some(found) if !found.is_empty() => Cow::Owned(found.clone()),
            _ => Cow::Borrowed(text),
        },
    }
}

/// [`t`] with `{}` placeholders filled in order, as Slint's `@tr` does; for
/// Rust's formatted messages, which are translated in a later stage.
#[allow(dead_code)]
pub fn tf(text: &str, args: &[&dyn std::fmt::Display]) -> String {
    let template = t(text);
    let mut out = String::with_capacity(template.len());
    let mut args = args.iter();
    let mut rest = template.as_ref();
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        if let Some(arg) = args.next() {
            out.push_str(&arg.to_string());
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(windows)]
fn system_locale() -> String {
    use windows_sys_061::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buffer = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if len <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..len as usize - 1])
}

#[cfg(not(windows))]
fn system_locale() -> String {
    std::env::var("LANG").unwrap_or_default()
}

/// msgid → msgstr for the singular entries of a gettext catalog; the header
/// (empty msgid) and fuzzy entries are skipped, as Slint skips them.
pub(crate) fn parse_po(source: &str) -> HashMap<String, String> {
    #[derive(PartialEq)]
    enum Field {
        None,
        Id,
        Str,
    }
    let mut table = HashMap::new();
    let (mut id, mut text, mut field, mut fuzzy) = (String::new(), String::new(), Field::None, false);
    let mut finish = |id: &mut String, text: &mut String, fuzzy: &mut bool| {
        if !id.is_empty() && !*fuzzy {
            table.insert(std::mem::take(id), std::mem::take(text));
        }
        id.clear();
        text.clear();
        *fuzzy = false;
    };
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() {
            finish(&mut id, &mut text, &mut fuzzy);
            field = Field::None;
        } else if let Some(flags) = line.strip_prefix("#,") {
            fuzzy = flags.split(',').any(|f| f.trim() == "fuzzy");
        } else if line.starts_with('#') {
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            if field == Field::Str {
                finish(&mut id, &mut text, &mut fuzzy);
            }
            id = unquote(rest);
            field = Field::Id;
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            text = unquote(rest);
            field = Field::Str;
        } else if line.starts_with('"') {
            match field {
                Field::Id => id.push_str(&unquote(line)),
                Field::Str => text.push_str(&unquote(line)),
                Field::None => {}
            }
        } else {
            // msgctxt, msgid_plural, msgstr[n]: not used by this project.
            field = Field::None;
        }
    }
    finish(&mut id, &mut text, &mut fuzzy);
    table
}

fn unquote(quoted: &str) -> String {
    let inner = quoted.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or("");
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries_continuations_and_escapes() {
        let table = parse_po(
            "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\n#, fuzzy\nmsgid \"草稿\"\nmsgstr \"Draft\"\n\n\
             msgid \"已选择 {} 项\"\nmsgstr \"{} \"\n\"selected\"\n\nmsgid \"第一行\\n第二行\"\nmsgstr \"Line \\\"1\\\"\\nLine 2\"\n",
        );
        assert_eq!(table.get(""), None);
        assert_eq!(table.get("草稿"), None);
        assert_eq!(table["已选择 {} 项"], "{} selected");
        assert_eq!(table["第一行\n第二行"], "Line \"1\"\nLine 2");
    }

    #[test]
    fn resolves_codes_and_formats_placeholders() {
        assert_eq!(resolve(Some("zh_CN")), "zh");
        assert_eq!(resolve(Some("en")), "en");
        assert_eq!(resolve(Some("ko")), "en");
        select("zh");
        assert_eq!(tf("已选择 {} 项", &[&3]), "已选择 3 项");
        select("en");
        assert_eq!(tf("已选择 {} 项", &[&3]), "3 selected");
        assert_eq!(t("没有这条"), "没有这条");
        select("zh");
    }

    /// Every catalog entry keeps the source's `{}` count, so a formatted
    /// string never drops or invents a value.
    #[test]
    fn catalogs_keep_placeholders() {
        for (catalog, table) in CATALOGS.iter().zip(tables()) {
            for (id, text) in table {
                if !text.is_empty() {
                    assert_eq!(id.matches("{}").count(), text.matches("{}").count(), "{}: {id}", catalog.code);
                }
            }
        }
    }
}
