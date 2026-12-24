//! Surge requirement expressions for MITM modules.
//!
//! Port of upstream `lib/common/mitm_requirement.dart` (FlClash 5766b05,
//! v0.9.4): the same tokens, precedence and comparisons, with the values
//! FlClash stands in for on a device that is not running Surge.

use regex::Regex;
use std::sync::OnceLock;

/// MitmRequirementEnvironment: only macOS names a system Surge runs on, and
/// the core is taken as the newest, since FlClash reads every feature a
/// version check guards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    pub system: String,
    pub language: String,
}

/// Surge Mac 6.10.0 (`major * 1000000 + minor * 1000 + patch`).
pub const CORE_VERSION: i64 = 6_010_000;

impl Environment {
    /// MitmRequirementEnvironment.current(): this is never macOS, and the
    /// language is the user's locale with `_` as `-`.
    pub fn current() -> Self {
        Self { system: String::new(), language: locale().replace('_', "-") }
    }

    fn value_of(&self, name: &str) -> Option<Value> {
        match name {
            "CORE_VERSION" => Some(Value::Number(CORE_VERSION as f64, CORE_VERSION.to_string())),
            "SYSTEM" => Some(Value::Text(self.system.clone())),
            "LANGUAGE" => Some(Value::Text(self.language.clone())),
            "SYSTEM_VERSION" | "DEVICE_MODEL" | "DEVICE_NAME" => Some(Value::Text(String::new())),
            _ => None,
        }
    }
}

/// mitmModuleLanguage: the system locale, as `zh-CN`.
#[cfg(windows)]
pub fn locale() -> String {
    use windows_sys_061::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buffer = [0u16; 85];
    // SAFETY: the buffer holds LOCALE_NAME_MAX_LENGTH characters.
    let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..length as usize - 1])
}

#[cfg(not(windows))]
pub fn locale() -> String {
    std::env::var("LANG").ok().and_then(|l| l.split('.').next().map(str::to_string)).unwrap_or_default()
}

/// evaluateMitmRequirement: whether the expression holds, or None when it
/// cannot be read.
pub fn evaluate(expression: &str, environment: &Environment) -> Option<bool> {
    let tokens = lex(expression.trim())?;
    if tokens.is_empty() {
        return None;
    }
    let mut reader = Reader { tokens: &tokens, at: 0, environment };
    let result = reader.or().ok()?;
    (reader.at == tokens.len()).then_some(result)
}

fn token() -> &'static Regex {
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    TOKEN.get_or_init(|| {
        Regex::new(
            r#"^\s*(\(|\)|&&|\|\||==|=>|>=|=<|<=|!=|<>|=|>|<|!|'[^']*'|"[^"]*"|[A-Za-z_][A-Za-z0-9_]*|-?\d+(?:\.\d+)?)"#,
        )
        .expect("requirement token pattern")
    })
}

fn lex(text: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let Some(found) = token().captures(rest) else {
            return rest.trim().is_empty().then_some(tokens);
        };
        tokens.push(found[1].to_string());
        rest = &rest[found.get(0).unwrap().end()..];
    }
    Some(tokens)
}

const COMPARISONS: [&str; 15] = [
    "=", "==", ">=", "=>", "<=", "=<", ">", "<", "!=", "<>", "BEGINSWITH", "CONTAINS", "ENDSWITH", "LIKE", "MATCHES",
];

#[derive(Clone, Debug)]
enum Value {
    /// The number and how Dart writes it out.
    Number(f64, String),
    Text(String),
}

impl Value {
    fn text(&self) -> &str {
        match self {
            Value::Number(_, s) | Value::Text(s) => s,
        }
    }
}

struct Unreadable;

