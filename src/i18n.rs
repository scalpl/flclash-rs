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
/// `Locale.toString()`) and its catalog.
struct Catalog {
    code: &'static str,
    source: &'static str,
}

const CATALOGS: &[Catalog] = &[
    Catalog { code: "en", source: include_str!("../ui/translations/en/LC_MESSAGES/flclash-ui.po") },
    Catalog { code: "es", source: include_str!("../ui/translations/es/LC_MESSAGES/flclash-ui.po") },
    Catalog { code: "fr", source: include_str!("../ui/translations/fr/LC_MESSAGES/flclash-ui.po") },
    Catalog { code: "ja", source: include_str!("../ui/translations/ja/LC_MESSAGES/flclash-ui.po") },
    Catalog { code: "ko", source: include_str!("../ui/translations/ko/LC_MESSAGES/flclash-ui.po") },
    Catalog { code: "ru", source: include_str!("../ui/translations/ru/LC_MESSAGES/flclash-ui.po") },
];

/// The locale codes the 语言 option offers after 默认, in upstream's
/// supportedLocales order (en, es, fr, ja, ko, ru, zh).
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

/// The language Rust-side text is in: "zh" or a catalog's code.
pub fn active() -> &'static str {
    match ACTIVE.load(Ordering::Relaxed) {
        0 => "zh",
        n => CATALOGS[n - 1].code,
    }
}

/// The current language's text for a Chinese source string, or the string
/// itself when there is no translation. Text Rust formats at run time (a
/// message with a name or a number in it, an error with its cause) is matched
/// against the catalog's `{}` templates, so it is translated where it is shown
/// and the value Rust keeps stays the Chinese source.
pub fn t(text: &str) -> Cow<'_, str> {
    match ACTIVE.load(Ordering::Relaxed) {
        0 => Cow::Borrowed(text),
        n => match lookup(&tables()[n - 1], text) {
            Some(found) => Cow::Owned(found),
            None => Cow::Borrowed(text),
        },
    }
}

/// [`t`] with `{}` placeholders filled in order, as Slint's `@tr` does.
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

/// One language's catalog: whole strings, and the entries with `{}`
/// placeholders as templates, the most specific (longest fixed text) first.
struct Table {
    exact: HashMap<String, String>,
    templates: Vec<Template>,
    /// Formatted strings already looked up; cleared when it grows large, so
    /// a long session with ever-new values stays bounded.
    seen: std::sync::Mutex<HashMap<String, Option<String>>>,
}

/// A msgid split at its placeholders and its translation as fixed text and
/// value references. Placeholders with nothing between them ("{}{}", an
/// optional note after a count) are one value, shown where the first of them
/// is; `parts` has one more entry than there are such values.
struct Template {
    parts: Vec<String>,
    /// Values that stand for a run of placeholders may be empty.
    optional: Vec<bool>,
    target: Vec<Piece>,
}

enum Piece {
    Text(String),
    Value(usize),
}

const SEEN_LIMIT: usize = 2048;
/// Longer text (a log line, a document) is only looked up whole.
const MATCH_LIMIT: usize = 4096;

fn tables() -> &'static Vec<Table> {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    TABLES.get_or_init(|| CATALOGS.iter().map(|c| Table::new(parse_po(c.source))).collect())
}

impl Table {
    fn new(exact: HashMap<String, String>) -> Self {
        let mut templates: Vec<Template> = exact
            .iter()
            .filter(|(id, text)| !text.is_empty() && id.contains("{}"))
            .filter_map(|(id, text)| Template::new(id, text))
            .collect();
        templates.sort_by_key(|t| std::cmp::Reverse(t.parts.iter().map(|p| p.chars().count()).sum::<usize>()));
        let exact = exact.into_iter().filter(|(_, text)| !text.is_empty()).map(|(id, text)| (unbrace(&id), unbrace(&text))).collect();
        Self { exact, templates, seen: std::sync::Mutex::new(HashMap::new()) }
    }
}