struct Reader<'a> {
    tokens: &'a [String],
    at: usize,
    environment: &'a Environment,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<&str, Unreadable> {
        let token = self.tokens.get(self.at).ok_or(Unreadable)?;
        self.at += 1;
        Ok(token)
    }

    fn take(&mut self, words: &[&str]) -> bool {
        if self.tokens.get(self.at).is_some_and(|t| words.contains(&t.to_ascii_uppercase().as_str())) {
            self.at += 1;
            return true;
        }
        false
    }

    fn or(&mut self) -> Result<bool, Unreadable> {
        let mut value = self.and()?;
        while self.take(&["||", "OR"]) {
            value = self.and()? || value;
        }
        Ok(value)
    }

    fn and(&mut self) -> Result<bool, Unreadable> {
        let mut value = self.not()?;
        while self.take(&["&&", "AND"]) {
            value = self.not()? && value;
        }
        Ok(value)
    }

    fn not(&mut self) -> Result<bool, Unreadable> {
        if self.take(&["!", "NOT"]) {
            return Ok(!self.not()?);
        }
        if self.take(&["("]) {
            let value = self.or()?;
            if !self.take(&[")"]) {
                return Err(Unreadable);
            }
            return Ok(value);
        }
        let token = self.next()?.to_string();
        let left = self.operand(&token)?;
        let operator = self.next()?.to_ascii_uppercase();
        if !COMPARISONS.contains(&operator.as_str()) {
            return Err(Unreadable);
        }
        let token = self.next()?.to_string();
        compare(&left, &operator, &self.operand(&token)?)
    }

    fn operand(&self, token: &str) -> Result<Value, Unreadable> {
        let first = token.chars().next().unwrap_or(' ');
        if token.len() >= 2 && (first == '\'' || first == '"') && token.ends_with(first) {
            return Ok(Value::Text(token[1..token.len() - 1].to_string()));
        }
        if let Some(number) = number(token) {
            return Ok(number);
        }
        self.environment.value_of(token).ok_or(Unreadable)
    }
}

/// num.tryParse over the lexer's numbers, written out as Dart would.
fn number(token: &str) -> Option<Value> {
    if !token.contains('.') {
        let value: i64 = token.parse().ok()?;
        return Some(Value::Number(value as f64, value.to_string()));
    }
    let value: f64 = token.parse().ok()?;
    Some(Value::Number(value, format!("{value:?}")))
}

fn compare(left: &Value, operator: &str, right: &Value) -> Result<bool, Unreadable> {
    if let (Value::Number(a, _), Value::Number(b, _)) = (left, right) {
        return Ok(match operator {
            "=" | "==" => a == b,
            "!=" | "<>" => a != b,
            ">=" | "=>" => a >= b,
            "<=" | "=<" => a <= b,
            ">" => a > b,
            "<" => a < b,
            _ => return Err(Unreadable),
        });
    }
    let (a, b) = (left.text(), right.text());
    Ok(match operator {
        "=" | "==" => a == b,
        "!=" | "<>" => a != b,
        ">=" | "=>" => a >= b,
        "<=" | "=<" => a <= b,
        ">" => a > b,
        "<" => a < b,
        "BEGINSWITH" => a.starts_with(b),
        "CONTAINS" => a.contains(b),
        "ENDSWITH" => a.ends_with(b),
        "LIKE" => {
            let pattern = regex::escape(b).replace(r"\*", ".*").replace(r"\?", ".");
            Regex::new(&format!("(?s)^{pattern}$")).map_err(|_| Unreadable)?.is_match(a)
        }
        _ => Regex::new(&format!("^(?:{b})$")).map_err(|_| Unreadable)?.is_match(a),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(expression: &str) -> Option<bool> {
        evaluate(expression, &Environment { system: String::new(), language: "zh-CN".into() })
    }

    #[test]
    fn reads_like_upstream() {
        assert_eq!(check("CORE_VERSION>=20"), Some(true));
        assert_eq!(check("CORE_VERSION => 7000000"), Some(false));
        assert_eq!(check("SYSTEM=='macOS'"), Some(false));
        assert_eq!(check("SYSTEM != 'iOS' && LANGUAGE BEGINSWITH 'zh'"), Some(true));
        assert_eq!(check("NOT (SYSTEM = 'iOS' OR SYSTEM = 'tvOS')"), Some(true));
        assert_eq!(check("LANGUAGE like 'zh-*'"), Some(true));
        assert_eq!(check("LANGUAGE MATCHES 'en|zh-.+'"), Some(true));
        assert_eq!(check("DEVICE_NAME == \"\""), Some(true));
        assert_eq!(check("5 = 5.0"), Some(true));
        // Unknown names, dangling operators and numbers with text
        // comparisons cannot be read.
        assert_eq!(check("SURGE_PRO == 1"), None);
        assert_eq!(check("CORE_VERSION >="), None);
        assert_eq!(check("CORE_VERSION CONTAINS 6"), None);
        assert_eq!(check("(SYSTEM == 'iOS'"), None);
        assert_eq!(check("SYSTEM == 'iOS' extra"), None);
        assert_eq!(check("LANGUAGE MATCHES '('"), None);
        assert_eq!(check(""), None);
        assert_eq!(check("SYSTEM ~ 'x'"), None);
    }
}