impl Template {
    fn new(id: &str, text: &str) -> Option<Self> {
        let raw = split_placeholders(id).0;
        // "{{}}" is a literal brace pair, not a value, and a template that
        // is all placeholders would match anything.
        if raw.len() < 2 || !raw.iter().any(|p| has_cjk(p)) {
            return None;
        }
        // Each placeholder's value, or None for the later ones of a run.
        let (mut parts, mut group, mut optional) = (vec![raw[0].clone()], Vec::new(), Vec::new());
        for (i, part) in raw[1..].iter().enumerate() {
            if i > 0 && raw[i].is_empty() {
                // This placeholder follows the previous one directly.
                group.push(None);
                *optional.last_mut().unwrap() = true;
                parts.pop();
            } else {
                group.push(Some(optional.len()));
                optional.push(false);
            }
            parts.push(part.clone());
        }
        let (fixed, refs) = split_placeholders(text);
        let mut target = Vec::new();
        let mut next = 0;
        for (i, part) in fixed.into_iter().enumerate() {
            if !part.is_empty() {
                target.push(Piece::Text(part));
            }
            if let Some(index) = refs.get(i) {
                let index = index.unwrap_or_else(|| {
                    next += 1;
                    next - 1
                });
                if let Some(Some(value)) = group.get(index) {
                    target.push(Piece::Value(*value));
                }
            }
        }
        Some(Self { parts, optional, target })
    }

    /// The values `text` fills this template with, if it fits.
    fn captures<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let (first, last) = (&self.parts[0], &self.parts[self.parts.len() - 1]);
        if text.len() < first.len() + last.len() || !text.starts_with(first.as_str()) || !text.ends_with(last.as_str()) {
            return None;
        }
        let end = text.len() - last.len();
        let mut at = first.len();
        let mut values = Vec::with_capacity(self.parts.len() - 1);
        for part in &self.parts[1..self.parts.len() - 1] {
            let found = text[at..end].find(part.as_str())? + at;
            values.push(&text[at..found]);
            at = found + part.len();
        }
        values.push(&text[at..end]);
        values.iter().zip(&self.optional).all(|(v, optional)| *optional || !v.is_empty()).then_some(values)
    }
}

/// `{{`/`}}` are a literal brace in a msgid, as in Rust and Slint formats.
fn unbrace(text: &str) -> String {
    text.replace("{{", "{").replace("}}", "}")
}

/// Fixed text between placeholders, and each placeholder's explicit index
/// (`{0}`, `{1}` reorder values in a translation; `{}` takes the next one).
fn split_placeholders(text: &str) -> (Vec<String>, Vec<Option<usize>>) {
    let (mut parts, mut refs, mut current) = (Vec::new(), Vec::new(), String::new());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("{{") || rest.starts_with("}}") {
            current.push(c);
            rest = &rest[2..];
        } else if c == '{' {
            if let Some(close) = rest.find('}') {
                parts.push(std::mem::take(&mut current));
                refs.push(rest[1..close].parse().ok());
                rest = &rest[close + 1..];
            } else {
                current.push(c);
                rest = &rest[1..];
            }
        } else {
            current.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    parts.push(current);
    (parts, refs)
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}

/// The translation of `text`: the catalog entry itself, the same with its
/// surrounding blanks kept, a template filled with the (also translated)
/// values, or line by line and part by part for joined messages.
fn lookup(table: &Table, text: &str) -> Option<String> {
    if let Some(found) = table.exact.get(text) {
        return Some(found.clone());
    }
    if !has_cjk(text) || text.len() > MATCH_LIMIT {
        return None;
    }
    if let Some(found) = table.seen.lock().ok().and_then(|seen| seen.get(text).cloned()) {
        return found;
    }
    let found = translate(table, text, 0);
    if let Ok(mut seen) = table.seen.lock() {
        if seen.len() >= SEEN_LIMIT {
            seen.clear();
        }
        seen.insert(text.to_string(), found.clone());
    }
    found
}

fn translate(table: &Table, text: &str, depth: usize) -> Option<String> {
    if let Some(found) = table.exact.get(text) {
        return Some(found.clone());
    }
    if depth > 4 || !has_cjk(text) {
        return None;
    }
    let trimmed = text.trim();
    if trimmed.len() != text.len() && !trimmed.is_empty() {
        let start = text.len() - text.trim_start().len();
        let inner = translate(table, trimmed, depth + 1)?;
        return Some(format!("{}{inner}{}", &text[..start], &text[start + trimmed.len()..]));
    }
    for template in &table.templates {
        let Some(values) = template.captures(text) else { continue };
        let mut out = String::with_capacity(text.len() * 2);
        for piece in &template.target {
            match piece {
                Piece::Text(fixed) => out.push_str(fixed),
                Piece::Value(i) => {
                    let value = values.get(*i).copied().unwrap_or("");
                    match translate(table, value, depth + 1) {
                        Some(done) => out.push_str(&done),
                        None => out.push_str(value),
                    }
                }
            }
        }
        return Some(out);
    }
    // Messages joined by Rust: lines, an error and its causes ("a: b"), and
    // "a；b" / "a · b" pairs.
    for separator in ["\n", ": ", "；", " · ", "，"] {
        if text.contains(separator) {
            let parts: Vec<_> = text.split(separator).map(|part| (part, translate(table, part, depth + 1))).collect();
            if parts.iter().any(|(_, done)| done.is_some()) {
                let english_separator = match separator {
                    "；" => "; ",
                    "，" => ", ",
                    other => other,
                };
                let joined: Vec<_> = parts.iter().map(|(part, done)| done.clone().unwrap_or_else(|| part.to_string())).collect();
                return Some(joined.join(english_separator));
            }
        }
    }
    None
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
        assert_eq!(resolve(Some("ko")), "ko");
        assert_eq!(resolve(Some("ja_JP")), "ja");
        assert_eq!(resolve(Some("de")), "en");
        assert_eq!(stored("ru"), Some(Some("ru".to_string())));
        assert_eq!(stored("de"), None);
        for (code, text) in [("es", "Idioma"), ("fr", "Langue"), ("ja", "言語"), ("ko", "언어"), ("ru", "Язык")] {
            select(code);
            assert_eq!(t("语言"), text);
        }
        select("zh");
        assert_eq!(tf("已选择 {} 项", &[&3]), "已选择 3 项");
        select("en");
        assert_eq!(tf("已选择 {} 项", &[&3]), "3 selected");
        assert_eq!(t("没有这条"), "没有这条");
        select("zh");
    }

    #[test]
    fn translates_formatted_text_through_templates() {
        let table = Table::new(parse_po(
            "msgid \"已删除配置：{}\"
msgstr \"Deleted profile: {}\"

msgid \"未连接\"
msgstr \"Not connected\"

             msgid \"{} 仍被 {} 使用\"
msgstr \"{1} still uses {0}\"

msgid \"保存失败\"
msgstr \"Save failed\"

             msgid \"{}：{}\"
msgstr \"{}: {}\"

msgid \"花括号 {{}}\"
msgstr \"Braces {{}}\"
",
        ));
        let go = |text| translate(&table, text, 0);
        assert_eq!(go("已删除配置：工作").as_deref(), Some("Deleted profile: 工作"));
        assert_eq!(go("已删除配置：未连接").as_deref(), Some("Deleted profile: Not connected"));
        assert_eq!(go("A 仍被 B 使用").as_deref(), Some("B still uses A"));
        assert_eq!(go("保存失败: 未连接").as_deref(), Some("Save failed: Not connected"));
        assert_eq!(go("保存失败；未连接").as_deref(), Some("Save failed; Not connected"));
        assert_eq!(go("  未连接
").as_deref(), Some("  Not connected
"));
        assert_eq!(go("花括号 {}").as_deref(), Some("Braces {}"));
        // Adjacent placeholders are one value, which may be empty.
        let table = Table::new(parse_po(
            "msgid \"已恢复 {} 个配置{}{}\"
msgstr \"Restored {} profiles{}{}\"

msgid \"，并替换了原有内容\"
msgstr \", replacing the existing content\"
",
        ));
        let go = |text| translate(&table, text, 0);
        assert_eq!(go("已恢复 3 个配置，并替换了原有内容").as_deref(), Some("Restored 3 profiles, replacing the existing content"));
        assert_eq!(go("已恢复 3 个配置").as_deref(), Some("Restored 3 profiles"));
        // A placeholder-only template ("{}：{}") never matches on its own.
        assert_eq!(go("香港：01"), None);
        assert_eq!(go("香港 01"), None);
    }

    /// Every catalog entry keeps the source's `{}` count, so a formatted
    /// string never drops or invents a value.
    #[test]
    fn catalogs_keep_placeholders() {
        for catalog in CATALOGS {
            for (id, text) in parse_po(catalog.source) {
                if !text.is_empty() {
                    let (source, target) = (split_placeholders(&id).1.len(), split_placeholders(&text).1);
                    assert_eq!(source, target.len(), "{}: {id}", catalog.code);
                    assert!(target.iter().flatten().all(|i| *i < source), "{}: {id}", catalog.code);
                }
            }
        }
    }
}
